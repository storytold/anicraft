//! Selection bends from the measured gestures in #1147. Work in stage space on
//! the original geometry, including the copies shared by strokes and fills.
use super::*;
use crate::cmds_rawsub::opposite_handle;
use rawgeom::Seg;

const TOL: f32 = 1.5 * SNAP;

impl Session {
    /// A smooth join acts like grabbing the very end of either adjoining curve.
    /// Leave raw_grab alone for Subselection, which needs the actual point.
    pub fn selection_grab(&self, p: Vec2, slop: f32, point_slop: f32) -> Option<(LayerId, Grab)> {
        let hit = self.raw_grab(p, slop, point_slop)?;
        let (layer, Grab::Point { at }) = hit else { return Some(hit) };
        let els = self.elements_on(layer);
        for el in &els {
            let Some(sh) = mergeable(el) else { continue };
            if !reach(sh, &el.transform).inflate(TOL).contains(at) {
                continue;
            }
            for (anchor, q) in stage_anchors(el) {
                if q.distance(at) > TOL {
                    continue;
                }
                let (before, after) = sh.path.anchor_segments(anchor);
                let Some(cmd) = after.or(before) else { continue };
                let Some(c) = rawgeom::segment_cubic(&sh.path, cmd) else { continue };
                let slot = if after.is_some() { 1 } else { 2 };
                if opposite_handle(&els, el, true, &rawgeom::transform(&c, &el.transform), slot).is_some() {
                    let t = if slot == 1 { 0.0 } else { 1.0 };
                    return Some((layer, Grab::Segment { id: el.id, cmd, t, at }));
                }
                return Some(hit);
            }
        }
        Some(hit)
    }
}

fn same(a: &Seg, b: &Seg) -> bool {
    a.c[0].distance(b.c[0]) <= TOL && rawgeom::same_edge(a, b, TOL)
}

pub(super) fn apply(s: &mut Session, els: &[Arc<Element>], el: &Element, old: Cubic, t: f32, d: Vec2) -> Result<(Cubic, Vec<ElementId>)> {
    // Shared copies may have opposite winding. Give each distinct edge
    // a stable direction and index, including on two-edge loops.
    let mut known = vec![Seg { c: old, line: false }];
    let edits = anicraft_geom::bend::bend_edges(0, old, t, d, |_, c, end| {
        let other = opposite_handle(els, el, true, c, 1 + end)?;
        for (index, edge) in known.iter().enumerate() {
            if same(edge, &other) {
                return Some((index, edge.c, false));
            }
            if same(&edge.reversed(), &other) {
                return Some((index, edge.c, true));
            }
        }
        known.push(other);
        Some((known.len() - 1, other.c, false))
    });
    if d == Vec2::ZERO && edits.iter().all(|e| e.result() == e.original) {
        return Ok((old, Vec::new()));
    }
    let mut changed = Vec::new();
    let mut area = Rect::EMPTY;
    for edit in &edits {
        for p in edit.original {
            area.include(p);
        }
    }
    for e in s.editable_keyframe()?.elements.iter_mut() {
        let Some(sh) = mergeable(e) else { continue };
        if reach(sh, &e.transform).intersect(&area.inflate(TOL)).is_empty() {
            continue;
        }
        let Some(inv) = e.transform.inverse() else { continue };
        let mut path = (*sh.path).clone();
        path.close_explicitly();
        let tol = SNAP / e.transform.mean_scale().max(1e-6);
        // follow_all pins the new tips relative to the old anchors. Restore their
        // absolute positions by moving the anchors and attached tips together.
        let local: Vec<_> = edits.iter().map(|e| (rawgeom::transform(&e.original, &inv), rawgeom::transform(&e.result(), &inv))).collect();
        if rawgeom::follow_all(&mut path, &local, tol) == 0 {
            continue;
        }
        for (cmd, p) in path.editable_anchors() {
            let at = e.transform.apply(p);
            if let Some((_, delta)) = edits.iter().flat_map(|edit| edit.moved_anchors()).find(|(a, _)| a.distance(at) <= TOL) {
                path.move_anchor(cmd, inv.apply_vector(delta));
            }
        }
        check_extent(&path)?;
        if let ElementKind::Shape(shape) = &mut Arc::make_mut(e).kind {
            shape.path = Arc::new(path);
        }
        changed.push(e.id);
    }
    if !changed.contains(&el.id) {
        return Err(EngineError::State("cannot match the grabbed edge".into()));
    }
    Ok((edits[0].result(), changed))
}
