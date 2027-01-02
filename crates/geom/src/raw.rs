//! Editing raw shapes that share edges and points (ADR 0041). A layer's merged drawing is one
//! element per fill region and per stroke run (ADR 0031), so a corner or an edge they share is
//! stored once in each of them. Bending an edge or moving a point with the Selection tool has to
//! change every copy the same way, so the drawing stays joined. These are the pure parts: finding
//! the copies of an edge in a path and replacing them, making sure a path has an anchor where
//! another shape ends, and the nearest point on a curve (for snapping).

use crate::walk::cubic_point;
use crate::{Affine, Path, PathCmd, Vec2};

/// A cubic Bézier segment: start, two control points, end.
pub type Cubic = [Vec2; 4];

/// Most commands one pass looks at (keeps an edit's cost bounded).
const MAX_CMDS: usize = 100_000;

/// Segment `cmd` of `path` as a cubic from where it starts (lines and quadratics raised exactly).
/// `None` for anything that is not a segment.
pub fn segment_cubic(path: &Path, cmd: usize) -> Option<Cubic> {
    let s = path.segment_start(cmd)?;
    cubic_from(s, path.cmds.get(cmd)?)
}

/// The cubic of segment command `cmd` that starts at `s` (`None` for a move or a close).
fn cubic_from(s: Vec2, cmd: &PathCmd) -> Option<Cubic> {
    Some(match *cmd {
        PathCmd::LineTo(p) => [s, s.lerp(p, 1.0 / 3.0), s.lerp(p, 2.0 / 3.0), p],
        PathCmd::QuadTo(c, p) => [s, s.lerp(c, 2.0 / 3.0), p.lerp(c, 2.0 / 3.0), p],
        PathCmd::CubicTo(a, b, p) => [s, a, b, p],
        _ => return None,
    })
}

/// `c` mapped by `m` (an affine map takes control points to control points exactly).
pub fn transform(c: &Cubic, m: &Affine) -> Cubic {
    c.map(|p| m.apply(p))
}

fn split(c: &Cubic, t: f32) -> (Cubic, Cubic) {
    let (a, b, d) = (c[0].lerp(c[1], t), c[1].lerp(c[2], t), c[2].lerp(c[3], t));
    let (e, f) = (a.lerp(b, t), b.lerp(d, t));
    let m = e.lerp(f, t);
    ([c[0], a, e, m], [m, f, d, c[3]])
}

/// The part of `c` from `t0` to `t1` (reversed when `t1 < t0`).
pub fn sub(c: &Cubic, t0: f32, t1: f32) -> Cubic {
    if t1 < t0 {
        let r = sub(c, t1, t0);
        return [r[3], r[2], r[1], r[0]];
    }
    let left = if t1 >= 1.0 { *c } else { split(c, t1.max(0.0)).0 };
    if t0 <= 0.0 || t1 <= 0.0 {
        return left;
    }
    split(&left, (t0 / t1).clamp(0.0, 1.0)).1
}

/// The parameter on `c` nearest `p`, and the distance.
pub fn nearest(c: &Cubic, p: Vec2) -> (f32, f32) {
    const N: usize = 32;
    let mut best = (0.0f32, f32::INFINITY);
    for i in 0..=N {
        let t = i as f32 / N as f32;
        let d = cubic_point(c, t).distance(p);
        if d < best.1 {
            best = (t, d);
        }
    }
    // Golden-section search around the best sample.
    let (mut lo, mut hi) = ((best.0 - 1.0 / N as f32).max(0.0), (best.0 + 1.0 / N as f32).min(1.0));
    const G: f32 = 0.618_034;
    for _ in 0..30 {
        let (m1, m2) = (hi - (hi - lo) * G, lo + (hi - lo) * G);
        if cubic_point(c, m1).distance(p) < cubic_point(c, m2).distance(p) {
            hi = m2;
        } else {
            lo = m1;
        }
    }
    let t = 0.5 * (lo + hi);
    let d = cubic_point(c, t).distance(p);
    if d < best.1 { (t, d) } else { best }
}

fn bounds_meet(a: &Cubic, b: &Cubic, pad: f32) -> bool {
    let lo = |c: &Cubic| c.iter().fold(Vec2::new(f32::INFINITY, f32::INFINITY), |m, p| Vec2::new(m.x.min(p.x), m.y.min(p.y)));
    let hi = |c: &Cubic| c.iter().fold(Vec2::new(f32::NEG_INFINITY, f32::NEG_INFINITY), |m, p| Vec2::new(m.x.max(p.x), m.y.max(p.y)));
    let (al, ah, bl, bh) = (lo(a), hi(a), lo(b), hi(b));
    al.x <= bh.x + pad && bl.x <= ah.x + pad && al.y <= bh.y + pad && bl.y <= ah.y + pad
}

/// Where `c` runs along `of`: the parameters on `of` of its two ends, when both ends and three
/// points between lie within `tol` of it and it is not a single point there.
fn along(c: &Cubic, of: &Cubic, tol: f32) -> Option<(f32, f32)> {
    // The seam of a loop is both t=0 and t=1. Search both halves so
    // nearest cannot discard the right side of a cut near the seam.
    if of[0] == of[3] {
        if c.iter().all(|p| *p == c[0]) || of.iter().all(|p| *p == of[0]) {
            return None;
        }
        let (first, second) = split(of, 0.5);
        let candidates = |p| [nearest(&first, p).0 * 0.5, (1.0 + nearest(&second, p).0) * 0.5];
        let ends = candidates(c[3]);
        let mut best = None;
        for a in candidates(c[0]) {
            for b in ends {
                if a == b {
                    continue;
                }
                let piece = sub(of, a, b);
                let error = piece.iter().zip(c).map(|(p, q)| p.distance(*q)).fold(0.0, f32::max);
                if error <= tol && best.is_none_or(|(_, _, d)| error < d) {
                    best = Some((a, b, error));
                }
            }
        }
        return best.map(|(a, b, _)| (a, b));
    }
    // A cubic may pass through its end earlier. A full copy is unambiguous
    // even when nearest would pick that earlier parameter.
    if c == of {
        return Some((0.0, 1.0));
    }
    let reversed = [of[3], of[2], of[1], of[0]];
    if *c == reversed {
        return Some((1.0, 0.0));
    }
    // A round trip through stage space can shift a copy slightly. If both
    // directions fit on a short edge, take the closer control polygon.
    let error = |other: &Cubic| c.iter().zip(other).map(|(a, b)| a.distance(*b)).fold(0.0, f32::max);
    let (forward, backward) = (error(of), error(&reversed));
    if forward.min(backward) <= tol {
        return Some(if forward <= backward { (0.0, 1.0) } else { (1.0, 0.0) });
    }
    let (u0, d0) = nearest(of, c[0]);
    let (u1, d1) = nearest(of, c[3]);
    // Even a tiny parameter interval can span a visible edge on a long path.
    if d0 > tol || d1 > tol || u0 == u1 {
        return None;
    }
    [0.25, 0.5, 0.75].iter().all(|&t| nearest(of, cubic_point(c, t)).1 <= tol).then_some((u0, u1))
}

/// The control polygon bounds the length of the actual stretch, even on a
/// loop where the endpoints alone can be arbitrarily close together.
fn within_snap(c: &Cubic, a: f32, b: f32, tol: f32) -> bool {
    if a == b {
        return true;
    }
    let [p, h, k, q] = sub(c, a, b);
    p.distance(h) + h.distance(k) + k.distance(q) <= tol
}

/// `piece` with its ends moved onto `a` and `b`, the handles moving with them (the anchors of a
/// path stay exactly where they were, so it stays joined to its neighbours).
fn pinned(piece: &Cubic, a: Vec2, b: Vec2) -> PathCmd {
    PathCmd::CubicTo(piece[1] + (a - piece[0]), piece[2] + (b - piece[3]), b)
}

/// Replaces every stretch of `path` that runs along `old` with the same stretch of `new`.
/// Returns how many segments changed.
pub fn follow(path: &mut Path, old: &Cubic, new: &Cubic, tol: f32) -> usize {
    follow_all(path, &[(*old, *new)], tol)
}

/// Match all edits against each original segment before writing any of its
/// replacements. A bent edge can coincide with a neighbour's old position.
/// Endpoints stay pinned until the caller moves the shared anchors.
pub fn follow_all(path: &mut Path, edits: &[(Cubic, Cubic)], tol: f32) -> usize {
    if !(tol.is_finite() && tol > 0.0) || edits.iter().any(|(old, new)| !old.iter().chain(new).all(|p| p.is_finite())) {
        return 0;
    }
    let mut changed = 0;
    let mut k = 0;
    let mut spans = Vec::new();
    // Pinned replacements keep the endpoints. Carry the pen forward instead
    // of walking the whole prefix again for each segment.
    let (mut pen, mut start) = (Vec2::ZERO, Vec2::ZERO);
    while k < path.cmds.len().min(MAX_CMDS) {
        let cmd = &path.cmds[k];
        let Some(s) = cubic_from(pen, cmd) else {
            if let PathCmd::MoveTo(p) = *cmd {
                start = p;
            }
            pen = start;
            k += 1;
            continue;
        };
        pen = s[3];
        spans.clear();
        for (old, new) in edits {
            if !bounds_meet(&s, old, tol) {
                continue;
            }
            if let Some((u0, u1)) = along(&s, old, tol) {
                // The whole segment follows this edge, possibly in reverse.
                spans.clear();
                spans.push((0.0, 1.0, sub(new, u0, u1)));
                break;
            }
            if let Some((a, b)) = along(old, &s, tol) {
                let piece = if a < b { *new } else { [new[3], new[2], new[1], new[0]] };
                spans.push((a.min(b), a.max(b), piece));
            }
        }
        // Cut from the end so the unprocessed prefix stays at k. Its
        // parameter range in the original segment shrinks to [0, limit].
        spans.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut next = k + 1;
        let (mut limit, mut end) = (1.0, s[3]);
        for &(lo, hi, piece) in &spans {
            if lo >= limit {
                continue;
            }
            // Snap to the end of the remaining prefix before converting
            // the lower cut to a parameter on that prefix.
            let hi = if within_snap(&s, hi, limit, tol) { limit } else { hi };
            if hi > limit {
                continue;
            }
            if hi < limit {
                let Some(cut) = path.split_segment_from(k, s[0], hi / limit) else { break };
                next += 1;
                end = cut;
            }
            let mut begin = s[0];
            let lo = if within_snap(&s, 0.0, lo, tol) { 0.0 } else { lo };
            if lo > 0.0 {
                let Some(cut) = path.split_segment_from(k, s[0], lo / hi) else { break };
                next += 1;
                begin = cut;
            }
            if let Some(c) = path.cmds.get_mut(k + usize::from(lo > 0.0)) {
                *c = pinned(&piece, begin, end);
                changed += 1;
            }
            (limit, end) = (lo, begin);
        }
        k = next;
    }
    changed
}

/// The anchors of `path` at `p` (within `tol`), as the commands that name them. When none is
/// there but a segment passes within `tol` (another shape ends on this one's edge), the segment
/// is split there first, so the point can move with the shapes that end on it.
pub fn anchors_at(path: &mut Path, p: Vec2, tol: f32) -> Vec<usize> {
    anchors_at_transformed(path, &Affine::IDENTITY, p, tol)
}

/// As [`anchors_at`], measuring both anchor and segment distances in the space of
/// `p` and `tol`. Splitting at the resulting parameter keeps the path local.
pub fn anchors_at_transformed(path: &mut Path, m: &Affine, p: Vec2, tol: f32) -> Vec<usize> {
    let found: Vec<_> = path.editable_anchors().into_iter().filter(|(_, q)| m.apply(*q).distance(p) <= tol).map(|(i, _)| i).collect();
    if !found.is_empty() || path.cmds.len() >= MAX_CMDS {
        return found;
    }
    match path.nearest_segment(p, m) {
        Some((cmd, t, d)) if d <= tol && t > 0.0 && t < 1.0 && path.split_segment(cmd, t) => vec![cmd],
        _ => Vec::new(),
    }
}

// ----- points shared by several shapes (ADR 0045) ------------------------------------------------

/// One segment of a subpath: a cubic, and whether it is a straight line (kept a line when the path
/// is written back).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seg {
    pub c: Cubic,
    pub line: bool,
}

impl Seg {
    pub fn line(a: Vec2, b: Vec2) -> Seg {
        Seg { c: [a, a.lerp(b, 1.0 / 3.0), a.lerp(b, 2.0 / 3.0), b], line: true }
    }
    /// The same segment run the other way.
    pub fn reversed(&self) -> Seg {
        Seg { c: [self.c[3], self.c[2], self.c[1], self.c[0]], line: self.line }
    }
}

/// A subpath as its segments, each starting where the one before ends. A closed one ends where
/// it starts.
#[derive(Clone, Debug, PartialEq)]
pub struct Sub {
    pub segs: Vec<Seg>,
    pub closed: bool,
}

/// `path` as subpaths (a `Close` that draws an edge back to the start gets that edge as a line;
/// a lone move is dropped).
pub fn subpaths(path: &Path) -> Vec<Sub> {
    let mut p = path.clone();
    p.close_explicitly();
    let mut out: Vec<Sub> = Vec::new();
    let mut cur: Option<Sub> = None;
    // Where the pen is and where the current subpath began, carried along the commands so each
    // segment's start is known without rescanning the path (a rescan per segment is quadratic, #1042).
    let (mut pen, mut start) = (Vec2::ZERO, Vec2::ZERO);
    for k in 0..p.cmds.len().min(MAX_CMDS) {
        match p.cmds.get(k) {
            Some(&PathCmd::MoveTo(q)) => {
                (pen, start) = (q, q);
                out.extend(cur.take().filter(|s| !s.segs.is_empty()));
                cur = Some(Sub { segs: Vec::new(), closed: false });
            }
            Some(PathCmd::Close) => {
                pen = start;
                if let Some(mut s) = cur.take().filter(|s| !s.segs.is_empty()) {
                    s.closed = true;
                    out.push(s);
                }
            }
            Some(cmd) => {
                if let Some(c) = cubic_from(pen, cmd) {
                    pen = c[3];
                    let seg = Seg { c, line: matches!(cmd, PathCmd::LineTo(_)) };
                    cur.get_or_insert_with(|| Sub { segs: Vec::new(), closed: false }).segs.push(seg);
                }
            }
            None => break,
        }
    }
    out.extend(cur.filter(|s| !s.segs.is_empty()));
    out
}

/// The path of `subs` (lines as lines, everything else as cubics).
pub fn from_subpaths(subs: &[Sub]) -> Path {
    let mut p = Path::new();
    for s in subs {
        let Some(first) = s.segs.first() else { continue };
        p.move_to(first.c[0]);
        for g in &s.segs {
            if g.line {
                p.line_to(g.c[3]);
            } else {
                p.cubic_to(g.c[1], g.c[2], g.c[3]);
            }
        }
        if s.closed {
            p.close();
        }
    }
    p
}

/// The segments of `subs` that start or end at `at` (within `tol`), each as the edge leaving
/// `at` (reversed when it ends there).
pub fn edges_at(subs: &[Sub], at: Vec2, tol: f32) -> Vec<Seg> {
    let mut out = Vec::new();
    for s in subs {
        for g in &s.segs {
            if g.c[0].distance(at) <= tol {
                out.push(*g);
            }
            if g.c[3].distance(at) <= tol {
                out.push(g.reversed());
            }
        }
    }
    out
}

/// Whether two edges leaving one anchor are the same edge: their far ends and points along them
/// within `tol`.
pub fn same_edge(a: &Seg, b: &Seg, tol: f32) -> bool {
    a.c[3].distance(b.c[3]) <= tol && [0.25f32, 0.5, 0.75].iter().all(|&t| cubic_point(&a.c, t).distance(cubic_point(&b.c, t)) <= tol * 2.0)
}

/// The edges among `edges` that are distinct ([`same_edge`]), in order.
pub fn distinct_edges(edges: impl IntoIterator<Item = Seg>, tol: f32) -> Vec<Seg> {
    let mut out: Vec<Seg> = Vec::new();
    for e in edges {
        if !out.iter().any(|x| same_edge(x, &e, tol)) {
            out.push(e);
        }
    }
    out
}

/// The one edge in place of the edges `a` and `b` that leave an anchor: from `a`'s far end to
/// `b`'s. Two lines make a line; anything else the cubic that fits both best, keeping the
/// directions they leave their far ends in ([`Path::merge_at`]'s fit).
pub fn join(a: &Seg, b: &Seg) -> Option<Seg> {
    if a.line && b.line {
        return Some(Seg::line(a.c[3], b.c[3]));
    }
    let c = crate::edit::merge_cubics(a.reversed().c, b.c)?;
    Some(Seg { c, line: false })
}

/// The edges `a` and `b` that leave one anchor, made smooth there: their handles at the anchor on
/// one line, along the direction from `a`'s far end to `b`'s, each a third of its edge's chord
/// long ([`Path::make_smooth`]). `None` when the far ends coincide.
pub fn smooth_pair(a: &Seg, b: &Seg) -> Option<(Seg, Seg)> {
    let at = a.c[0];
    let dir = (b.c[3] - a.c[3]).normalized();
    if dir == Vec2::ZERO {
        return None;
    }
    let ha = at - dir * (at.distance(a.c[3]) / 3.0);
    let hb = at + dir * (at.distance(b.c[3]) / 3.0);
    let (na, nb) = (Seg { c: [at, ha, a.c[2], a.c[3]], line: false }, Seg { c: [at, hb, b.c[2], b.c[3]], line: false });
    (na.c.iter().chain(&nb.c).all(|p| p.is_finite())).then_some((na, nb))
}

/// `e` (leaving an anchor) with its handle at the anchor set to `handle` (stage-space position).
/// Straight lines keep their far end as a corner. `None` when non-finite.
pub fn with_handle(e: &Seg, handle: Vec2) -> Option<Seg> {
    if !handle.is_finite() {
        return None;
    }
    let far_h = if e.line { e.c[3] } else { e.c[2] };
    let out = Seg { c: [e.c[0], handle, far_h, e.c[3]], line: false };
    out.c.iter().all(|p| p.is_finite()).then_some(out)
}

/// `e` (leaving an anchor) with its handle at the anchor drawn in onto it: a corner there. `None`
/// when it has none to draw in (a line, or a handle already on the anchor).
pub fn corner(e: &Seg) -> Option<Seg> {
    (!e.line && e.c[1].distance(e.c[0]) > 1e-4).then_some(Seg { c: [e.c[0], e.c[0], e.c[2], e.c[3]], line: false })
}

/// Handles at one anchor lying on one line, on opposite sides, within this angle's sine (3°): a
/// smooth anchor.
const SMOOTH_SIN: f32 = 0.052;

/// Whether the handles `h` and `k` of the anchor `a` make it smooth: both off the anchor, on one
/// line through it, on opposite sides.
pub fn smooth_at(a: Vec2, h: Vec2, k: Vec2) -> bool {
    let (u, v) = (h - a, k - a);
    let (lu, lv) = (u.length(), v.length());
    lu > 1e-4 && lv > 1e-4 && u.dot(v) < 0.0 && (u.cross(v) / (lu * lv)).abs() <= SMOOTH_SIN
}

/// `k` turned about the anchor `a` so it lies opposite `h`, keeping its length (the other handle
/// of a smooth anchor while `h` is dragged). `k` itself when `h` is on the anchor.
pub fn turned_opposite(a: Vec2, h: Vec2, k: Vec2) -> Vec2 {
    let dir = (h - a).normalized();
    if dir == Vec2::ZERO {
        return k;
    }
    a - dir * a.distance(k)
}

/// Deletes the anchor at `at` (within `tol`) from `subs`, where the drawing has the distinct
/// edges `edges` leaving it.
///
/// * Two edges: every copy of either becomes `joined` (the edge from the first's far end to the
///   second's, see [`join`]). A run through the anchor takes it once in place of both; a line
///   ending there now runs along the whole new edge, so the drawing stays connected.
/// * One edge (the free end of lines): the segment there goes.
///
/// Returns whether anything changed. Subpaths may be left empty or flat: see [`tidy`].
pub fn delete_anchor(subs: &mut [Sub], at: Vec2, edges: &[Seg], joined: Option<&Seg>, tol: f32) -> bool {
    let which = |e: &Seg| edges.iter().position(|x| same_edge(x, e, tol));
    let toward = |from: usize| -> Option<Seg> {
        // The new edge leaving the far end of edge `from` (towards the other edge's far end).
        let j = joined?;
        Some(if from == 0 { *j } else { j.reversed() })
    };
    let mut changed = false;
    for s in subs.iter_mut() {
        // Each pass takes one vertex at `at`; bounded by the segments there are.
        for _ in 0..=s.segs.len() {
            let Some(step) = vertex_at(s, at, tol) else { break };
            let done = match step {
                Vertex::Through(v) => {
                    // in: segs[v - 1] arrives, out: segs[v] leaves (v ≥ 1 after rotation).
                    let (Some(inn), Some(out)) = (s.segs.get(v - 1).copied(), s.segs.get(v).copied()) else { break };
                    match (which(&inn.reversed()), which(&out), edges.len()) {
                        (Some(a), Some(b), 2) if a != b => match toward(a) {
                            Some(n) => {
                                s.segs.splice(v - 1..=v, [n]);
                                true
                            }
                            None => false,
                        },
                        _ => false,
                    }
                }
                Vertex::Start => match (s.segs.first().and_then(which), edges.len()) {
                    // The new first segment ends where the old one did.
                    (Some(a), 2) => match (toward(1 - a), s.segs.first_mut()) {
                        (Some(n), Some(first)) => {
                            *first = n;
                            true
                        }
                        _ => false,
                    },
                    (Some(_), 1) => {
                        s.segs.remove(0);
                        true
                    }
                    _ => false,
                },
                Vertex::End => {
                    match (s.segs.last().and_then(|g| which(&g.reversed())), edges.len()) {
                        (Some(a), 2) => match (toward(a), s.segs.last_mut()) {
                            (Some(n), Some(last)) => {
                                *last = n;
                                true
                            }
                            _ => false,
                        },
                        (Some(_), 1) => {
                            s.segs.pop();
                            true
                        }
                        _ => false,
                    }
                }
            };
            if !done {
                break;
            }
            changed = true;
        }
    }
    changed
}

/// Where a subpath has a vertex at a point.
enum Vertex {
    /// Between segments `v - 1` and `v` (a closed subpath is turned so `v ≥ 1`).
    Through(usize),
    /// An open subpath's start or end.
    Start,
    End,
}

fn vertex_at(s: &mut Sub, at: Vec2, tol: f32) -> Option<Vertex> {
    let n = s.segs.len();
    if n == 0 {
        return None;
    }
    if s.closed {
        let v = s.segs.iter().position(|g| g.c[0].distance(at) <= tol)?;
        // Turn the loop so the vertex is not at the seam.
        let turn = if v == 0 { n - 1 } else { 0 };
        s.segs.rotate_left(turn);
        return Some(Vertex::Through(if v == 0 { 1 } else { v }));
    }
    if s.segs.first().is_some_and(|g| g.c[0].distance(at) <= tol) {
        return Some(Vertex::Start);
    }
    if s.segs.last().is_some_and(|g| g.c[3].distance(at) <= tol) {
        return Some(Vertex::End);
    }
    (1..n).find(|&v| s.segs.get(v).is_some_and(|g| g.c[0].distance(at) <= tol)).map(Vertex::Through)
}

/// Drops the subpaths an edit left with nothing to show: no segments, no length, or (when
/// `filled`) a closed outline with no area.
pub fn tidy(subs: &mut Vec<Sub>, filled: bool) {
    subs.retain(|s| {
        let pts: Vec<Vec2> = s.segs.iter().flat_map(|g| (0..8).map(move |i| cubic_point(&g.c, i as f32 / 8.0))).chain(s.segs.last().map(|g| g.c[3])).collect();
        let length: f32 = pts.windows(2).map(|w| w.first().zip(w.get(1)).map_or(0.0, |(a, b)| a.distance(*b))).sum();
        if s.segs.is_empty() || length <= 1e-3 {
            return false;
        }
        if filled && s.closed {
            let area: f32 = pts.windows(2).map(|w| w.first().zip(w.get(1)).map_or(0.0, |(a, b)| a.cross(*b))).sum::<f32>() * 0.5;
            return area.abs() > 1e-3;
        }
        true
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(a: (f32, f32), b: (f32, f32)) -> Cubic {
        let (a, b) = (Vec2::new(a.0, a.1), Vec2::new(b.0, b.1));
        [a, a.lerp(b, 1.0 / 3.0), a.lerp(b, 2.0 / 3.0), b]
    }

    #[test]
    fn a_round_trip_through_stage_space_keeps_the_whole_bend() {
        let mut path = Path::from_svg("M0 0 C300 0 -200 0 100 0 C-200 0 300 0 0 0").unwrap();
        let old = segment_cubic(&path, 1).unwrap();
        let m = Affine::translate(10.0, 0.0).mul(&Affine::scale(1.1, 1.0));
        let stage = transform(&old, &m);
        let inv = m.inverse().unwrap();
        let mut bent = stage;
        bent[1].y += 40.0;
        bent[2].y += 40.0;
        follow(&mut path, &transform(&stage, &inv), &transform(&bent, &inv), 0.2);
        for cmd in [1, 2] {
            let actual = transform(&segment_cubic(&path, cmd).unwrap(), &m);
            assert!(cubic_point(&actual, 0.5).distance(cubic_point(&bent, 0.5)) < 0.01);
        }
    }

    #[test]
    fn a_cubic_that_revisits_its_end_follows_the_whole_bend() {
        // The end also lies at t=1/4, so its nearest parameter is ambiguous.
        let old = [Vec2::ZERO, Vec2::new(300.0, 0.0), Vec2::new(-200.0, 0.0), Vec2::new(100.0, 0.0)];
        let lift = Vec2::new(0.0, 40.0);
        let new = [old[0], old[1] + lift, old[2] + lift, old[3]];
        let mut p = Path::new();
        p.move_to(old[0]).cubic_to(old[1], old[2], old[3]).cubic_to(old[2], old[1], old[0]);
        follow(&mut p, &old, &new, 0.2);
        assert_eq!(segment_cubic(&p, 1), Some(new));
        assert_eq!(segment_cubic(&p, 2), Some([new[3], new[2], new[1], new[0]]));
    }

    #[test]
    fn follow_matches_a_closed_cubic_in_both_directions() {
        let a = Vec2::ZERO;
        let old = [a, Vec2::new(50.0, 80.0), Vec2::new(-40.0, 70.0), a];
        let new = [a, Vec2::new(55.0, 100.0), Vec2::new(-35.0, 90.0), a];
        let mut p = Path::new();
        p.move_to(a).cubic_to(old[1], old[2], a).cubic_to(old[2], old[1], a);
        // A different loop shares the anchor, but neither handle.
        p.cubic_to(-old[1], -old[2], a);
        let other = segment_cubic(&p, 3);
        assert_eq!(follow(&mut p, &old, &new, 0.2), 2);
        assert_eq!(segment_cubic(&p, 1), Some(new));
        assert_eq!(segment_cubic(&p, 2), Some([a, new[2], new[1], a]));
        assert_eq!(segment_cubic(&p, 3), other);
    }

    #[test]
    fn split_loop_copies_follow_the_correct_side_of_the_seam() {
        let a = Vec2::ZERO;
        let old = [a, Vec2::new(100.0, 100.0), Vec2::new(-100.0, 100.0), a];
        let mut path = Path::new();
        path.move_to(a).cubic_to(old[1], old[2], a);
        let mut halves = path.clone();
        assert!(halves.split_segment(1, 0.5));
        let first = segment_cubic(&halves, 1).unwrap();
        let second = segment_cubic(&halves, 2).unwrap();
        let new = [a, Vec2::new(120.0, 100.0), Vec2::new(-120.0, 100.0), a];
        let (lo, hi) = split(&new, 0.5);
        // The second half ends at the same point where the first half starts.
        let mut one = path.clone();
        assert_eq!(follow(&mut one, &second, &hi, 0.2), 1);
        assert_eq!(segment_cubic(&one, 1), Some(first));
        assert_eq!(segment_cubic(&one, 2), Some(hi));
        for edits in [[(first, lo), (second, hi)], [(second, hi), (first, lo)]] {
            let mut whole = path.clone();
            assert_eq!(follow_all(&mut whole, &edits, 0.2), 2);
            assert_eq!(segment_cubic(&whole, 1), Some(lo));
            assert_eq!(segment_cubic(&whole, 2), Some(hi));
        }
        let reverse = |[a, h, k, b]: Cubic| [b, k, h, a];
        for (from, to) in [(old, new), (reverse(old), reverse(new))] {
            let mut copy = halves.clone();
            assert_eq!(follow(&mut copy, &from, &to, 0.2), 2);
            assert_eq!(segment_cubic(&copy, 1), Some(lo));
            assert_eq!(segment_cubic(&copy, 2), Some(hi));
        }
    }

    #[test]
    fn a_cut_near_the_end_of_a_loop_is_distinct_from_the_start() {
        let a = Vec2::new(11.0, 15.0);
        let curve = [a, Vec2::new(142.0, 151.0), Vec2::new(-77.0, 71.0), a];
        let tail = sub(&curve, 0.99, 1.0);
        let (from, to) = along(&tail, &curve, 0.2).expect("the short tail belongs to the loop");
        assert!(from < to && from > 0.98);
    }

    #[test]
    fn short_bends_survive_on_long_shared_segments() {
        let bend = |x, y, dy| {
            let old = line((x, 0.0), (y, 0.0));
            let d = Vec2::new(0.0, dy);
            (old, [old[0], old[1] + d, old[2] + d, old[3]])
        };
        for length in [100_000.0, 1_000_000.0] {
            for start in [0.0, 200.0] {
                let short = bend(start, start + 50.0, -20.0);
                let long = bend(start + 50.0, start + 300.0, 20.0);
                let mut p = Path::line(Vec2::ZERO, Vec2::new(length, 0.0));
                assert_eq!(follow_all(&mut p, &[long, short], 0.2), 2);
                for (_, expected) in [short, long] {
                    let mid = cubic_point(&expected, 0.5);
                    assert!((1..p.cmds.len()).filter_map(|k| segment_cubic(&p, k)).any(|c| cubic_point(&c, 0.5).distance(mid) < 0.2));
                }
            }
        }
    }

    #[test]
    fn shared_bend_preserves_both_ends_outside_snap_tolerance() {
        let old = line((50.0, 0.0), (250.0, 0.0));
        let new = [old[0], Vec2::new(100.0, 30.0), Vec2::new(200.0, 30.0), old[3]];
        let far = Vec2::new(1_000_000.0, 0.0);
        for mut p in [Path::line(Vec2::ZERO, far), Path::line(far, Vec2::ZERO)] {
            assert_eq!(follow(&mut p, &old, &new, 0.2), 1);
            assert!(matches!(p.cmds.as_slice(), [PathCmd::MoveTo(_), PathCmd::LineTo(_), PathCmd::CubicTo(..), PathCmd::LineTo(_)]));
            let bent = segment_cubic(&p, 2).unwrap();
            assert!(cubic_point(&bent, 0.5).distance(cubic_point(&new, 0.5)) < 0.2);
        }
    }

    #[test]
    fn shared_bend_snaps_by_distance_on_a_slow_curve_start() {
        let mut p = Path::new();
        p.move_to(Vec2::ZERO).cubic_to(Vec2::ZERO, Vec2::new(0.0, 1000.0), Vec2::new(1000.0, 1000.0));
        let curve = segment_cubic(&p, 1).unwrap();
        let old = sub(&curve, 0.004, 0.5);
        assert!(old[0].distance(curve[0]) < 0.2);
        let new = [old[0], old[1] + Vec2::new(20.0, 0.0), old[2], old[3]];
        assert_eq!(follow(&mut p, &old, &new, 0.2), 1);
        assert_eq!(p.cmds.len(), 3, "no extra anchor inside the snap tolerance");
    }

    #[test]
    fn follow_all_splits_one_longer_segment_for_both_edits() {
        let left = line((0.0, 0.0), (30.0, 0.0));
        let right = line((90.0, 0.0), (30.0, 0.0));
        let up = [left[0], Vec2::new(10.0, -20.0), Vec2::new(20.0, -20.0), left[3]];
        let down = [right[0], Vec2::new(70.0, 40.0), Vec2::new(50.0, 40.0), right[3]];
        for edits in [[(left, up), (right, down)], [(right, down), (left, up)]] {
            let mut p = Path::line(Vec2::new(-30.0, 0.0), Vec2::new(120.0, 0.0));
            assert_eq!(follow_all(&mut p, &edits, 0.2), 2);
            for (k, expected) in [(2, up), (3, down)] {
                let c = segment_cubic(&p, k).unwrap();
                assert!(cubic_point(&c, 0.5).distance(cubic_point(&expected, 0.5)) < 0.01);
            }
            assert!(matches!(p.cmds.as_slice(), [PathCmd::MoveTo(_), PathCmd::LineTo(_), _, _, PathCmd::LineTo(_)]));
        }
    }

    #[test]
    fn follow_finds_repeated_edges_after_splits_and_close() {
        let old = line((0.0, 0.0), (90.0, 0.0));
        let new = [old[0], Vec2::new(30.0, 40.0), Vec2::new(60.0, 40.0), old[3]];
        let mut p = Path::line(Vec2::new(-30.0, 0.0), Vec2::new(120.0, 0.0));
        p.line_to(old[0]).move_to(old[3]).line_to(Vec2::new(90.0, 60.0)).close().line_to(old[0]);
        assert_eq!(follow(&mut p, &old, &new, 0.2), 3);
        for k in [2, 5, 9] {
            let c = segment_cubic(&p, k).expect("copy of the edge");
            assert!(cubic_point(&c, 0.5).distance(cubic_point(&new, 0.5)) < 0.01);
        }
    }

    #[test]
    fn every_copy_of_an_edge_follows_a_bend() {
        // A fill's outline (a rectangle) shares its top edge with a stroke drawn the other way.
        let mut fill = Path::rect(0.0, 0.0, 90.0, 60.0);
        fill.close_explicitly();
        let old = line((90.0, 0.0), (0.0, 0.0));
        let mut stroke = Path::line(old[0], old[3]);
        assert!(stroke.bend_selection(1, 0.5, Vec2::new(0.0, -20.0)));
        let new = segment_cubic(&stroke, 1).unwrap();
        assert_eq!(follow(&mut fill, &old, &new, 0.2), 1);
        // The top now bulges up through (45, −20); the other sides are untouched.
        let top = fill.cmds.iter().position(|c| matches!(c, PathCmd::CubicTo(..))).and_then(|k| segment_cubic(&fill, k));
        let Some(top) = top else { panic!("no curve: {:?}", fill.cmds) };
        assert!(cubic_point(&top, 0.5).distance(Vec2::new(45.0, -20.0)) < 1e-3);
        assert_eq!(fill.cmds.iter().filter(|c| matches!(c, PathCmd::LineTo(_))).count(), 3);
        // A longer segment that the edge is part of is cut at the edge's ends.
        let mut long = Path::line(Vec2::new(-30.0, 0.0), Vec2::new(120.0, 0.0));
        assert_eq!(follow(&mut long, &old, &new, 0.2), 1);
        assert_eq!(long.cmds.len(), 4, "{:?}", long.cmds);
        let a = long.anchors().into_iter().map(|(_, p)| p).collect::<Vec<_>>();
        assert!(a.iter().any(|p| p.distance(Vec2::ZERO) < 1e-3) && a.iter().any(|p| p.distance(Vec2::new(90.0, 0.0)) < 1e-3), "{a:?}");
        let Some(mid) = segment_cubic(&long, 2) else { panic!() };
        assert!(cubic_point(&mid, 0.5).distance(Vec2::new(45.0, -20.0)) < 1e-2, "{:?}", cubic_point(&mid, 0.5));
        // Something merely nearby is left alone.
        let mut other = Path::line(Vec2::new(0.0, 5.0), Vec2::new(90.0, 5.0));
        assert_eq!(follow(&mut other, &old, &new, 0.2), 0);
    }

    #[test]
    fn a_shape_gets_an_anchor_where_another_ends_on_it() {
        let mut p = Path::line(Vec2::new(0.0, 0.0), Vec2::new(100.0, 0.0));
        assert_eq!(anchors_at(&mut p, Vec2::new(100.05, 0.0), 0.2), vec![1], "an end that is there");
        assert_eq!(anchors_at(&mut p, Vec2::new(40.0, 0.1), 0.2), vec![1], "split there");
        assert_eq!(p.cmds.len(), 3);
        assert!(anchors_at(&mut p, Vec2::new(40.0, 5.0), 0.2).is_empty());
    }

    fn v(x: f32, y: f32) -> Vec2 {
        Vec2::new(x, y)
    }

    #[test]
    fn subpaths_round_trip() {
        let mut p = Path::rect(0.0, 0.0, 10.0, 10.0);
        p.move_to(v(20.0, 0.0)).cubic_to(v(20.0, 5.0), v(25.0, 10.0), v(30.0, 10.0));
        let subs = subpaths(&p);
        assert_eq!(subs.len(), 2);
        assert!(subs[0].closed && subs[0].segs.len() == 4 && subs[0].segs.iter().all(|g| g.line), "the closing edge is written out: {:?}", subs[0]);
        assert!(!subs[1].closed && !subs[1].segs[0].line);
        let back = subpaths(&from_subpaths(&subs));
        assert_eq!(back, subs);
    }

    #[test]
    fn subpaths_start_each_segment_where_the_path_has_it() {
        // A line before any move, a close followed by more segments, and a second subpath: the
        // start of each segment must be where the path itself puts it.
        let mut p = Path::new();
        p.line_to(v(5.0, 5.0));
        p.move_to(v(1.0, 1.0)).quad_to(v(4.0, 0.0), v(6.0, 2.0)).line_to(v(0.0, 9.0)).close();
        p.line_to(v(3.0, 3.0)).cubic_to(v(3.0, 4.0), v(5.0, 6.0), v(7.0, 7.0));
        p.move_to(v(20.0, 20.0)).line_to(v(30.0, 20.0));
        let mut explicit = p.clone();
        explicit.close_explicitly();
        let expected: Vec<Cubic> = (0..explicit.cmds.len()).filter_map(|k| segment_cubic(&explicit, k)).collect();
        let got: Vec<Cubic> = subpaths(&p).into_iter().flat_map(|s| s.segs).map(|g| g.c).collect();
        assert_eq!(got, expected);
    }

    /// A raw rectangle as merge drawing stores it: the fill and four sides, each its own path.
    fn outlined_rect() -> Vec<Vec<Sub>> {
        let (a, b, c, d) = (v(0.0, 0.0), v(100.0, 0.0), v(100.0, 80.0), v(0.0, 80.0));
        // The fill starts at the corner deleted below, to cover the seam.
        let fill = vec![Sub { segs: vec![Seg::line(a, b), Seg::line(b, c), Seg::line(c, d), Seg::line(d, a)], closed: true }];
        let side = |p, q| vec![Sub { segs: vec![Seg::line(p, q)], closed: false }];
        vec![fill, side(a, b), side(b, c), side(c, d), side(d, a)]
    }

    fn delete(shapes: &mut [Vec<Sub>], at: Vec2) -> usize {
        let edges = distinct_edges(shapes.iter().flat_map(|s| edges_at(s, at, 0.2)), 0.2);
        let joined = if edges.len() == 2 { join(&edges[0], &edges[1]) } else { None };
        shapes.iter_mut().map(|s| delete_anchor(s, at, &edges, joined.as_ref(), 0.2)).filter(|c| *c).count()
    }

    #[test]
    fn deleting_a_corner_keeps_the_drawing_connected() {
        let mut shapes = outlined_rect();
        let edges = distinct_edges(shapes.iter().flat_map(|s| edges_at(s, v(0.0, 0.0), 0.2)), 0.2);
        assert_eq!(edges.len(), 2, "two edges meet at a corner, each in the fill and a side");
        assert_eq!(delete(&mut shapes, v(0.0, 0.0)), 3, "the fill and both sides there");
        // The fill is a triangle now, cut along the diagonal from (0, 80) to (100, 0).
        let fill = &shapes[0][0];
        assert!(fill.closed && fill.segs.len() == 3 && fill.segs.iter().all(|g| g.line), "{fill:?}");
        assert!(fill.segs.iter().all(|g| g.c[0].distance(v(0.0, 0.0)) > 1.0));
        // Both sides that ended there now run along the diagonal: every anchor is shared.
        let diag = Seg::line(v(0.0, 80.0), v(100.0, 0.0));
        for s in [&shapes[1], &shapes[4]] {
            let g = s[0].segs[0];
            assert!(same_edge(&g, &diag, 0.01) || same_edge(&g.reversed(), &diag, 0.01), "{g:?}");
        }
        let anchors: Vec<Vec2> = shapes.iter().flatten().flat_map(|s| s.segs.iter().flat_map(|g| [g.c[0], g.c[3]])).collect();
        for p in &anchors {
            assert!(anchors.iter().filter(|q| q.distance(*p) < 1e-3).count() >= 2, "{p:?} is on one shape only");
        }
    }

    #[test]
    fn deleting_a_point_that_splitting_added_gives_the_curve_back() {
        let arc = Seg { c: [v(0.0, 0.0), v(0.0, -60.0), v(100.0, -60.0), v(100.0, 0.0)], line: false };
        let (a, b) = (sub(&arc.c, 0.0, 0.35), sub(&arc.c, 0.35, 1.0));
        let at = a[3];
        // A fill under the arc and the arc's own stroke, both with the point.
        let fill = vec![Sub { segs: vec![Seg { c: a, line: false }, Seg { c: b, line: false }, Seg::line(v(100.0, 0.0), v(0.0, 0.0))], closed: true }];
        let stroke = vec![Sub { segs: vec![Seg { c: b, line: false }.reversed(), Seg { c: a, line: false }.reversed()], closed: false }];
        let mut shapes = vec![fill, stroke];
        assert_eq!(delete(&mut shapes, at), 2);
        let (f, s) = (shapes[0][0].segs[0], shapes[1][0].segs[0]);
        assert_eq!((shapes[0][0].segs.len(), shapes[1][0].segs.len()), (2, 1));
        for t in [0.1f32, 0.3, 0.5, 0.7, 0.9] {
            assert!(nearest(&f.c, cubic_point(&arc.c, t)).1 < 0.05, "fill off the old curve at {t}");
        }
        assert!(same_edge(&f, &s.reversed(), 1e-3), "the fill and the stroke keep one edge");
    }

    #[test]
    fn deleting_a_free_end_shortens_the_line_and_its_last_point_removes_it() {
        let mut shapes = vec![vec![Sub { segs: vec![Seg::line(v(0.0, 0.0), v(50.0, 0.0)), Seg::line(v(50.0, 0.0), v(50.0, 50.0))], closed: false }]];
        assert_eq!(delete(&mut shapes, v(50.0, 50.0)), 1);
        assert_eq!(shapes[0][0].segs.len(), 1);
        assert_eq!(delete(&mut shapes, v(50.0, 0.0)), 1);
        tidy(&mut shapes[0], false);
        assert!(shapes[0].is_empty());
        // A triangle's fill losing a corner has no area left.
        let tri = |a, b, c| vec![Sub { segs: vec![Seg::line(a, b), Seg::line(b, c), Seg::line(c, a)], closed: true }];
        let mut t = vec![tri(v(0.0, 0.0), v(10.0, 0.0), v(5.0, 9.0))];
        assert_eq!(delete(&mut t, v(5.0, 9.0)), 1);
        tidy(&mut t[0], true);
        assert!(t[0].is_empty(), "{:?}", t[0]);
    }

    #[test]
    fn smooth_and_corner_handles() {
        let (a, b) = (Seg::line(v(0.0, 0.0), v(-30.0, 10.0)), Seg::line(v(0.0, 0.0), v(40.0, 10.0)));
        let Some((sa, sb)) = smooth_pair(&a, &b) else { panic!("no pair") };
        assert!(smooth_at(v(0.0, 0.0), sa.c[1], sb.c[1]), "{sa:?} {sb:?}");
        assert!((sa.c[1].distance(v(0.0, 0.0)) - a.c[3].length() / 3.0).abs() < 1e-3);
        assert_eq!((sa.c[3], sb.c[3]), (a.c[3], b.c[3]), "far ends stay");
        let Some(c) = corner(&sa) else { panic!("a curve has a handle") };
        assert_eq!(c.c[1], c.c[0]);
        assert!(corner(&a).is_none() && corner(&c).is_none(), "nothing to draw in");
        // Dragging one handle of a smooth anchor turns the other with it, keeping its length.
        let k = turned_opposite(v(0.0, 0.0), v(0.0, 10.0), v(20.0, 0.0));
        assert!(k.distance(v(0.0, -20.0)) < 1e-4, "{k:?}");
        assert!(!smooth_at(v(0.0, 0.0), v(10.0, 0.0), v(0.0, 10.0)), "a corner");
        assert!(!smooth_at(v(0.0, 0.0), v(10.0, 0.0), v(20.0, 0.1)), "same side");
    }

    #[test]
    fn nearest_finds_the_closest_point_on_a_curve() {
        let c = [Vec2::new(0.0, 0.0), Vec2::new(0.0, 50.0), Vec2::new(100.0, 50.0), Vec2::new(100.0, 0.0)];
        let (t, d) = nearest(&c, Vec2::new(50.0, 60.0));
        assert!((t - 0.5).abs() < 1e-3 && (d - 22.5).abs() < 1e-2, "{t} {d}");
    }
}
