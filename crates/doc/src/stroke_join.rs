//! Raw stroke corner joining (ADR 0031, ADR 0046, ADR 0136, issue #589).
//!
//! Merge drawing splits raw strokes at sharp corners into separate elements so each side can be
//! selected on its own. Without chaining them back together at draw time, each piece ends in its
//! cap and the stroke's corner `Join` (Miter, Round, Bevel) never shows where two raw lines meet.
//!
//! This pass runs **once per evaluated frame** (layer L1, pure) and records [`StrokeJoin`] entries
//! on [`DisplayList::stroke_joins`] without mutating [`DisplayList::items`] (so ids, links and hit
//! testing keep every raw run). All chaining goes through the single linear, grid-bounded builder
//! in [`anicraft_geom::morph`], capped at [`MAX_JOIN_EDGES`] edges per frame. Renderers, SVG,
//! Lottie, HTML export and Convert Lines to Fills share this same core.

use crate::{Cap, ColorTransform, DisplayItem, DisplayList, Element, ElementId, ElementKind, Join, LayerId, Shape, Stroke};
use anicraft_geom::morph::{EndpointGrid, chain_pieces_with_grid};
use anicraft_geom::{Affine, Path, PathCmd};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::sync::Arc;

/// Maximum number of stroke edges (path segments) one evaluated frame may chain for corner joins.
/// Past this cap the remaining raw stroke runs are left unjoined (still a valid picture, just with
/// end caps), keeping evaluation strictly bounded even on hostile or huge drawings. Matches the
/// 50,000-shape benchmark ceiling while remaining far above typical scenes.
pub const MAX_JOIN_EDGES: usize = 50_000;

/// Path commands the endpoint grids of one frame may read, per edge of [`MAX_JOIN_EDGES`]: every
/// raw stroke in a joining scope goes into its grid (blockers too), so a huge blocking path must
/// not cost more than the joins it can stop.
const MAX_GRID_STEPS_PER_EDGE: usize = 4;

/// Identity of one raw stroke item at the time a [`StrokeJoin`] was recorded, so
/// [`StrokeJoin::matches_display`] detects shifted or mutated display items.
#[derive(Clone, Debug)]
struct ReplacedItem {
    element: ElementId,
    transform: Affine,
    path: Arc<Path>,
}

/// Recorded display-list identity of every item replaced by a [`StrokeJoin`].
#[derive(Clone, Debug)]
struct JoinTarget {
    layer: LayerId,
    style: StyleKey,
    items: Vec<ReplacedItem>,
}

/// A joined outline recorded once for a group of contiguous opaque raw stroke runs of one style.
///
/// Renderers and exporters draw `path` in place of `items[at]` (keeping that item's transform,
/// stroke style, colour transform, clip, group and identity) and skip every other index in
/// `replaces`.
#[derive(Clone, Debug)]
pub struct StrokeJoin {
    /// Index into [`DisplayList::items`] (or the input element slice) where the joined outline draws.
    pub at: usize,
    /// All indices represented by this join, sorted ascending (includes `at`).
    pub replaces: Vec<usize>,
    /// The chained outline, in `items[at].transform`'s local space.
    pub path: Arc<Path>,
    /// Recorded display-list identities for `replaces` (`None` for element-only joins).
    target: Option<JoinTarget>,
}

impl StrokeJoin {
    /// Whether every index in `replaces` still names the same raw stroke run this join was
    /// recorded for on `items`. Returns `false` if the list was filtered, reordered or mutated
    /// without remapping its joins.
    pub fn matches_display(&self, items: &[DisplayItem]) -> bool {
        let Some(target) = &self.target else { return false };
        if self.replaces.len() != target.items.len() || !self.replaces.contains(&self.at) {
            return false;
        }
        let Some(first) = items.get(self.at) else { return false };
        self.replaces.iter().zip(&target.items).all(|(&idx, expected)| {
            let Some(it) = items.get(idx) else { return false };
            if it.layer != target.layer
                || it.element != expected.element
                || it.clip != first.clip
                || it.group != first.group
                || it.transform != expected.transform
                || !(Arc::ptr_eq(&it.path, &expected.path) || *it.path == *expected.path)
            {
                return false;
            }
            display_record(it).and_then(|r| r.joinable) == Some(target.style)
        })
    }
}

/// Canonical float bits for hashing/equality (`-0.0` normalised to `+0.0`).
fn f32_bits(v: f32) -> u32 {
    if v == 0.0 { 0.0f32.to_bits() } else { v.to_bits() }
}

/// Hashed style + linear-transform key for contiguous joinable raw strokes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct StyleKey {
    width: u32,
    color: [u32; 4],
    cap: Cap,
    join: Join,
    miter_limit: u32,
    ct_mul: [u32; 4],
    ct_add: [u32; 4],
    linear: [u32; 4],
}

impl StyleKey {
    fn of(st: &Stroke, ct: &ColorTransform, xf: &Affine) -> StyleKey {
        StyleKey {
            width: f32_bits(st.width),
            color: [f32_bits(st.color.r), f32_bits(st.color.g), f32_bits(st.color.b), f32_bits(st.color.a)],
            cap: st.style.cap,
            join: st.style.join,
            miter_limit: f32_bits(st.style.miter_limit),
            ct_mul: ct.mul.map(f32_bits),
            ct_add: ct.add.map(f32_bits),
            linear: [f32_bits(xf.m[0]), f32_bits(xf.m[1]), f32_bits(xf.m[2]), f32_bits(xf.m[3])],
        }
    }
}

/// Whether the stroke's paint is fully opaque and the item colour transform leaves alpha at 1.
/// Non-opaque runs stay unjoined (so overlapping strokes keep their composited darkness) and
/// still act as blocking ends at corners.
fn is_opaque(st: &Stroke, ct: &ColorTransform) -> bool {
    st.color.a >= 1.0 && ct.apply(st.color).a >= 1.0
}

fn path_edges(p: &Path) -> usize {
    p.cmds.iter().filter(|c| matches!(c, PathCmd::LineTo(_) | PathCmd::QuadTo(_, _) | PathCmd::CubicTo(_, _, _))).count()
}

/// One raw stroke item fed into [`plan_stroke_joins`].
struct StrokeRecord<'a, S> {
    scope: S,
    path: &'a Path,
    transform: Affine,
    /// `Some(key)` when eligible to join; `None` when it only blocks corners in `scope`.
    joinable: Option<StyleKey>,
    /// Follows the record before it in the same merged drawing. A run never crosses into another
    /// drawing (a group's raw shapes are a drawing of their own, ADR 0073), even on one layer.
    continues: bool,
}

/// Disjoint-set union find over `0..n` (for grouping multi-subpath items cleanly).
struct UnionFind {
    parent: Vec<usize>,
}

impl UnionFind {
    fn new(n: usize) -> UnionFind {
        UnionFind { parent: (0..n).collect() }
    }

    fn find(&mut self, mut x: usize) -> usize {
        while let Some(&p) = self.parent.get(x) {
            if p == x {
                break;
            }
            if let Some(&gp) = self.parent.get(p)
                && let Some(slot) = self.parent.get_mut(x)
            {
                *slot = gp;
            }
            x = p;
        }
        x
    }

    fn union(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            let (lo, hi) = if ra < rb { (ra, rb) } else { (rb, ra) };
            if let Some(slot) = self.parent.get_mut(hi) {
                *slot = lo;
            }
        }
    }
}

/// Core linear-time raw-stroke join planner shared by [`record_display_joins`], HTML export and
/// Convert Lines to Fills. Returns the recorded joins and the counted work (lookup steps +
/// segments moved).
fn plan_stroke_joins<S: Eq + Hash + Copy>(records: &[Option<StrokeRecord<'_, S>>], max_edges: usize) -> (Vec<StrokeJoin>, usize) {
    if records.len() < 2 || max_edges == 0 {
        return (Vec::new(), 0);
    }
    // Pass 1: find contiguous runs of length >= 2 with the same (scope, style).
    // Fast path: allocates nothing when no two adjacent items can join.
    let mut runs: Vec<(S, std::ops::Range<usize>)> = Vec::new();
    let mut active_scopes: HashSet<S> = HashSet::new();
    let mut i = 0;
    while i < records.len() {
        let Some(first) = records.get(i).and_then(Option::as_ref) else {
            i += 1;
            continue;
        };
        let Some(key) = first.joinable else {
            i += 1;
            continue;
        };
        let start = i;
        i += 1;
        while let Some(next) = records.get(i).and_then(Option::as_ref) {
            if next.continues && next.scope == first.scope && next.joinable == Some(key) {
                i += 1;
            } else {
                break;
            }
        }
        if i - start >= 2 {
            active_scopes.insert(first.scope);
            runs.push((first.scope, start..i));
        }
    }
    if runs.is_empty() {
        return (Vec::new(), 0);
    }

    // Pass 2: build one stage-space endpoint grid per active scope from EVERY raw stroke in that
    // scope (joinable or blocking, even across intervening fills or different styles) so 3-way
    // junctions stay unjoined.
    // A grid costs one step per path command of the strokes in its scope, and the grids of one
    // frame share `MAX_GRID_STEPS_PER_EDGE * max_edges` steps. A scope whose whole grid does not
    // fit gets none and its runs stay unjoined: a partial grid could miss a junction's third end.
    let mut cost: HashMap<S, usize> = HashMap::with_capacity(active_scopes.len());
    for rec in records.iter().flatten() {
        if active_scopes.contains(&rec.scope) {
            let c = cost.entry(rec.scope).or_default();
            *c = c.saturating_add(rec.path.cmds.len());
        }
    }
    let mut steps_left = max_edges.saturating_mul(MAX_GRID_STEPS_PER_EDGE);
    let mut admitted: HashSet<S> = HashSet::with_capacity(active_scopes.len());
    for (scope, _) in &runs {
        if active_scopes.remove(scope) {
            let c = cost.get(scope).copied().unwrap_or(0);
            if c <= steps_left {
                steps_left -= c;
                admitted.insert(*scope);
            }
        }
    }
    let tol = anicraft_geom::planar::SNAP;
    let mut grids: HashMap<S, EndpointGrid> = HashMap::with_capacity(admitted.len());
    for rec in records.iter().flatten() {
        if admitted.contains(&rec.scope) {
            grids.entry(rec.scope).or_insert_with(|| EndpointGrid::new(tol)).push_open_ends(rec.path, &rec.transform);
        }
    }

    // Pass 3: chain each contiguous run through `geom::morph::chain_pieces_with_grid`, bounded by
    // `max_edges` across the whole frame.
    let mut budget_left = max_edges;
    let mut joins: Vec<StrokeJoin> = Vec::new();
    let mut total_work = 0usize;
    for (scope, range) in runs {
        if budget_left == 0 {
            break;
        }
        let Some(grid) = grids.get(&scope) else { continue };
        let mut pieces: Vec<Path> = Vec::new();
        let mut indices: Vec<usize> = Vec::new();
        let mut used = 0usize;
        let mut hit_cap = false;
        for idx in range {
            let Some(rec) = records.get(idx).and_then(Option::as_ref) else { continue };
            let edges = path_edges(rec.path);
            if used.saturating_add(edges) > budget_left {
                hit_cap = true;
                break;
            }
            used += edges;
            pieces.push(rec.path.transformed(&rec.transform));
            indices.push(idx);
        }
        if hit_cap {
            budget_left = 0;
        } else {
            budget_left = budget_left.saturating_sub(used);
        }
        if pieces.len() < 2 {
            if hit_cap {
                break;
            }
            continue;
        }
        let (chained, steps) = chain_pieces_with_grid(&pieces, grid, tol);
        total_work = total_work.saturating_add(steps);
        if !chained.iter().any(|(_, tags)| tags.len() >= 2) {
            if hit_cap {
                break;
            }
            continue;
        }
        // Group items connected by any merged chain so multi-subpath items never lose a subpath,
        // while items that did not join anything stay completely untouched.
        let mut uf = UnionFind::new(pieces.len());
        let mut participated = vec![false; pieces.len()];
        for (_, tags) in &chained {
            if tags.len() >= 2
                && let Some(&first_tag) = tags.first()
            {
                for &t in tags {
                    if let Some(p) = participated.get_mut(t) {
                        *p = true;
                    }
                    uf.union(first_tag, t);
                }
            }
        }
        let mut comp_paths: HashMap<usize, Path> = HashMap::new();
        let mut comp_members: HashMap<usize, Vec<usize>> = HashMap::new();
        for (local_i, &joined) in participated.iter().enumerate() {
            if joined
                && let Some(&orig_idx) = indices.get(local_i)
            {
                comp_members.entry(uf.find(local_i)).or_default().push(orig_idx);
            }
        }
        for (sub_path, tags) in chained {
            let Some(&first_tag) = tags.first() else { continue };
            if !participated.get(first_tag).copied().unwrap_or(false) {
                continue;
            }
            let root = uf.find(first_tag);
            comp_paths.entry(root).or_default().cmds.extend(sub_path.cmds);
        }
        // Deterministic order by component's first item index.
        let mut roots: Vec<usize> = comp_members.keys().copied().collect();
        roots.sort_unstable();
        for root in roots {
            let (Some(mut members), Some(stage_path)) = (comp_members.remove(&root), comp_paths.remove(&root)) else { continue };
            members.sort_unstable();
            members.dedup();
            let Some(&at) = members.first() else { continue };
            let Some(rec) = records.get(at).and_then(Option::as_ref) else { continue };
            let Some(inv) = rec.transform.inverse() else { continue };
            let local_path = stage_path.transformed(&inv);
            joins.push(StrokeJoin { at, replaces: members, path: Arc::new(local_path), target: None });
        }
        if hit_cap {
            break;
        }
    }
    (joins, total_work)
}

type DisplayScope = (LayerId, Option<u32>, Option<u32>, Option<u32>);

fn display_record(it: &DisplayItem) -> Option<StrokeRecord<'_, DisplayScope>> {
    if !it.merge || it.fill.is_some() || it.outline.is_some() || it.guide || it.masks.is_some() || it.warp.is_some() || !it.transform.is_finite() {
        return None;
    }
    let st = it.stroke.as_ref().filter(|s| s.width.is_finite() && s.width > 0.0)?;
    let joinable = if st.profile.is_none()
        && st.style.dash.is_none()
        && is_opaque(st, &it.color)
        && it.transform.inverse().is_some()
        && it.transform.mean_scale() > 1e-6
    {
        Some(StyleKey::of(st, &it.color, &it.transform))
    } else {
        None
    };
    Some(StrokeRecord { scope: (it.layer, it.clip, it.masks, it.group), path: &it.path, transform: it.transform, joinable, continues: it.joins })
}

/// Computes and records raw stroke corner joins on `dl` once (using [`MAX_JOIN_EDGES`]).
/// `dl.items` and `dl.links` are untouched.
pub fn record_display_joins(dl: &mut DisplayList) {
    record_display_joins_with_cap(dl, MAX_JOIN_EDGES);
}

/// [`record_display_joins`] with an explicit edge cap, returning the counted chaining work.
pub fn record_display_joins_with_cap(dl: &mut DisplayList, max_edges: usize) -> usize {
    let records: Vec<Option<StrokeRecord<'_, DisplayScope>>> = dl.items.iter().map(display_record).collect();
    let (mut joins, work) = plan_stroke_joins(&records, max_edges);
    for j in &mut joins {
        let Some(first) = dl.items.get(j.at) else { continue };
        let Some(style) = records.get(j.at).and_then(Option::as_ref).and_then(|r| r.joinable) else { continue };
        let Some(items) = j
            .replaces
            .iter()
            .map(|&r| dl.items.get(r).map(|it| ReplacedItem { element: it.element, transform: it.transform, path: it.path.clone() }))
            .collect::<Option<Vec<_>>>()
        else {
            continue;
        };
        j.target = Some(JoinTarget { layer: first.layer, style, items });
    }
    dl.stroke_joins = joins;
    work
}

fn element_record(el: &Element, eligible: bool) -> Option<StrokeRecord<'_, u8>> {
    let ElementKind::Shape(s) = &el.kind else { return None };
    if !s.merge || s.fill.is_some() || s.warp.is_some() || !el.transform.is_finite() {
        return None;
    }
    let st = s.stroke.as_ref().filter(|st| st.width.is_finite() && st.width > 0.0)?;
    let ct = el.color.transform();
    let joinable = if eligible
        && st.profile.is_none()
        && st.style.dash.is_none()
        && is_opaque(st, &ct)
        && el.transform.inverse().is_some()
        && el.transform.mean_scale() > 1e-6
    {
        Some(StyleKey::of(st, &ct, &el.transform))
    } else {
        None
    };
    Some(StrokeRecord { scope: 0, path: &s.path, transform: el.transform, joinable, continues: true })
}

/// Plans raw stroke corner joins over one layer's or group's elements. Elements for which
/// `eligible` returns `false` (e.g. unselected lines in Convert Lines to Fills) are never joined
/// themselves, but raw strokes among them still count as blocking ends at corners.
pub fn plan_element_joins(els: &[Arc<Element>], eligible: impl Fn(&Element) -> bool) -> Vec<StrokeJoin> {
    let records: Vec<Option<StrokeRecord<'_, u8>>> = els.iter().map(|el| element_record(el, eligible(el))).collect();
    plan_stroke_joins(&records, MAX_JOIN_EDGES).0
}

/// Element-level form of [`record_display_joins`] for callers that work directly on evaluated
/// keyframe elements (HTML export). Contiguous opaque raw stroke runs of one style that meet at
/// plain corners are returned already chained; borrowed unchanged when nothing joins.
pub fn join_raw_stroke_elements(els: &[Arc<Element>]) -> Cow<'_, [Arc<Element>]> {
    let joins = plan_element_joins(els, |_| true);
    if joins.is_empty() {
        return Cow::Borrowed(els);
    }
    let n = els.len();
    let mut replace_path: Vec<Option<&Arc<Path>>> = vec![None; n];
    let mut skip = vec![false; n];
    for j in &joins {
        if let Some(slot) = replace_path.get_mut(j.at) {
            *slot = Some(&j.path);
        }
        for &r in &j.replaces {
            if r != j.at
                && let Some(s) = skip.get_mut(r)
            {
                *s = true;
            }
        }
    }
    let mut out = Vec::with_capacity(n);
    for (idx, el) in els.iter().enumerate() {
        if skip.get(idx).copied().unwrap_or(false) {
            continue;
        }
        if let Some(path) = replace_path.get(idx).copied().flatten()
            && let ElementKind::Shape(s) = &el.kind
        {
            let mut joined = (**el).clone();
            joined.kind = ElementKind::Shape(Shape { path: path.clone(), ..s.clone() });
            out.push(Arc::new(joined));
        } else {
            out.push(el.clone());
        }
    }
    Cow::Owned(out)
}
