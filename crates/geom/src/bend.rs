//! Selection bends (#1147). A path identifies neighbours by command index,
//! a merged drawing by shared edges in stage space. Both use the same weights.

use crate::raw::{Cubic, segment_cubic, smooth_at};
use crate::{Path, PathCmd, Vec2};

/// An edge in its original direction, with displacements at its two anchors
/// and at the implied quadratic control.
pub struct Bend {
    pub key: usize,
    pub original: Cubic,
    ends: [Option<Vec2>; 2],
    control: Vec2,
}

impl Bend {
    fn new(key: usize, original: Cubic, control: Vec2) -> Self {
        Self { key, original, ends: [None; 2], control }
    }

    /// Degree elevation gives each cubic handle one third of its anchor's
    /// motion and two thirds of the control's, preserving the cubic residual.
    pub fn result(&self) -> Cubic {
        let [a, h, k, b] = self.original;
        let [u, v] = self.ends.map(Option::unwrap_or_default);
        let shift = self.control * (2.0 / 3.0);
        [a + u, h + u * (1.0 / 3.0) + shift, k + v * (1.0 / 3.0) + shift, b + v]
    }

    pub fn moved_anchors(&self) -> impl Iterator<Item = (Vec2, Vec2)> {
        [self.original[0], self.original[3]].into_iter().zip(self.ends).filter_map(|(a, d)| d.map(|v| (a, v)))
    }
}

/// The grabbed edge comes first. For end 0 or 1, `neighbour` returns the
/// smoothly joined edge and which of its ends meets this one. Equal keys
/// identify an edge even if the drawing stores copies in reverse directions.
pub fn bend_edges(
    key: usize, original: Cubic, t: f32, drag: Vec2,
    mut neighbour: impl FnMut(usize, &Cubic, usize) -> Option<(usize, Cubic, bool)>,
) -> Vec<Bend> {
    let share = (2.0 * t - 1.0).abs();
    let mut edges = vec![Bend::new(key, original, drag * (2.0 - share))];
    // Visit the nearer end first. A corner discards its share. Only the
    // grabbed edge and its nearest smooth neighbour can drive other joins.
    let near = usize::from(t > 0.5);
    let mut drivers = 1;
    let mut i = 0;
    while i < drivers {
        let c = edges[i].original;
        for end in [near, 1 - near] {
            if edges[i].ends[end].is_some() {
                continue;
            }
            let Some((id, other, at_end)) = neighbour(edges[i].key, &c, end) else { continue };
            let side = usize::from(at_end);
            let j = edges.iter().position(|e| e.key == id).unwrap_or_else(|| {
                let control = if i == 0 && end == near && share > 0.0 {
                    drivers += 1;
                    drag * share
                } else {
                    Vec2::ZERO
                };
                edges.push(Bend::new(id, other, control));
                edges.len() - 1
            });
            // Once dragging begins this offset persists even on a return
            // to the press point, where the control displacements vanish.
            let a = c[3 * end];
            let offset = ((c[1 + end] - a) + (other[1 + side] - a)) * 0.75;
            let delta = offset + (edges[i].control + edges[j].control) * 0.5;
            edges[i].ends[end] = Some(delta);
            edges[j].ends[side] = Some(delta);
        }
        i += 1;
    }
    edges
}

impl Path {
    /// Bend one path without affecting coincident paths or changing anchor indices.
    pub fn bend_selection(&mut self, cmd: usize, t: f32, drag: Vec2) -> bool {
        let Some(c) = segment_cubic(self, cmd) else { return false };
        if !t.is_finite() || !drag.is_finite() {
            return false;
        }
        let edits = bend_edges(cmd, c, t.clamp(0.0, 1.0), drag, |i, edge, end| {
            let j = if end == 0 { self.anchor_segments(i.checked_sub(1)?).0? } else { self.anchor_segments(i).1? };
            if matches!(self.cmds.get(j), Some(PathCmd::LineTo(_))) {
                return None;
            }
            let other = segment_cubic(self, j)?;
            smooth_at(edge[3 * end], edge[1 + end], other[2 - end]).then_some((j, other, end == 0))
        });
        if edits.iter().any(|e| !e.result().iter().all(|p| p.is_finite())) {
            return false;
        }
        if drag == Vec2::ZERO && edits.iter().all(|e| e.result() == e.original) {
            return true;
        }
        for edit in edits {
            let [_, h, k, b] = edit.result();
            if let Some(start) = self.linked_anchor(edit.key) {
                self.set_point(start, crate::edit::ANCHOR, b);
            }
            self.cmds[edit.key] = PathCmd::CubicTo(h, k, b);
        }
        true
    }
}
