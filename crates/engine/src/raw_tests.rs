//! The Selection tool on raw shapes (ADR 0041) through the commands: bending, shared points,
//! snapping and the marquee.

use crate::Session;
use anicraft_doc::{Element, ElementKind};
use anicraft_geom::{Affine, Vec2};
use serde_json::{Value, json};
use std::sync::Arc;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// A blank document drawing raw shapes, with a 100 × 80 rectangle (fill and outline) at the origin.
fn rect_session() -> Session {
    let mut s = Session::new(anicraft_doc::Document::default());
    run(&mut s, "draw.object_drawing", json!({"on": false}));
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 100, "h": 80, "fill": "#ff0000", "stroke": "#000000"}));
    run(&mut s, "edit.deselect", json!({}));
    s
}

fn raw(s: &Session) -> Vec<Arc<Element>> {
    s.visible_elements().into_iter().filter(|e| matches!(&e.kind, ElementKind::Shape(sh) if sh.merge)).collect()
}

fn is_fill(e: &Element) -> bool {
    matches!(&e.kind, ElementKind::Shape(sh) if sh.fill.is_some())
}

fn count(s: &Session) -> (usize, usize) {
    let r = raw(s);
    (r.iter().filter(|e| is_fill(e)).count(), r.iter().filter(|e| !is_fill(e)).count())
}

fn polylines(e: &Element) -> Vec<anicraft_geom::Polyline> {
    match &e.kind {
        ElementKind::Shape(sh) => sh.path.flatten(&e.transform, 0.01),
        _ => Vec::new(),
    }
}

fn area(e: &Element) -> f32 {
    polylines(e)
        .iter()
        .map(|pl| {
            let n = pl.points.len();
            (0..n).map(|i| pl.points[i].cross(pl.points[(i + 1) % n])).sum::<f32>() * 0.5
        })
        .sum::<f32>()
        .abs()
}

fn length(e: &Element) -> f32 {
    polylines(e).iter().map(|pl| pl.points.windows(2).map(|w| w[0].distance(w[1])).sum::<f32>()).sum()
}

fn fill_area(s: &Session) -> f32 {
    raw(s).iter().filter(|e| is_fill(e)).map(|e| area(e)).sum()
}

/// Stage-space anchors of a raw shape.
fn anchors(e: &Element) -> Vec<Vec2> {
    match &e.kind {
        ElementKind::Shape(sh) => sh.path.anchors().into_iter().map(|(_, p)| e.transform.apply(p)).collect(),
        _ => Vec::new(),
    }
}

/// Every stroke end lies on a fill corner or another stroke's end: the drawing is still joined
/// (for drawings without loose ends).
fn joined(s: &Session) -> bool {
    let r = raw(s);
    let corners: Vec<Vec2> = r.iter().flat_map(|e| anchors(e)).collect();
    r.iter().filter(|e| !is_fill(e)).all(|e| {
        let a = anchors(e);
        [a.first(), a.last()].into_iter().flatten().all(|p| corners.iter().filter(|q| q.distance(*p) < 1e-3).count() >= 2)
    })
}

fn has_anchor(s: &Session, p: Vec2) -> usize {
    raw(s).iter().filter(|e| anchors(e).iter().any(|q| q.distance(p) < 1e-3)).count()
}

// ----- bending -----------------------------------------------------------------------------------

#[test]
fn dragging_a_segment_bends_it_through_the_dragged_point_and_the_fill_follows() {
    let mut s = rect_session();
    let history = s.history_len();
    // Drag the top edge's middle up 30: the edge becomes a curve through (50, −30).
    let r = run(&mut s, "path.bend_segment", json!({"x": 50, "y": 0, "dx": 0, "dy": -30}));
    assert_eq!(r["merged"], true);
    assert!((r["x"].as_f64().unwrap_or(0.0) - 50.0).abs() < 1e-3 && (r["y"].as_f64().unwrap_or(0.0) + 30.0).abs() < 1e-3, "{r}");
    assert_eq!(count(&s), (1, 4), "still a fill and four sides");
    // The top is a curve through the dragged point.
    let top = raw(&s).into_iter().find(|e| !is_fill(e) && polylines(e).iter().any(|pl| pl.points.iter().any(|p| p.y < -29.0)));
    let Some(top) = top else { panic!("no bent stroke") };
    // (A symmetric pull: the dragged point is the curve's peak.)
    let peak = polylines(&top).iter().flat_map(|pl| pl.points.clone()).min_by(|a, b| a.y.total_cmp(&b.y)).unwrap_or(Vec2::ZERO);
    assert!((peak.y + 30.0).abs() < 0.02 && (peak.x - 50.0).abs() < 2.0, "the curve peaks at the dragged point: {peak:?}");
    // The fill bulges with it, by exactly the area under the cubic: L·(h₁ + h₂)/4 with both
    // handles raised 40 (a pull of 30 at the middle needs 30 / 0.75).
    assert!((fill_area(&s) - (8000.0 + 100.0 * 80.0 / 4.0)).abs() < 2.0, "{}", fill_area(&s));
    assert!(joined(&s));
    // One undo step takes it back.
    assert_eq!(s.history_len(), history + 1);
    run(&mut s, "edit.undo", json!({}));
    assert!((fill_area(&s) - 8000.0).abs() < 0.5);
}

#[test]
fn a_straight_segment_stays_straight_until_it_is_dragged() {
    let mut s = rect_session();
    run(&mut s, "path.bend_segment", json!({"x": 50, "y": 0, "dx": 0, "dy": -30}));
    // The other three sides are still lines.
    let lines = raw(&s).iter().filter(|e| !is_fill(e)).filter(|e| matches!(&e.kind, ElementKind::Shape(sh) if sh.path.cmds.iter().all(|c| !matches!(c, anicraft_geom::PathCmd::CubicTo(..))))).count();
    assert_eq!(lines, 3);
}

#[test]
fn a_drag_in_steps_bends_like_one_move_and_merges_at_the_end() {
    let mut s = rect_session();
    s.begin_gesture("Bend");
    let first = run(&mut s, "path.bend_segment", json!({"x": 100, "y": 40, "dx": 10, "dy": 0, "merge": false}));
    let (id, cmd, t) = (first["id"].clone(), first["cmd"].clone(), first["t"].clone());
    // Later steps name the segment and pass the point where it now is.
    run(&mut s, "path.bend_segment", json!({"x": 110, "y": 40, "dx": 10, "dy": 0, "id": id, "cmd": cmd, "t": t, "merge": false}));
    let ids: Vec<u64> = raw(&s).iter().map(|e| e.id.0).collect();
    run(&mut s, "raw.merge", json!({"ids": ids}));
    s.end_gesture();
    let far = raw(&s).iter().flat_map(|e| polylines(e)).flat_map(|pl| pl.points).fold(0.0f32, |m, p| m.max(p.x));
    assert!((far - 120.0).abs() < 0.1, "the side's middle went to x = 120: {far}");
    assert!(joined(&s));
    assert!((fill_area(&s) - (8000.0 + 80.0 * (2.0 * 20.0 / 0.75) / 4.0)).abs() < 2.0, "{}", fill_area(&s));
}

#[test]
fn bending_an_object_bends_only_it() {
    let mut s = Session::new(anicraft_doc::Document::default());
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 100, "h": 80, "fill": "#ff0000", "stroke": null}));
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 100, "h": 80, "fill": "#00ff00", "stroke": null}));
    let r = run(&mut s, "path.bend_segment", json!({"x": 0, "y": 40, "dx": -20, "dy": 0}));
    assert_eq!(r["merged"], false);
    assert_eq!(r["changed"].as_array().map(Vec::len), Some(1), "objects don't share edges");
    // The closing edge of an object's outline can be bent too.
    let areas: Vec<f32> = s.visible_elements().iter().map(|e| area(e)).collect();
    assert!(areas.iter().any(|a| (a - 8000.0).abs() < 0.5) && areas.iter().any(|a| (a - (8000.0 + 80.0 * (40.0 / 0.75) / 4.0)).abs() < 2.0), "{areas:?}");
}

/// Whether every anchor inside the subpaths of `e` (stage space) is smooth; the first that is
/// not, else.
fn smooth_everywhere(e: &Element) -> Result<(), Vec2> {
    let ElementKind::Shape(sh) = &e.kind else { return Ok(()) };
    for sub in anicraft_geom::raw::subpaths(&sh.path.transformed(&e.transform)) {
        let n = sub.segs.len();
        for i in 0..n {
            if !sub.closed && i + 1 == n {
                break;
            }
            let (a, b) = (sub.segs[i], sub.segs[(i + 1) % n]);
            if !anicraft_geom::raw::smooth_at(a.c[3], a.c[2], b.c[1]) {
                return Err(a.c[3]);
            }
        }
    }
    Ok(())
}

#[test]
fn bending_an_oval_edge_keeps_its_smooth_ends_smooth() {
    let mut s = Session::new(anicraft_doc::Document::default());
    run(&mut s, "draw.object_drawing", json!({"on": false}));
    run(&mut s, "draw.ellipse", json!({"x": 0, "y": 0, "w": 200, "h": 100, "fill": "#ff0000", "stroke": "#000000"}));
    run(&mut s, "edit.deselect", json!({}));
    for e in raw(&s) {
        assert_eq!(smooth_everywhere(&e), Ok(()), "smooth before the drag");
    }
    // Drag the middle of an arc on the south-east side inward (#460). An oval has a node every
    // 45 degrees (#459), so the middle of its first arc is at 22.5.
    let (sin, cos) = std::f32::consts::FRAC_PI_8.sin_cos();
    let at = Vec2::new(100.0 + 100.0 * cos, 50.0 + 50.0 * sin);
    let r = run(&mut s, "path.bend_segment", json!({"x": at.x, "y": at.y, "dx": -25, "dy": -15}));
    let got = Vec2::new(r["x"].as_f64().unwrap_or(0.0) as f32, r["y"].as_f64().unwrap_or(0.0) as f32);
    assert!(got.distance(at + Vec2::new(-25.0, -15.0)) < 1e-2, "the grabbed point follows: {r}");
    for e in raw(&s) {
        assert_eq!(smooth_everywhere(&e), Ok(()), "the ends of the bent arc stay smooth");
    }
}

#[test]
fn bending_a_rectangle_side_keeps_its_corners() {
    let mut s = rect_session();
    run(&mut s, "path.bend_segment", json!({"x": 50, "y": 0, "dx": 0, "dy": -30}));
    // Only the bent side is a curve: no handle beside it was turned.
    let curves = |e: &Arc<Element>| match &e.kind {
        ElementKind::Shape(sh) => sh.path.cmds.iter().filter(|c| matches!(c, anicraft_geom::PathCmd::CubicTo(..))).count(),
        _ => 0,
    };
    assert!(raw(&s).iter().all(|e| curves(e) <= 1));
}

#[test]
fn bending_a_curve_beside_a_crossing_line_leaves_the_other_side_unchanged() {
    let mut s = Session::new(anicraft_doc::Document::default());
    run(&mut s, "draw.object_drawing", json!({"on": false}));
    let arch = [Vec2::new(0.0, 100.0), Vec2::new(0.0, 0.0), Vec2::new(200.0, 0.0), Vec2::new(200.0, 100.0)];
    run(&mut s, "draw.path", json!({"d": "M0 100 C0 0 200 0 200 100", "stroke": "#000000", "fill": null}));
    run(&mut s, "draw.line", json!({"x0": 100, "y0": -20, "x1": 100, "y1": 120, "stroke": "#000000"}));
    run(&mut s, "edit.deselect", json!({}));
    let right_cubic = |s: &Session| {
        raw(s)
            .into_iter()
            .filter_map(|e| match &e.kind {
                ElementKind::Shape(sh) => (0..sh.path.cmds.len())
                    .filter_map(|i| anicraft_geom::raw::segment_cubic(&sh.path, i).map(|c| anicraft_geom::raw::transform(&c, &e.transform)))
                    .find(|c| c[0].x.max(c[3].x) > 150.0),
                _ => None,
            })
            .next()
    };
    let right_before = right_cubic(&s).expect("right half of the crossed curve");
    let left_mid = anicraft_geom::walk::cubic_point(&arch, 0.25);
    let r = run(&mut s, "path.bend_segment", json!({"x": left_mid.x, "y": left_mid.y, "dx": 0, "dy": -25}));
    let got = Vec2::new(r["x"].as_f64().unwrap_or(0.0) as f32, r["y"].as_f64().unwrap_or(0.0) as f32);
    assert!(got.distance(left_mid + Vec2::new(0.0, -25.0)) < 0.2, "left side bent: {r}");
    let right_after = right_cubic(&s).expect("right half still present");
    let same = (0..4).all(|i| right_before[i].distance(right_after[i]) < 1e-3)
        || (0..4).all(|i| right_before[i].distance(right_after[3 - i]) < 1e-3);
    assert!(same, "right half stayed unchanged: {right_before:?} vs {right_after:?}");
}

// ----- shared points ------------------------------------------------------------------------------

#[test]
fn moving_a_corner_moves_every_shape_that_shares_it() {
    let mut s = rect_session();
    let history = s.history_len();
    let r = run(&mut s, "raw.move_point", json!({"x": 100, "y": 0, "to_x": 130, "to_y": -20}));
    assert_eq!(r["moved"], 3, "the fill and the two sides that meet there: {r}");
    let to = Vec2::new(130.0, -20.0);
    assert_eq!(has_anchor(&s, Vec2::new(100.0, 0.0)), 0, "nothing stays behind");
    assert_eq!(has_anchor(&s, to), 3);
    assert!(joined(&s));
    // The fill is the quadrilateral through the new corner (shoelace).
    let quad = [Vec2::new(0.0, 0.0), to, Vec2::new(100.0, 80.0), Vec2::new(0.0, 80.0)];
    let want = (0..4).map(|i| quad[i].cross(quad[(i + 1) % 4])).sum::<f32>().abs() * 0.5;
    assert!((fill_area(&s) - want).abs() < 0.5, "{} vs {want}", fill_area(&s));
    assert_eq!(s.history_len(), history + 1, "one undo step");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(has_anchor(&s, Vec2::new(100.0, 0.0)), 3);
}

#[test]
fn a_line_ending_on_an_edge_drags_the_edge_with_it() {
    let mut s = rect_session();
    // A line from inside the rectangle up to its top edge: they meet at (50, 0).
    run(&mut s, "draw.line", json!({"x0": 50, "y0": -40, "x1": 50, "y1": 0, "stroke": "#000000"}));
    run(&mut s, "edit.deselect", json!({}));
    let r = run(&mut s, "raw.move_point", json!({"x": 50, "y": -40, "to_x": 50, "to_y": -60}));
    assert_eq!(r["moved"], 1, "a free end moves alone");
    // The point where it meets the edge: the fill and both halves of the top move with it.
    let r = run(&mut s, "raw.move_point", json!({"x": 50, "y": 0, "to_x": 50, "to_y": 10}));
    assert!(r["moved"].as_u64().unwrap_or(0) >= 3, "{r}");
    assert!(has_anchor(&s, Vec2::new(50.0, 10.0)) >= 3);
    assert_eq!(has_anchor(&s, Vec2::new(50.0, 0.0)), 0, "nothing stays behind");
    // The fill lost the triangle the dent took: 100 wide, 10 deep.
    assert!((fill_area(&s) - (8000.0 - 0.5 * 100.0 * 10.0)).abs() < 0.5, "{}", fill_area(&s));
}

#[test]
fn a_point_drag_passes_its_points_on_and_merges_at_the_end() {
    let mut s = rect_session();
    s.begin_gesture("Move Point");
    let r = run(&mut s, "raw.move_point", json!({"x": 0, "y": 80, "to_x": -5, "to_y": 85, "merge": false}));
    let points = r["points"].clone();
    assert_eq!(points.as_array().map(Vec::len), Some(3));
    run(&mut s, "raw.move_point", json!({"x": -5, "y": 85, "to_x": -10, "to_y": 90, "points": points, "merge": false}));
    let ids: Vec<u64> = raw(&s).iter().map(|e| e.id.0).collect();
    run(&mut s, "raw.merge", json!({"ids": ids}));
    s.end_gesture();
    assert_eq!(has_anchor(&s, Vec2::new(-10.0, 90.0)), 3);
    assert!(joined(&s));
}

// ----- snapping -------------------------------------------------------------------------------------

/// A raw rectangle and a separate raw line whose free end is dragged.
fn snap_session() -> Session {
    let mut s = rect_session();
    run(&mut s, "draw.line", json!({"x0": 200, "y0": 0, "x1": 300, "y1": 0, "stroke": "#0000ff"}));
    run(&mut s, "edit.deselect", json!({}));
    s
}

#[test]
fn a_dragged_point_snaps_within_ten_screen_pixels_at_any_zoom() {
    // The drop point is 8 document units from the rectangle's corner (100, 0).
    let drop = json!({"x": 200, "y": 0, "to_x": 108, "to_y": 0});
    for (zoom, snaps) in [(1.0, true), (2.0, false), (0.5, true), (4.0, false), (0.8, true)] {
        let mut s = snap_session();
        let mut p = drop.clone();
        p["snap"] = json!(10.0 / zoom);
        let r = run(&mut s, "raw.move_point", p);
        assert_eq!(r["snapped"].is_object(), snaps, "zoom {zoom}: {r}");
        if snaps {
            assert_eq!(r["snapped"]["to"], "point");
            assert_eq!(has_anchor(&s, Vec2::new(100.0, 0.0)), 4, "zoom {zoom}: the line's end joined the corner");
        } else {
            assert_eq!(has_anchor(&s, Vec2::new(108.0, 0.0)), 1, "zoom {zoom}: where it was let go");
        }
    }
}

#[test]
fn a_dragged_point_snaps_onto_a_line_without_changing_the_line() {
    let mut s = snap_session();
    // 6 units below the rectangle's bottom edge, away from its corners.
    let r = run(&mut s, "raw.move_point", json!({"x": 200, "y": 0, "to_x": 40, "to_y": 86, "snap": 10}));
    assert_eq!(r["snapped"]["to"], "line", "{r}");
    assert!((r["y"].as_f64().unwrap_or(0.0) - 80.0).abs() < 1e-3);
    // The bottom is still straight along y = 80 and the fill the same.
    assert!((fill_area(&s) - 8000.0).abs() < 0.5, "{}", fill_area(&s));
    let bottom: Vec<Vec2> = raw(&s).iter().flat_map(|e| anchors(e)).filter(|p| (p.y - 80.0).abs() < 1.0).collect();
    assert!(bottom.iter().all(|p| (p.y - 80.0).abs() < 1e-3), "{bottom:?}");
    assert!(has_anchor(&s, Vec2::new(40.0, 80.0)) >= 2, "the edge gained a point where the line meets it");
}

#[test]
fn a_dragged_selection_snaps_its_nearest_corner() {
    let mut s = snap_session();
    // Select the loose line and drag it by its left end towards the rectangle's corner.
    run(&mut s, "element.pick", json!({"x": 250, "y": 0}));
    let r = run(&mut s, "element.translate", json!({"dx": -93, "dy": 4, "snap": 10, "from": [107, 4]}));
    assert_eq!(r["snapped"]["to"], "point", "{r}");
    assert!((r["dx"].as_f64().unwrap_or(0.0) + 100.0).abs() < 1e-3 && r["dy"].as_f64().unwrap_or(1.0).abs() < 1e-3, "{r}");
    // Out of reach, nothing snaps.
    let r = run(&mut s, "element.translate", json!({"dx": 0, "dy": -40, "snap": 10, "from": [100, -40]}));
    assert!(r["snapped"].is_null(), "{r}");
}

#[test]
fn arrow_key_nudges_join_ends_within_point_two_at_their_midpoint() {
    let mut s = snap_session();
    // Nudge the loose line left until its end is 0.15 from the corner (100, 0) and drop it, as
    // the arrow keys do at 1000 % (0.1 per press).
    run(&mut s, "element.pick", json!({"x": 250, "y": 0}));
    run(&mut s, "element.translate", json!({"dx": -99.85, "dy": 0}));
    run(&mut s, "draw.drop", json!({}));
    let mid = Vec2::new(100.075, 0.0);
    assert_eq!(has_anchor(&s, mid), 4, "the corner and the end meet halfway");
    assert_eq!(has_anchor(&s, Vec2::new(100.0, 0.0)), 0);
}

#[test]
fn arrow_key_nudges_put_an_end_onto_a_line_that_stays_straight() {
    let mut s = rect_session();
    run(&mut s, "draw.line", json!({"x0": 40, "y0": -60, "x1": 40, "y1": -10, "stroke": "#0000ff"}));
    // Down until the end is 0.12 above the top edge, then let go.
    run(&mut s, "element.translate", json!({"dx": 0, "dy": 9.88}));
    run(&mut s, "draw.drop", json!({}));
    let top: Vec<Vec2> = raw(&s).iter().flat_map(|e| anchors(e)).filter(|p| p.y.abs() < 1.0).collect();
    assert!(top.iter().all(|p| p.y.abs() < 1e-4), "the top stays on y = 0: {top:?}");
    assert!(has_anchor(&s, Vec2::new(40.0, 0.0)) >= 2, "the end is on the edge");
    assert!((fill_area(&s) - 8000.0).abs() < 0.5);
}

// ----- the marquee ----------------------------------------------------------------------------------

#[test]
fn a_marquee_selects_the_parts_under_it_and_the_parts_add_up() {
    let mut s = rect_session();
    run(&mut s, "draw.rect", json!({"x": 300, "y": 0, "w": 20, "h": 20, "object": true}));
    run(&mut s, "draw.rect", json!({"x": 150, "y": 50, "w": 200, "h": 10, "object": true}));
    let history = s.history_len();
    let dirty = s.is_dirty();
    // The right half of the rectangle, the small object wholly, the long one not.
    let r = run(&mut s, "raw.select_rect", json!({"x0": 50, "y0": -20, "x1": 330, "y1": 45}));
    assert_eq!(r["cut"], 3, "part of the fill, of the top and of the right side: {r}");
    let sel = s.selection.clone();
    let els = s.visible_elements();
    let chosen: Vec<&Arc<Element>> = els.iter().filter(|e| sel.has_id(e.id)).collect();
    assert!(chosen.iter().any(|e| matches!(&e.kind, ElementKind::Shape(sh) if !sh.merge && (area(e) - 400.0).abs() < 0.5)), "the object inside");
    assert!(!chosen.iter().any(|e| (area(e) - 2000.0).abs() < 0.5), "not the one across the edge");
    // Inside: 50 × 45 of the fill (y from 0 to 45), the right side's upper 45 and the top's
    // right 50.
    let inside: f32 = chosen.iter().filter(|e| is_fill(e) && matches!(&e.kind, ElementKind::Shape(sh) if sh.merge)).map(|e| area(e)).sum();
    assert!((inside - 50.0 * 45.0).abs() < 0.5, "{inside}");
    let lines: f32 = chosen.iter().filter(|e| matches!(&e.kind, ElementKind::Shape(sh) if sh.merge && sh.fill.is_none())).map(|e| length(e)).sum();
    assert!((lines - 95.0).abs() < 0.05, "{lines}");
    // Inside and outside add up to the whole.
    assert!((fill_area(&s) - 8000.0).abs() < 0.5, "{}", fill_area(&s));
    let total: f32 = raw(&s).iter().filter(|e| !is_fill(e)).map(|e| length(e)).sum();
    assert!((total - 360.0).abs() < 0.05, "{total}");
    // Selecting is not an edit: no undo step, and a saved document stays saved.
    assert_eq!(s.history_len(), history);
    assert_eq!(s.is_dirty(), dirty);
}

#[test]
fn letting_go_of_a_marquee_puts_the_drawing_back_whole() {
    let mut s = rect_session();
    s.mark_saved();
    let history = s.history_len();
    run(&mut s, "raw.select_rect", json!({"x0": 50, "y0": -20, "x1": 200, "y1": 200}));
    assert_eq!(count(&s), (2, 6));
    assert!(!s.is_dirty());
    // Clicking empty space: the cut goes, the drawing is as it was.
    run(&mut s, "element.pick", json!({"x": 500, "y": 500}));
    assert_eq!(count(&s), (1, 4));
    assert!(!s.is_dirty());
    assert_eq!(s.history_len(), history, "a marquee is not an edit");
    // Clicking the part outside selects the whole shape it came from.
    run(&mut s, "raw.select_rect", json!({"x0": 50, "y0": -20, "x1": 200, "y1": 200}));
    run(&mut s, "element.pick", json!({"x": 20, "y": 40}));
    assert_eq!(count(&s), (1, 4));
    assert_eq!(s.selection.len(), 1);
    assert!(raw(&s).iter().any(|e| s.selection.has_id(e.id) && is_fill(e) && (area(e) - 8000.0).abs() < 0.5));
    // A new marquee replaces the old one.
    run(&mut s, "raw.select_rect", json!({"x0": 50, "y0": -20, "x1": 200, "y1": 200}));
    run(&mut s, "raw.select_rect", json!({"x0": -20, "y0": -20, "x1": 50, "y1": 40}));
    assert_eq!(count(&s), (2, 6), "cut once, at the new marquee (the corner: a fill and two sides)");
}

#[test]
fn moving_marquee_parts_is_one_undo_step_from_the_whole_drawing() {
    let mut s = rect_session();
    let history = s.history_len();
    run(&mut s, "raw.select_rect", json!({"x0": 50, "y0": -20, "x1": 200, "y1": 200}));
    s.begin_gesture("Move");
    run(&mut s, "element.translate", json!({"dx": 40, "dy": 0}));
    run(&mut s, "draw.drop", json!({}));
    s.end_gesture();
    assert_eq!(s.history_len(), history + 1);
    // The right half moved away; the left half stayed.
    assert!((fill_area(&s) - 8000.0).abs() < 0.5);
    let far = raw(&s).iter().flat_map(|e| anchors(e)).fold(0.0f32, |m, p| m.max(p.x));
    assert!((far - 140.0).abs() < 1e-3, "{far}");
    // Undo goes straight back to the whole rectangle.
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(count(&s), (1, 4));
    assert!((fill_area(&s) - 8000.0).abs() < 0.5);
    // Deleting parts is an edit too.
    run(&mut s, "raw.select_rect", json!({"x0": 50, "y0": -20, "x1": 200, "y1": 200}));
    run(&mut s, "edit.delete", json!({}));
    assert!((fill_area(&s) - 4000.0).abs() < 0.5, "{}", fill_area(&s));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(count(&s), (1, 4));
}

#[test]
fn shift_marquees_add_parts() {
    let mut s = rect_session();
    run(&mut s, "raw.select_rect", json!({"x0": -20, "y0": -20, "x1": 30, "y1": 30}));
    let first = s.selection.len();
    run(&mut s, "raw.select_rect", json!({"x0": 70, "y0": 50, "x1": 130, "y1": 100, "add": true}));
    assert!(s.selection.len() > first);
    assert!((fill_area(&s) - 8000.0).abs() < 0.5);
    // Letting go heals both cuts.
    run(&mut s, "edit.deselect", json!({}));
    assert_eq!(count(&s), (1, 4));
}

#[test]
fn a_marquee_over_a_whole_raw_shape_selects_it_without_cutting() {
    let mut s = rect_session();
    let r = run(&mut s, "raw.select_rect", json!({"x0": -10, "y0": -10, "x1": 110, "y1": 90}));
    assert_eq!(r["cut"], 0);
    assert_eq!(s.selection.len(), 5);
    assert_eq!(count(&s), (1, 4));
}

#[test]
fn deleting_marquee_selected_stroke_fuses_same_fill_donut_and_undoes_in_one_step() {
    let mut s = Session::new(anicraft_doc::Document::default());
    run(&mut s, "draw.object_drawing", json!({"on": false}));
    // 1. Donut: outer oval (radius 100) + inner oval (radius 50) centred at (100, 100), then remove inner fill.
    run(&mut s, "draw.ellipse", json!({"x": 0, "y": 0, "w": 200, "h": 200, "fill": "#3366cc", "stroke": "#000000", "stroke_width": 2}));
    run(&mut s, "draw.ellipse", json!({"x": 50, "y": 50, "w": 100, "h": 100, "fill": "#3366cc", "stroke": "#000000", "stroke_width": 2}));
    run(&mut s, "edit.deselect", json!({}));
    run(&mut s, "element.pick", json!({"x": 100, "y": 100}));
    run(&mut s, "edit.delete", json!({}));

    let pre_counts = count(&s);
    assert_eq!(pre_counts.0, 1, "donut starts with one fill");
    assert!(pre_counts.1 >= 2, "donut starts with outer and inner strokes");
    let pre_area = fill_area(&s);
    let pre_stroke_len: f32 = raw(&s).iter().filter(|e| !is_fill(e)).map(|e| length(e)).sum();
    let history = s.history_len();

    // 2. Marquee-select the top-right quadrant of the donut (both fill and stroke portions).
    let cut = run(&mut s, "raw.select_rect", json!({"x0": 100, "y0": -20, "x1": 220, "y1": 100}));
    assert!(cut["cut"].as_u64().unwrap_or(0) >= 3, "marquee cut fill and strokes: {cut}");
    assert!(count(&s).0 > 1, "provisional marquee cut splits the fill");

    // 3. Deselect the fill inside the marquee, leaving only the selected stroke portions.
    run(&mut s, "element.pick", json!({"x": 155, "y": 45, "add": true}));
    assert!(!s.selection.is_empty(), "stroke portions remain selected");
    assert!(
        raw(&s).iter().filter(|e| s.selection.has_id(e.id)).all(|e| !is_fill(e)),
        "only stroke pieces are selected after deselecting the fill"
    );

    // 4. Delete the selected stroke.
    run(&mut s, "edit.delete", json!({}));
    assert_eq!(s.history_len(), history + 1, "marquee + stroke delete is one undo step");

    // Adjacent pieces of the same donut fill must be fused back into one fill with no internal seam.
    let fills: Vec<Arc<Element>> = raw(&s).into_iter().filter(|e| is_fill(e)).collect();
    assert_eq!(fills.len(), 1, "same-fill donut pieces must fuse after deleting marquee stroke");
    assert!((fill_area(&s) - pre_area).abs() < 2.0, "donut fill area preserved: {} vs {pre_area}", fill_area(&s));
    let post_stroke_len: f32 = raw(&s).iter().filter(|e| !is_fill(e)).map(|e| length(e)).sum();
    assert!(post_stroke_len < pre_stroke_len * 0.85, "selected stroke portions were deleted: {post_stroke_len} vs {pre_stroke_len}");

    let donut_loops = polylines(&fills[0]);
    assert_eq!(donut_loops.len(), 2, "fused donut fill has only outer and hole contours");
    let center = Vec2::new(100.0, 100.0);
    for pl in &donut_loops {
        for &pt in &pl.points {
            let r = pt.distance(center);
            assert!(
                (r - 100.0).abs() < 1.5 || (r - 50.0).abs() < 1.5,
                "contour point {pt:?} (r={r:.2}) must lie on outer or inner oval, not an internal marquee seam"
            );
        }
    }

    // Undo restores the pre-delete stroke and fill state in one step.
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.history_len(), history);
    assert_eq!(count(&s), pre_counts, "undo restores pre-delete fill and stroke counts");
    let undone_stroke_len: f32 = raw(&s).iter().filter(|e| !is_fill(e)).map(|e| length(e)).sum();
    assert!((undone_stroke_len - pre_stroke_len).abs() < 1.0, "undo restores deleted strokes: {undone_stroke_len} vs {pre_stroke_len}");
    assert!((fill_area(&s) - pre_area).abs() < 2.0, "undo restores fill area");

    // Redo back to the post-delete fused donut, then apply Ink Bottle to the donut fill.
    run(&mut s, "edit.redo", json!({}));
    let inked = run(&mut s, "paint.ink", json!({"x": 45, "y": 45, "color": "#00aa00", "width": 4}));
    let inked_ids = inked["elements"].as_array().expect("Ink Bottle returns raw stroke elements");
    assert!(!inked_ids.is_empty(), "Ink Bottle outlined the donut fill");
    let raw_after = raw(&s);
    assert_eq!(raw_after.iter().filter(|e| is_fill(e)).count(), 1, "donut fill stays a single fused bare fill");
    let strokes: Vec<&Arc<Element>> = raw_after.iter().filter(|e| !is_fill(e)).collect();
    assert!(!strokes.is_empty(), "donut has raw outline strokes after Ink Bottle");
    for st_el in &strokes {
        let ElementKind::Shape(sh) = &st_el.kind else { panic!("expected shape") };
        let st = sh.stroke.as_ref().expect("raw outline carries stroke");
        assert_eq!(st.color, anicraft_doc::Rgba::hex(0x00aa00), "Ink Bottle restyled all donut outline strokes");
        assert!((st.width - 4.0).abs() < 1e-4, "Ink Bottle applied requested width");
        for pl in &polylines(st_el) {
            for &pt in &pl.points {
                let r = pt.distance(center);
                assert!(
                    (r - 100.0).abs() < 1.5 || (r - 50.0).abs() < 1.5,
                    "Ink Bottle stroke point {pt:?} (r={r:.2}) must lie on outer or inner oval, not a marquee seam"
                );
            }
        }
    }
}

#[test]
fn deleting_marquee_selected_stroke_keeps_different_fills_separate_and_respects_remaining_stroke() {
    // Negative control 1: adjacent fills of DIFFERENT colours must NOT fuse when their separating
    // marquee-selected stroke is deleted, while each fill heals its own marquee cut.
    let mut s = Session::new(anicraft_doc::Document::default());
    run(&mut s, "draw.object_drawing", json!({"on": false}));
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 100, "h": 100, "fill": "#ff0000", "stroke": "#000000", "stroke_width": 2}));
    run(&mut s, "draw.rect", json!({"x": 100, "y": 0, "w": 100, "h": 100, "fill": "#0000ff", "stroke": "#000000", "stroke_width": 2}));
    assert_eq!(count(&s).0, 2, "starts with red and blue fills");

    run(&mut s, "raw.select_rect", json!({"x0": 50, "y0": -10, "x1": 150, "y1": 110}));
    assert_eq!(count(&s).0, 4, "marquee splits both fills");
    run(&mut s, "element.pick", json!({"x": 75, "y": 50, "add": true}));
    run(&mut s, "element.pick", json!({"x": 125, "y": 50, "add": true}));
    assert!(raw(&s).iter().filter(|e| s.selection.has_id(e.id)).all(|e| !is_fill(e)));
    run(&mut s, "edit.delete", json!({}));

    let fills: Vec<Arc<Element>> = raw(&s).into_iter().filter(|e| is_fill(e)).collect();
    assert_eq!(fills.len(), 2, "each colour fused its own marquee seam, but red and blue stayed distinct");
    for f in &fills {
        assert!((area(f) - 10_000.0).abs() < 2.0, "each distinct fill keeps its full 100x100 area: {}", area(f));
    }

    // Negative control 2: a remaining stroke between two same-colour fills still separates them;
    // deleting that dividing stroke fuses them.
    let mut t = Session::new(anicraft_doc::Document::default());
    run(&mut t, "draw.object_drawing", json!({"on": false}));
    run(&mut t, "draw.rect", json!({"x": 0, "y": 0, "w": 200, "h": 100, "fill": "#ff0000", "stroke": "#000000", "stroke_width": 2}));
    run(&mut t, "draw.line", json!({"x0": 100, "y0": -10, "x1": 100, "y1": 110, "stroke": "#000000", "stroke_width": 2}));
    assert_eq!(count(&t).0, 2, "dividing line splits the fill in two");

    // Deleting an unrelated outer edge keeps the dividing stroke intact, so fills stay split.
    run(&mut t, "element.pick", json!({"x": 50, "y": 0}));
    run(&mut t, "edit.delete", json!({}));
    assert_eq!(count(&t).0, 2, "remaining dividing stroke still separates the two same-colour fills");

    // Deleting the dividing stroke itself fuses the two same-colour fills into one.
    run(&mut t, "element.pick", json!({"x": 100, "y": 50}));
    run(&mut t, "edit.delete", json!({}));
    assert_eq!(count(&t).0, 1, "deleting the dividing stroke fuses the two adjacent same-colour fills");
    assert!((fill_area(&t) - 20_000.0).abs() < 2.0);
}

#[test]
fn deleting_marquee_stroke_heals_deselected_cut_on_other_shape_and_layer() {
    let mut s = Session::new(anicraft_doc::Document::default());
    run(&mut s, "draw.object_drawing", json!({"on": false}));
    let l1 = s.layer;
    // Two disjoint raw ovals on Layer 1.
    run(&mut s, "draw.ellipse", json!({"x": 0, "y": 0, "w": 80, "h": 80, "fill": "#3366cc", "stroke": "#000000", "stroke_width": 2}));
    run(&mut s, "draw.ellipse", json!({"x": 120, "y": 0, "w": 80, "h": 80, "fill": "#cc6633", "stroke": "#000000", "stroke_width": 2}));
    // And another raw oval on Layer 2 crossing the same marquee's right edge.
    let l2 = anicraft_doc::LayerId(run(&mut s, "layer.new", json!({}))["layer"].as_u64().unwrap());
    run(&mut s, "draw.ellipse", json!({"x": 110, "y": 120, "w": 80, "h": 80, "fill": "#33aa55", "stroke": "#000000", "stroke_width": 2}));
    let history = s.history_len();

    let layer_fills = |s: &Session, l: anicraft_doc::LayerId| {
        s.elements_on(l).into_iter().filter(|e| matches!(&e.kind, ElementKind::Shape(sh) if sh.merge && sh.fill.is_some())).count()
    };
    assert_eq!((layer_fills(&s, l1), layer_fills(&s, l2)), (2, 1));

    // One marquee cuts all three ovals across both layers.
    run(&mut s, "raw.select_rect", json!({"x0": 40, "y0": -10, "x1": 160, "y1": 210}));
    assert!(layer_fills(&s, l1) > 2 && layer_fills(&s, l2) > 1, "marquee split fills on both layers");

    // Keep only one stroke piece of the first oval on Layer 1 selected.
    let keep_stroke = s
        .elements_on(l1)
        .into_iter()
        .find(|e| s.selection.contains(l1, e.id) && !is_fill(e) && s.element_bounds_on(l1, e.id).center().x < 100.0)
        .expect("a cut stroke piece on first oval")
        .id;
    run(&mut s, "element.select", json!({"ids": [keep_stroke.0]}));
    run(&mut s, "edit.delete", json!({}));

    assert_eq!(s.history_len(), history + 1);
    assert_eq!(layer_fills(&s, l1), 2, "both ovals on Layer 1 healed their deselected marquee cuts");
    assert_eq!(layer_fills(&s, l2), 1, "oval on Layer 2 healed its deselected marquee cut");

    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.history_len(), history);
    assert_eq!((layer_fills(&s, l1), layer_fills(&s, l2)), (2, 1));
}

#[test]
fn lasso_cut_and_gesture_move_on_stroke_heal_deselected_fill_and_noop_keeps_provisional() {
    let make_donut = || {
        let mut s = Session::new(anicraft_doc::Document::default());
        run(&mut s, "draw.object_drawing", json!({"on": false}));
        run(&mut s, "draw.ellipse", json!({"x": 0, "y": 0, "w": 200, "h": 200, "fill": "#3366cc", "stroke": "#000000", "stroke_width": 2}));
        run(&mut s, "draw.ellipse", json!({"x": 50, "y": 50, "w": 100, "h": 100, "fill": "#3366cc", "stroke": "#000000", "stroke_width": 2}));
        run(&mut s, "edit.deselect", json!({}));
        run(&mut s, "element.pick", json!({"x": 100, "y": 100}));
        run(&mut s, "edit.delete", json!({}));
        run(&mut s, "edit.deselect", json!({}));
        s
    };

    // 1. Lasso selection + deselect fill + delete stroke fuses the donut fill in one undo step.
    let mut s = make_donut();
    let history = s.history_len();
    run(&mut s, "raw.select_area", json!({"points": [[100, -20], [220, -20], [220, 100], [100, 100]]}));
    assert!(count(&s).0 > 1, "lasso provisionally split the donut fill");
    run(&mut s, "element.pick", json!({"x": 155, "y": 45, "add": true}));
    run(&mut s, "edit.delete", json!({}));
    assert_eq!(count(&s).0, 1, "lasso stroke delete healed the deselected donut fill");
    assert_eq!(s.history_len(), history + 1);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(count(&s).0, 1);

    // 2. edit.cut (Ctrl+X) on marquee-selected stroke fuses the donut fill and copies only strokes.
    let mut c = make_donut();
    let history = c.history_len();
    run(&mut c, "raw.select_rect", json!({"x0": 100, "y0": -20, "x1": 220, "y1": 100}));
    run(&mut c, "element.pick", json!({"x": 155, "y": 45, "add": true}));
    run(&mut c, "edit.cut", json!({}));
    assert_eq!(count(&c).0, 1, "Ctrl+X on stroke healed the deselected donut fill");
    assert!(c.clipboard.elements().all(|e| !is_fill(e)), "clipboard holds only the cut strokes");
    assert_eq!(c.history_len(), history + 1);
    run(&mut c, "edit.undo", json!({}));
    assert_eq!(count(&c).0, 1);

    // 3. No-op command keeps the provisional cut alive with no undo step; gesture move heals the fill.
    let mut m = make_donut();
    m.mark_saved();
    let history = m.history_len();
    run(&mut m, "raw.select_rect", json!({"x0": 100, "y0": -20, "x1": 220, "y1": 100}));
    run(&mut m, "element.pick", json!({"x": 155, "y": 45, "add": true}));
    let cut_counts = count(&m);
    assert!(cut_counts.0 > 1);
    run(&mut m, "element.translate", json!({"dx": 0, "dy": 0}));
    assert_eq!(m.history_len(), history, "no-op translate records no undo step");
    assert!(!m.is_dirty(), "no-op translate leaves saved document clean");
    assert_eq!(count(&m), cut_counts, "provisional cut stays intact after no-op");
    // No-op gesture also keeps the provisional cut intact.
    m.begin_gesture("Move");
    m.end_gesture();
    assert_eq!(m.history_len(), history);
    assert!(!m.is_dirty());
    assert_eq!(count(&m), cut_counts);
    // Real gesture move heals the deselected donut fill and records one undo step.
    m.begin_gesture("Move");
    run(&mut m, "element.translate", json!({"dx": 40, "dy": 0}));
    run(&mut m, "draw.drop", json!({}));
    m.end_gesture();
    assert_eq!(m.history_len(), history + 1);
    assert_eq!(count(&m).0, 1, "moving marquee stroke healed deselected donut fill");
    run(&mut m, "edit.undo", json!({}));
    assert_eq!(count(&m).0, 1);
}

#[test]
fn chained_shift_marquees_bend_float_and_symbol_picture_stay_consistent() {
    // 1. Chained Shift-marquees remap to the original element for both heal_cut and commit healing.
    let mut s = rect_session();
    run(&mut s, "raw.select_rect", json!({"x0": -20, "y0": -20, "x1": 30, "y1": 100}));
    run(&mut s, "raw.select_rect", json!({"x0": 70, "y0": -20, "x1": 120, "y1": 100, "add": true}));
    run(&mut s, "element.pick", json!({"x": 50, "y": 40}));
    assert_eq!(count(&s), (1, 4), "chained Shift-marquees heal cleanly on pick");
    assert_eq!(s.selection.len(), 1, "picking unselected cut piece maps back to original fill");

    run(&mut s, "raw.select_rect", json!({"x0": -20, "y0": -20, "x1": 30, "y1": 100}));
    run(&mut s, "raw.select_rect", json!({"x0": 70, "y0": -20, "x1": 120, "y1": 100, "add": true}));
    run(&mut s, "element.pick", json!({"x": 15, "y": 40, "add": true}));
    run(&mut s, "element.pick", json!({"x": 85, "y": 40, "add": true}));
    assert!(raw(&s).iter().filter(|e| s.selection.has_id(e.id)).all(|e| !is_fill(e)));
    run(&mut s, "element.set_stroke", json!({"color": "#00aa00"}));
    assert_eq!(count(&s).0, 1, "chained Shift-marquee commit heals all unselected fill pieces without duplication");
    assert!((fill_area(&s) - 8000.0).abs() < 0.5, "fill area preserved: {}", fill_area(&s));

    // 2. raw_grab -> begin_gesture("Bend") -> path.bend_segment keeps the grabbed id valid.
    let mut b = Session::new(anicraft_doc::Document::default());
    run(&mut b, "draw.object_drawing", json!({"on": false}));
    run(&mut b, "draw.rect", json!({"x": 0, "y": 0, "w": 100, "h": 80, "fill": "#ff0000", "stroke": null}));
    run(&mut b, "draw.line", json!({"x0": 150, "y0": 0, "x1": 150, "y1": 80, "stroke": "#000000"}));
    run(&mut b, "raw.select_rect", json!({"x0": 50, "y0": -10, "x1": 180, "y1": 40}));
    run(&mut b, "element.pick", json!({"x": 75, "y": 20, "add": true}));
    let grabbed = b.raw_grab(Vec2::new(25.0, 0.0), 3.0, 4.5);
    let Some((_, crate::cmds_raw::Grab::Segment { id, cmd, t, at })) = grabbed else {
        panic!("expected Segment grab on unselected fill edge, got {grabbed:?}");
    };
    b.begin_gesture("Bend");
    let bent = run(&mut b, "path.bend_segment", json!({"x": at.x, "y": at.y, "dx": 0, "dy": -15, "id": id.0, "cmd": cmd, "t": t, "merge": false}));
    let ids: Vec<u64> = bent["changed"].as_array().unwrap().iter().filter_map(|v| v.as_u64()).collect();
    run(&mut b, "raw.merge", json!({"ids": ids}));
    b.end_gesture();
    assert_eq!(count(&b).0, 1, "bending unselected cut piece succeeds and leaves one fill");

    // 3. draw.float on a topmost cut stroke preserves self.floating without clobbering it.
    let mut f = Session::new(anicraft_doc::Document::default());
    run(&mut f, "draw.object_drawing", json!({"on": false}));
    run(&mut f, "draw.rect", json!({"x": 0, "y": 0, "w": 100, "h": 80, "fill": "#ff0000", "stroke": null}));
    run(&mut f, "draw.line", json!({"x0": 150, "y0": 0, "x1": 150, "y1": 80, "stroke": "#000000"}));
    run(&mut f, "raw.select_rect", json!({"x0": 50, "y0": -10, "x1": 180, "y1": 40}));
    run(&mut f, "element.pick", json!({"x": 75, "y": 20, "add": true}));
    let floated = run(&mut f, "draw.float", json!({}));
    assert_eq!(floated["floating"], 1);
    assert!(f.floating.is_some(), "no-op draw.float keeps floating state intact");

    // 4. Inside an open symbol, stage_picture() stays consistent with self.doc after gesture commit.
    let mut sym = Session::new(anicraft_doc::Document::default());
    run(&mut sym, "draw.object_drawing", json!({"on": false}));
    run(&mut sym, "draw.rect", json!({"x": 0, "y": 0, "w": 100, "h": 80, "fill": "#ff0000", "stroke": "#000000"}));
    run(&mut sym, "edit.select_all", json!({}));
    let inst = run(&mut sym, "modify.convert_to_symbol", json!({"name": "Sym"}))["instance"].as_u64().unwrap();
    run(&mut sym, "symbol.edit", json!({"id": inst}));
    run(&mut sym, "raw.select_rect", json!({"x0": 0, "y0": -50, "x1": 60, "y1": 50}));
    let fill_sel: Vec<u64> = sym.selected_elements().into_iter().filter(|(_, e)| is_fill(e)).map(|(_, e)| e.id.0).collect();
    for fid in fill_sel {
        run(&mut sym, "element.select", json!({"ids": [fid], "toggle": true}));
    }
    let pic_fills = |s: &Session| {
        let pic = s.stage_picture();
        let front = pic.front.as_ref().expect("open symbol front");
        front.timeline.layers[0].keyframe_at(front.frame).unwrap().elements.iter().filter(|e| is_fill(e)).count()
    };
    assert!(pic_fills(&sym) > 1, "provisional cut shows split fills in picture before commit");
    sym.begin_gesture("Move");
    run(&mut sym, "element.translate", json!({"dx": 30, "dy": 0}));
    run(&mut sym, "draw.drop", json!({}));
    sym.end_gesture();
    assert_eq!(pic_fills(&sym), 1, "open symbol stage_picture reflects healed fill after gesture commit");
}

#[test]
fn partial_absorption_in_marquee_does_not_duplicate_fills_or_strokes_on_commit() {
    let make_split_fill = || {
        let mut s = Session::new(anicraft_doc::Document::default());
        run(&mut s, "draw.object_drawing", json!({"on": false}));
        run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 200, "h": 100, "fill": "#ff0000", "stroke": null}));
        run(&mut s, "draw.line", json!({"x0": 100, "y0": 0, "x1": 100, "y1": 100, "stroke": "#000000", "stroke_width": 2}));
        assert_eq!(count(&s).0, 2, "dividing stroke splits the red fill into two pieces");
        assert!((fill_area(&s) - 20_000.0).abs() < 2.0);
        s
    };

    // 1. Moving the marquee-cut piece away must not regenerate the absorbed half at its old spot.
    let mut m = make_split_fill();
    run(&mut m, "raw.select_rect", json!({"x0": 50, "y0": -10, "x1": 150, "y1": 110}));
    m.begin_gesture("Move");
    run(&mut m, "element.translate", json!({"dx": 0, "dy": 150}));
    run(&mut m, "draw.drop", json!({}));
    m.end_gesture();
    assert!((fill_area(&m) - 20_000.0).abs() < 2.0, "move preserves exact fill area without duplication: {}", fill_area(&m));

    // 2. Recoloring the marquee-cut fill must not leave an overlapping red fill underneath.
    let mut r = make_split_fill();
    run(&mut r, "raw.select_rect", json!({"x0": 50, "y0": -10, "x1": 150, "y1": 110}));
    run(&mut r, "element.set_fill", json!({"color": "#00ff00"}));
    assert!((fill_area(&r) - 20_000.0).abs() < 2.0, "recolor preserves exact fill area without overlap: {}", fill_area(&r));

    // 3. Grouping the marquee-cut piece must leave only the untouched outer halves (area 10,000) on stage.
    let mut g = make_split_fill();
    run(&mut g, "raw.select_rect", json!({"x0": 50, "y0": -10, "x1": 150, "y1": 110}));
    run(&mut g, "modify.group", json!({}));
    assert!((fill_area(&g) - 10_000.0).abs() < 2.0, "group leaves exact ungrouped fill area on stage: {}", fill_area(&g));

    // 4. Deselecting the fused fill while cut border strokes keep the provisional cut live, then
    // moving the dividing stroke by dx = 10, heals both marquee seams without duplicating F0.
    let mut d = Session::new(anicraft_doc::Document::default());
    run(&mut d, "draw.object_drawing", json!({"on": false}));
    run(&mut d, "draw.rect", json!({"x": 0, "y": 0, "w": 200, "h": 100, "fill": "#ff0000", "stroke": "#000000", "stroke_width": 2}));
    run(&mut d, "draw.line", json!({"x0": 100, "y0": 0, "x1": 100, "y1": 100, "stroke": "#000000", "stroke_width": 2}));
    assert_eq!(count(&d).0, 2);
    run(&mut d, "raw.select_rect", json!({"x0": 50, "y0": -10, "x1": 150, "y1": 110}));
    run(&mut d, "element.pick", json!({"x": 75, "y": 50, "add": true}));
    assert!(raw(&d).iter().filter(|e| d.selection.has_id(e.id)).all(|e| !is_fill(e)));
    d.begin_gesture("Move");
    run(&mut d, "element.translate", json!({"dx": 10, "dy": 0}));
    run(&mut d, "draw.drop", json!({}));
    d.end_gesture();
    assert_eq!(count(&d).0, 2, "shifted dividing stroke splits healed fill cleanly into two pieces");
    assert!((fill_area(&d) - 20_000.0).abs() < 2.0, "moving dividing stroke preserves exact fill area: {}", fill_area(&d));

    // 5. Same partial-absorption case for collinear strokes split by a crossing stroke inside the marquee.
    let mut st = Session::new(anicraft_doc::Document::default());
    run(&mut st, "draw.object_drawing", json!({"on": false}));
    run(&mut st, "draw.line", json!({"x0": 0, "y0": 50, "x1": 200, "y1": 50, "stroke": "#000000", "stroke_width": 2}));
    run(&mut st, "draw.line", json!({"x0": 100, "y0": 40, "x1": 100, "y1": 60, "stroke": "#000000", "stroke_width": 2}));
    let pre_len: f32 = raw(&st).iter().map(|e| length(e)).sum();
    run(&mut st, "raw.select_rect", json!({"x0": 50, "y0": 0, "x1": 150, "y1": 100}));
    st.begin_gesture("Move");
    run(&mut st, "element.translate", json!({"dx": 0, "dy": 150}));
    run(&mut st, "draw.drop", json!({}));
    st.end_gesture();
    let post_len: f32 = raw(&st).iter().map(|e| length(e)).sum();
    assert!((post_len - pre_len).abs() < 1.5, "moving cut collinear strokes preserves exact total stroke length: {post_len} vs {pre_len}");
}

#[test]
fn deleting_widely_separated_raw_strokes_preserves_untouched_middle_artwork() {
    let mut s = Session::new(anicraft_doc::Document::default());
    run(&mut s, "draw.object_drawing", json!({"on": false}));

    // Cluster A at x = 0..100 (split by stroke at x = 50).
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 100, "h": 100, "fill": "#ff0000", "stroke": null}));
    run(&mut s, "draw.line", json!({"x0": 50, "y0": 0, "x1": 50, "y1": 100, "stroke": "#000000", "stroke_width": 2}));

    // Untouched middle artwork at x = 500..650: one named raw shape and one turned-off fill (PaintMemory).
    run(&mut s, "draw.rect", json!({"x": 500, "y": 0, "w": 60, "h": 60, "fill": "#00aa00", "stroke": null}));
    let named_id = raw(&s).into_iter().find(|e| s.element_bounds(e.id).center().x > 490.0).unwrap().id;
    {
        let kf = s.editable_keyframe().unwrap();
        let el = kf.elements.iter_mut().find(|e| e.id == named_id).unwrap();
        Arc::make_mut(el).name = "KeepMe".to_string();
    }
    run(&mut s, "draw.rect", json!({"x": 600, "y": 0, "w": 50, "h": 50, "fill": "#aaaa00", "stroke": null}));
    let off_id = raw(&s).into_iter().find(|e| s.element_bounds(e.id).center().x > 590.0).unwrap().id;
    run(&mut s, "element.select", json!({"ids": [off_id.0]}));
    run(&mut s, "element.set_fill", json!({"color": null}));
    assert!(s.elements_on(s.layer).into_iter().any(|e| e.id == off_id), "turned-off fill raw shape exists before delete");

    // Cluster B at x = 1000..1100 (split by stroke at x = 1050).
    run(&mut s, "draw.rect", json!({"x": 1000, "y": 0, "w": 100, "h": 100, "fill": "#0000ff", "stroke": null}));
    run(&mut s, "draw.line", json!({"x0": 1050, "y0": 0, "x1": 1050, "y1": 100, "stroke": "#000000", "stroke_width": 2}));

    // Delete both widely separated dividing strokes together.
    let stroke_a = raw(&s).into_iter().find(|e| !is_fill(e) && s.element_bounds(e.id).center().x < 200.0).unwrap().id;
    let stroke_b = raw(&s).into_iter().find(|e| !is_fill(e) && s.element_bounds(e.id).center().x > 900.0).unwrap().id;
    run(&mut s, "element.select", json!({"ids": [stroke_a.0, stroke_b.0]}));
    run(&mut s, "edit.delete", json!({}));

    let els = s.elements_on(s.layer);
    let cluster_a_fills: Vec<&Arc<Element>> = els.iter().filter(|e| is_fill(e) && s.element_bounds(e.id).center().x < 200.0).collect();
    let cluster_b_fills: Vec<&Arc<Element>> = els.iter().filter(|e| is_fill(e) && s.element_bounds(e.id).center().x > 900.0).collect();
    assert_eq!(cluster_a_fills.len(), 1, "Cluster A fused into one fill");
    assert_eq!(cluster_b_fills.len(), 1, "Cluster B fused into one fill");

    let kept_named = els.iter().find(|e| e.id == named_id).expect("untouched middle named raw shape kept its exact ElementId");
    assert_eq!(kept_named.name, "KeepMe", "untouched middle raw shape kept its name");
    assert!(els.iter().any(|e| e.id == off_id), "untouched middle turned-off fill (PaintMemory) survived without being merged away");
}

// ----- the lasso (`raw.select_area`, issue #515) -------------------------------------------------

#[test]
fn lasso_cuts_raw_fill_with_triangle_and_rest_stays_unselected() {
    let mut s = rect_session();
    let history = s.history_len();
    let whole_area = fill_area(&s);
    // Triangle over the upper-right diagonal half of the 100 × 80 raw rectangle.
    let tri = json!([[0, -10], [110, -10], [110, 90]]);
    let loop_bounds = anicraft_geom::Rect::new(0.0, -10.0, 110.0, 90.0);
    let r = run(&mut s, "raw.select_area", json!({"points": tri}));
    assert!(r["cut"].as_u64().unwrap_or(0) > 0, "triangle cut the raw shape: {r}");
    let els = s.visible_elements();
    let sel_fills: Vec<&Arc<Element>> = els.iter().filter(|e| s.selection.has_id(e.id) && is_fill(e)).collect();
    let unsel_fills: Vec<&Arc<Element>> = els.iter().filter(|e| !s.selection.has_id(e.id) && is_fill(e)).collect();
    assert!(!sel_fills.is_empty(), "a cut fill piece is selected");
    assert!(!unsel_fills.is_empty(), "the rest of the fill stays unselected");
    let sel_area: f32 = sel_fills.iter().map(|e| area(e)).sum();
    let unsel_area: f32 = unsel_fills.iter().map(|e| area(e)).sum();
    assert!(sel_area > 0.0 && sel_area < whole_area, "selected part is smaller than the whole: {sel_area} vs {whole_area}");
    assert!((sel_area + unsel_area - whole_area).abs() < 1.0, "parts add up: {sel_area} + {unsel_area} vs {whole_area}");
    for e in &sel_fills {
        let b = s.element_bounds(e.id);
        assert!(b.min.x >= loop_bounds.min.x - 1.0 && b.min.y >= loop_bounds.min.y - 1.0 && b.max.x <= loop_bounds.max.x + 1.0 && b.max.y <= loop_bounds.max.y + 1.0, "part bounds inside loop bounds: {b:?}");
    }
    // Selecting alone adds no undo step; deselecting heals the cut back whole.
    assert_eq!(s.history_len(), history);
    run(&mut s, "edit.deselect", json!({}));
    assert_eq!(count(&s), (1, 4), "deselect heals the lasso cut");
    // Cutting and deleting the lassoed half is one undo step back to the whole rectangle.
    run(&mut s, "raw.select_area", json!({"points": tri}));
    run(&mut s, "edit.delete", json!({}));
    assert_eq!(s.history_len(), history + 1);
    assert!(fill_area(&s) < whole_area * 0.9);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(count(&s), (1, 4));
    assert!((fill_area(&s) - whole_area).abs() < 1.0);
}

#[test]
fn lasso_picks_only_objects_wholly_inside_including_concave_loops() {
    let mut s = Session::default();
    run(&mut s, "draw.rect", json!({"x": 10, "y": 10, "w": 20, "h": 20, "object": true}));
    let inside_id = s.selection.ids().next().unwrap();
    run(&mut s, "draw.rect", json!({"x": 45, "y": 45, "w": 40, "h": 40, "object": true}));
    let crossing_id = s.selection.ids().next().unwrap();
    // Triangle (0,0)-(100,0)-(0,100) wholly holds [10..30, 10..30], crosses [45..85, 45..85].
    run(&mut s, "raw.select_area", json!({"points": [[0, 0], [100, 0], [0, 100]]}));
    assert!(s.selection.has_id(inside_id), "object wholly inside is picked");
    assert!(!s.selection.has_id(crossing_id), "object crossing the edge is not picked");
    // A concave C-loop whose arms contain all four corners of a tall box [15..25, 10..90]
    // while its notch cuts across the middle [15..25, 40..60] must not pick that box.
    run(&mut s, "draw.rect", json!({"x": 15, "y": 10, "w": 10, "h": 80, "object": true}));
    let tall_id = s.selection.ids().next().unwrap();
    let c_loop = json!([[0, 0], [40, 0], [40, 30], [10, 30], [10, 70], [40, 70], [40, 100], [0, 100]]);
    run(&mut s, "raw.select_area", json!({"points": c_loop}));
    assert!(!s.selection.has_id(tall_id), "object spanning a concave notch is not wholly inside");
}

#[test]
fn lasso_add_keeps_earlier_selection() {
    let mut s = Session::default();
    run(&mut s, "draw.rect", json!({"x": 10, "y": 10, "w": 20, "h": 20, "object": true}));
    let a = s.selection.ids().next().unwrap();
    run(&mut s, "draw.rect", json!({"x": 200, "y": 10, "w": 20, "h": 20, "object": true}));
    let b = s.selection.ids().next().unwrap();
    run(&mut s, "raw.select_area", json!({"points": [[0, 0], [50, 0], [50, 50], [0, 50]]}));
    assert!(s.selection.has_id(a) && !s.selection.has_id(b));
    run(&mut s, "raw.select_area", json!({"points": [[190, 0], [240, 0], [240, 50], [190, 50]], "add": true}));
    assert!(s.selection.has_id(a) && s.selection.has_id(b), "add keeps the earlier selection");
}

#[test]
fn lasso_handles_self_intersecting_degenerate_and_over_limit_loops() {
    let mut s = rect_session();
    let whole_area = fill_area(&s);
    // Self-intersecting bowtie across the raw rectangle: selects both lobes (even-odd).
    let bowtie = run(&mut s, "raw.select_area", json!({"points": [[-10, -10], [110, 90], [110, -10], [-10, 90]]}));
    assert!(bowtie["cut"].as_u64().unwrap_or(0) > 0, "self-intersecting loop cuts under even-odd");
    assert!((fill_area(&s) - whole_area).abs() < 1.0);
    // Degenerate loops (empty, 2 points, collinear) cut nothing and behave like a zero-size marquee.
    for pts in [json!([]), json!([[0, 0], [50, 50]]), json!([[0, 0], [20, 20], [50, 50], [100, 100]])] {
        let r = run(&mut s, "raw.select_area", json!({"points": pts}));
        assert_eq!(r["cut"], 0);
        assert!(s.selection.is_empty(), "clears selection when add is false");
        assert_eq!(count(&s), (1, 4), "earlier provisional cut healed");
    }
    // With add: true, a degenerate loop keeps the existing selection.
    run(&mut s, "element.pick", json!({"x": 50, "y": 40}));
    let kept = s.selection.len();
    assert!(kept > 0);
    let r = run(&mut s, "raw.select_area", json!({"points": [[0, 0], [10, 10]], "add": true}));
    assert_eq!(r["cut"], 0);
    assert_eq!(s.selection.len(), kept);
    // Over-limit point count and bad points are refused cleanly.
    let too_many: Vec<Value> = (0..10_001).map(|i| json!([i % 100, i / 100])).collect();
    assert!(s.execute("raw.select_area", &json!({"points": too_many})).is_err());
    assert!(s.execute("raw.select_area", &json!({"points": [[0, 0], [1e30, 0], [0, 10]]})).is_err());
    assert!(s.execute("raw.select_area", &json!({"points": [[0, 0], [null, 10], [10, 10]]})).is_err());
    assert!(s.execute("raw.select_area", &json!({})).is_err());
}

#[test]
fn lasso_on_tween_interior_excludes_outside_raw_shapes_and_keeps_overlapping_ones() {
    let mut s = Session::new(anicraft_doc::Document::default());
    run(&mut s, "draw.object_drawing", json!({"on": false}));
    // Outside the triangle (0,0)-(100,0)-(0,100) yet inside its bounding box [0..100, 0..100].
    run(&mut s, "draw.rect", json!({"x": 70, "y": 70, "w": 10, "h": 10, "fill": "#ff0000", "stroke": null}));
    // Partly inside and partly outside the triangle (neither wholly inside nor disjoint).
    run(&mut s, "draw.rect", json!({"x": 30, "y": 30, "w": 30, "h": 30, "fill": "#00aa00", "stroke": null}));
    // Larger fill that completely encloses a small lasso polygon tested below.
    run(&mut s, "draw.rect", json!({"x": 200, "y": 200, "w": 100, "h": 100, "fill": "#0000ff", "stroke": null}));
    run(&mut s, "timeline.goto", json!({"frame": 10}));
    run(&mut s, "timeline.insert_keyframe", json!({}));
    run(&mut s, "timeline.goto", json!({"frame": 0}));
    run(&mut s, "timeline.create_shape_tween", json!({}));
    run(&mut s, "timeline.goto", json!({"frame": 5}));

    let els = s.visible_elements();
    let find_near = |cx: f32, cy: f32| {
        els.iter()
            .find(|e| {
                let c = s.element_bounds(e.id).center();
                (c.x - cx).abs() < 5.0 && (c.y - cy).abs() < 5.0
            })
            .expect("tweened raw shape")
            .id
    };
    let outside_id = find_near(75.0, 75.0);
    let crossing_id = find_near(45.0, 45.0);
    let enclosing_id = find_near(250.0, 250.0);

    let r = run(&mut s, "raw.select_area", json!({"points": [[0, 0], [100, 0], [0, 100]]}));
    assert_eq!(r["cut"], 0, "tween interior selects whole without cutting");
    assert!(!s.selection.has_id(outside_id), "shape outside triangle must not be selected");
    assert!(s.selection.has_id(crossing_id), "overlapping raw shape on tween interior stays selected whole");

    let r = run(&mut s, "raw.select_area", json!({"points": [[220, 220], [240, 220], [220, 240]]}));
    assert_eq!(r["cut"], 0);
    assert!(s.selection.has_id(enclosing_id), "filled shape enclosing the lasso polygon is selected whole");
}

#[test]
fn invalid_lasso_request_preserves_live_provisional_cut() {
    let mut s = rect_session();
    let whole_area = fill_area(&s);
    let tri = json!([[0, -10], [110, -10], [110, 90]]);
    let r = run(&mut s, "raw.select_area", json!({"points": tri}));
    assert!(r["cut"].as_u64().unwrap_or(0) > 0);
    let sel_before = s.selection.clone();
    let counts_before = count(&s);
    assert_ne!(counts_before, (1, 4), "cut split the raw rectangle");

    // Rejected requests must not heal the live cut or fall back to selecting the whole source shape.
    assert!(s.execute("raw.select_area", &json!({})).is_err());
    assert_eq!(s.selection, sel_before, "selected cut piece stays selected after invalid request");
    assert_eq!(count(&s), counts_before, "provisional cut stays live after invalid request");
    assert!(s.execute("raw.select_area", &json!({"points": [[0, 0], [1e30, 0], [0, 10]]})).is_err());
    assert_eq!(s.selection, sel_before);
    assert_eq!(count(&s), counts_before);

    // The preserved provisional cut still deletes only the selected piece and undoes back whole.
    run(&mut s, "edit.delete", json!({}));
    assert!(fill_area(&s) > 0.0 && fill_area(&s) < whole_area * 0.9, "only the cut piece was deleted");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(count(&s), (1, 4));

    // A valid replacement lasso still heals the previous cut first.
    run(&mut s, "raw.select_area", json!({"points": tri}));
    run(&mut s, "raw.select_area", json!({"points": [[-10, -10], [50, -10], [-10, 50]]}));
    run(&mut s, "edit.deselect", json!({}));
    assert_eq!(count(&s), (1, 4), "valid replacement healed the previous cut");
}

// ----- what a drag takes ------------------------------------------------------------------------------

#[test]
fn the_selection_tool_knows_corners_segments_and_fills() {
    let mut s = rect_session();
    let kind = |s: &mut Session, x: f32, y: f32| run(s, "raw.hit", json!({"x": x, "y": y, "slop": 3, "point_slop": 5}))["kind"].clone();
    assert_eq!(kind(&mut s, 101.0, 2.0), "point", "a corner");
    assert_eq!(kind(&mut s, 50.0, 1.0), "segment", "an edge");
    assert_eq!(kind(&mut s, 50.0, 40.0), "fill");
    assert_eq!(kind(&mut s, 500.0, 40.0), Value::Null);
    // Once selected, a drag moves it.
    run(&mut s, "element.pick", json!({"x": 50, "y": 40}));
    assert_eq!(kind(&mut s, 50.0, 40.0), "object");
    // An object is an object anywhere on it.
    run(&mut s, "draw.rect", json!({"x": 300, "y": 0, "w": 20, "h": 20, "object": true}));
    assert_eq!(kind(&mut s, 300.0, 0.0), "object");
}

#[test]
fn dragging_a_fill_moves_only_the_fill() {
    let mut s = rect_session();
    // The click-and-drag on a fill: it is selected alone, moved and dropped.
    run(&mut s, "element.pick", json!({"x": 50, "y": 40}));
    assert_eq!(s.selection.len(), 1);
    run(&mut s, "element.translate", json!({"dx": 0, "dy": 200}));
    run(&mut s, "draw.drop", json!({}));
    // The outline stayed where it was, now with nothing inside.
    let strokes: Vec<Vec2> = raw(&s).iter().filter(|e| !is_fill(e)).flat_map(|e| anchors(e)).collect();
    assert!(strokes.iter().all(|p| p.y <= 80.0 + 1e-3), "{strokes:?}");
    let fills: Vec<Vec2> = raw(&s).iter().filter(|e| is_fill(e)).flat_map(|e| anchors(e)).collect();
    assert!(fills.iter().all(|p| p.y >= 200.0 - 1e-3));
}

#[test]
fn raw_edits_never_panic_on_odd_input() {
    let mut s = rect_session();
    for (id, p) in [
        ("path.bend_segment", json!({"x": 50, "y": 0, "dx": 1e7, "dy": -1e7})),
        ("path.bend_segment", json!({"x": 50, "y": 0, "dx": 1, "dy": 1, "id": 999_999})),
        ("path.bend_segment", json!({"x": 50, "y": 0, "dx": 1, "dy": 1, "cmd": 99, "t": 0.5, "id": raw(&s)[1].id.0})),
        ("raw.move_point", json!({"x": 0, "y": 0, "to_x": 1e7, "to_y": 1e7})),
        ("raw.move_point", json!({"x": 0, "y": 0, "to_x": 1, "to_y": 1, "points": [[1, 2], [3]]})),
        ("raw.move_point", json!({"x": 0, "y": 0, "to_x": 1, "to_y": 1, "points": []})),
        ("raw.move_point", json!({"x": 0, "y": 0, "to_x": 1, "to_y": 1, "points": [[u64::MAX, u64::MAX]]})),
        ("raw.select_rect", json!({"x0": 0, "y0": 0, "x1": 0, "y1": 0})),
        ("raw.select_rect", json!({"x0": -1e7, "y0": -1e7, "x1": 1e7, "y1": 1e7})),
        ("raw.merge", json!({"ids": [u64::MAX]})),
    ] {
        let _ = s.execute(id, &p);
    }
    let _ = anicraft_render::render_frame(&s.doc, 0, 0.1);
    let _ = Affine::IDENTITY;
}

/// Per-frame cost of the Selection tool's drags on a busy raw drawing (run by hand:
/// `cargo test -p anicraft-engine raw_drag_timings -- --ignored --nocapture`).
#[test]
#[ignore]
fn raw_drag_timings() {
    let mut s = Session::new(anicraft_doc::Document::default());
    run(&mut s, "draw.object_drawing", json!({"on": false}));
    // 12 × 12 outlined squares, and lines across every row: 144 fills, ~1,000 stroke pieces.
    for i in 0..12 {
        for j in 0..12 {
            run(&mut s, "draw.rect", json!({"x": i * 50, "y": j * 50, "w": 40, "h": 40, "fill": "#ff0000", "stroke": "#000000"}));
        }
        run(&mut s, "draw.line", json!({"x0": -10, "y0": i * 50 + 20, "x1": 610, "y1": i * 50 + 20, "stroke": "#0000ff"}));
    }
    run(&mut s, "edit.deselect", json!({}));
    let n = s.visible_elements().len();
    let time = |s: &mut Session, label: &str, f: &dyn Fn(&mut Session)| {
        let t = std::time::Instant::now();
        let reps = 20;
        for _ in 0..reps {
            f(s);
        }
        eprintln!("{label}: {:.2} ms", t.elapsed().as_secs_f64() * 1000.0 / f64::from(reps));
    };
    eprintln!("{n} raw shapes");
    time(&mut s, "raw_grab (hover)", &|s| {
        let _ = s.raw_grab(Vec2::new(300.0, 300.0), 3.0, 6.0);
    });
    s.begin_gesture("Bend");
    time(&mut s, "bend frame (no merge)", &|s| {
        let _ = s.execute("path.bend_segment", &json!({"x": 320, "y": 300, "dx": 0, "dy": -0.5, "merge": false}));
    });
    s.end_gesture();
    let r = run(&mut s, "raw.move_point", json!({"x": 340, "y": 340, "to_x": 341, "to_y": 341, "snap": 10, "merge": false}));
    let points = r["points"].clone();
    time(&mut s, "point frame with snapping", &|s| {
        let _ = s.execute("raw.move_point", &json!({"x": 341, "y": 341, "to_x": 341, "to_y": 341, "snap": 10, "points": points, "merge": false}));
    });
    // Once: it replaces the shapes it merges.
    let ids: Vec<Value> = points.as_array().into_iter().flatten().map(|p| p[0].clone()).collect();
    let t = std::time::Instant::now();
    run(&mut s, "raw.merge", json!({"ids": ids}));
    eprintln!("merge at release: {:.2} ms", t.elapsed().as_secs_f64() * 1000.0);
    time(&mut s, "marquee cut and heal", &|s| {
        let _ = s.execute("raw.select_rect", &json!({"x0": 125, "y0": 125, "x1": 425, "y1": 425}));
        let _ = s.execute("edit.deselect", &json!({}));
    });
    run(&mut s, "raw.select_rect", json!({"x0": 0, "y0": 0, "x1": 45, "y1": 45}));
    time(&mut s, "selection move frame with snapping", &|s| {
        let _ = s.execute("element.translate", &json!({"dx": 0.5, "dy": 0, "snap": 10, "from": [10, 10]}));
    });
}

#[test]
fn commit_healing_keeps_returned_command_element_ids_valid() {
    let mut s = Session::new(anicraft_doc::Document::default());
    run(&mut s, "draw.object_drawing", json!({"on": false}));
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 100, "h": 80, "fill": "#cc3333", "stroke": null}));
    // Adjacent unrelated stroke touching the left edge must not be confused with the healed fill.
    run(&mut s, "draw.line", json!({"x0": 0, "y0": 0, "x1": 0, "y1": 80, "stroke": "#2244aa", "stroke_width": 2}));
    let cut = run(&mut s, "raw.select_rect", json!({"x0": 50, "y0": -10, "x1": 110, "y1": 90}));
    assert!(cut["cut"].as_u64().unwrap_or(0) >= 1);
    let res = run(&mut s, "draw.rect", json!({"x": 60, "y": 10, "w": 20, "h": 20, "fill": "#cc3333", "stroke": null}));
    let returned_id = res["element"].as_u64().expect("draw.rect returns element id");
    let elements: Vec<u64> = res["elements"].as_array().expect("draw.rect returns elements").iter().filter_map(|v| v.as_u64()).collect();
    assert!(!elements.is_empty() && elements.contains(&returned_id), "elements {elements:?} should contain {returned_id}");
    let present = raw(&s);
    let present_ids: Vec<u64> = present.iter().map(|e| e.id.0).collect();
    assert!(present_ids.contains(&returned_id), "returned element id {returned_id} must still exist in keyframe {present_ids:?}");
    let returned_el = present.iter().find(|e| e.id.0 == returned_id).unwrap();
    assert!(is_fill(returned_el), "returned id must refer to the healed red fill, not the touching stroke");
    for id in &elements {
        assert!(present_ids.contains(id), "returned elements entry {id} must exist in keyframe {present_ids:?}");
    }
    let sel_res = s.execute_command("element.select", &json!({"ids": [returned_id]}));
    assert!(sel_res.is_ok(), "element.select on returned id must succeed: {sel_res:?}");
    // Consumer check: single-step undo returns cleanly to the pre-draw state.
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(raw(&s).iter().filter(|e| is_fill(e)).count(), 1);
}

#[test]
fn deleting_adjacent_stroke_keeps_touching_neighbour_name() {
    let mut s = Session::new(anicraft_doc::Document::default());
    run(&mut s, "draw.object_drawing", json!({"on": false}));
    let rect_res = run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 100, "h": 80, "fill": "#3366cc", "stroke": null}));
    let rect_id = rect_res["element"].as_u64().unwrap();
    run(&mut s, "element.select", json!({"ids": [rect_id]}));
    run(&mut s, "element.rename", json!({"name": "HeroFill"}));
    let line_res = run(&mut s, "draw.line", json!({"x0": 100, "y0": 0, "x1": 100, "y1": 80, "stroke": "#000000", "stroke_width": 2}));
    let line_id = line_res["element"].as_u64().unwrap();
    run(&mut s, "element.select", json!({"ids": [line_id]}));
    run(&mut s, "edit.delete", json!({}));
    let names: Vec<String> = raw(&s).iter().map(|e| e.name.clone()).collect();
    assert!(names.iter().any(|n| n == "HeroFill"), "touching neighbour lost its name: {names:?}");

    // Negative control: two same-colour fills separated by a stroke fuse when the stroke is deleted,
    // so the combined piece does not misattribute one side's name.
    let mut s2 = Session::new(anicraft_doc::Document::default());
    run(&mut s2, "draw.object_drawing", json!({"on": false}));
    run(&mut s2, "draw.rect", json!({"x": 0, "y": 0, "w": 100, "h": 80, "fill": "#22aa44", "stroke": null}));
    run(&mut s2, "draw.line", json!({"x0": 50, "y0": 0, "x1": 50, "y1": 80, "stroke": "#000000", "stroke_width": 2}));
    let left_id = raw(&s2).iter().find(|e| is_fill(e)).unwrap().id.0;
    run(&mut s2, "element.select", json!({"ids": [left_id]}));
    run(&mut s2, "element.rename", json!({"name": "LeftGreen"}));
    let stroke_id = raw(&s2).iter().find(|e| !is_fill(e)).unwrap().id.0;
    run(&mut s2, "element.select", json!({"ids": [stroke_id]}));
    run(&mut s2, "edit.delete", json!({}));
    let fills: Vec<_> = raw(&s2).into_iter().filter(|e| is_fill(e)).collect();
    assert_eq!(fills.len(), 1, "same-colour halves should fuse into one fill");
    assert_eq!(fills[0].name, "", "fused fill must not inherit only one half's name");
}

#[test]
fn deleting_adjacent_stroke_keeps_unpainted_raw_neighbour() {
    let mut s = Session::new(anicraft_doc::Document::default());
    run(&mut s, "draw.object_drawing", json!({"on": false}));
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 100, "h": 80, "fill": "#3366cc", "stroke": null}));
    let line_res = run(&mut s, "draw.line", json!({"x0": 100, "y0": 0, "x1": 100, "y1": 80, "stroke": "#000000", "stroke_width": 2}));
    let line_id = line_res["element"].as_u64().unwrap();
    let rect_id = raw(&s).iter().find(|e| is_fill(e)).expect("fill exists after line draw").id.0;
    run(&mut s, "element.select", json!({"ids": [rect_id]}));
    run(&mut s, "element.set_fill", json!({"color": null}));
    assert!(raw(&s).iter().any(|e| e.id.0 == rect_id), "unpainted shape exists right before stroke delete");
    run(&mut s, "element.select", json!({"ids": [line_id]}));
    run(&mut s, "edit.delete", json!({}));
    let present_ids: Vec<u64> = raw(&s).iter().map(|e| e.id.0).collect();
    assert!(present_ids.contains(&rect_id), "unpainted shape {rect_id} was deleted: {present_ids:?}");
    // Consumer check: toggling Fill back on restores the remembered colour from PaintMemory by ID.
    run(&mut s, "element.select", json!({"ids": [rect_id]}));
    run(&mut s, "element.set_fill", json!({"on": true}));
    let restored = raw(&s).into_iter().find(|e| e.id.0 == rect_id).expect("shape still present after re-enabling fill");
    assert!(is_fill(&restored), "PaintMemory should restore fill on preserved element id {rect_id}");
}

#[test]
fn commit_healing_does_not_remap_to_touching_different_color_fill() {
    let mut s = Session::new(anicraft_doc::Document::default());
    run(&mut s, "draw.object_drawing", json!({"on": false}));
    // Blue fill below, red fill above, touching along y = 80.
    run(&mut s, "draw.rect", json!({"x": 0, "y": 80, "w": 100, "h": 40, "fill": "#2244aa", "stroke": null}));
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 100, "h": 80, "fill": "#cc3333", "stroke": null}));
    // Provisional marquee cut over the left half of both fills.
    let cut = run(&mut s, "raw.select_rect", json!({"x0": -10, "y0": -10, "x1": 50, "y1": 130}));
    assert!(cut["cut"].as_u64().unwrap_or(0) >= 1);
    // Draw a red rect inside the left red half; commit healing remerges the right halves.
    let res = run(&mut s, "draw.rect", json!({"x": 10, "y": 10, "w": 20, "h": 20, "fill": "#cc3333", "stroke": null}));
    let returned_id = res["element"].as_u64().expect("draw.rect returns element id");
    let elements: Vec<u64> = res["elements"].as_array().expect("draw.rect returns elements").iter().filter_map(|v| v.as_u64()).collect();
    let present = raw(&s);
    let red = anicraft_doc::Paint::Solid(anicraft_doc::Rgba::parse_hex("#cc3333").unwrap());
    let returned_el = present.iter().find(|e| e.id.0 == returned_id).expect("returned element exists");
    let returned_fill = match &returned_el.kind {
        ElementKind::Shape(sh) => sh.fill.clone(),
        _ => None,
    };
    assert_eq!(returned_fill, Some(red), "returned element {returned_id} must be the healed red fill");
    assert_eq!(elements, vec![returned_id], "elements must not include the touching blue fill");
    assert!(s.execute_command("element.select", &json!({"ids": [returned_id]})).is_ok());
}

#[test]
fn commit_healing_keeps_exact_id_across_stroke_separated_same_color_fills() {
    for (cut_y0, cut_y1, draw_x, draw_y, expect_cx) in [
        (-10.0, 40.0, 110.0, 10.0, 150.0),
        (40.0, 90.0, 110.0, 50.0, 150.0),
        (-10.0, 40.0, 10.0, 10.0, 50.0),
    ] {
        let mut s = Session::new(anicraft_doc::Document::default());
        run(&mut s, "draw.object_drawing", json!({"on": false}));
        // Two same-colour fills separated vertically at x = 100 by a dividing black stroke.
        run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 200, "h": 80, "fill": "#cc3333", "stroke": null}));
        run(&mut s, "draw.line", json!({"x0": 100, "y0": 0, "x1": 100, "y1": 80, "stroke": "#000000", "stroke_width": 2}));
        let cut = run(&mut s, "raw.select_rect", json!({"x0": -10, "y0": cut_y0, "x1": 210, "y1": cut_y1}));
        assert!(cut["cut"].as_u64().unwrap_or(0) >= 1);
        let res = run(&mut s, "draw.rect", json!({"x": draw_x, "y": draw_y, "w": 20, "h": 20, "fill": "#cc3333", "stroke": null}));
        let returned_id = res["element"].as_u64().expect("draw.rect returns element id");
        let elements: Vec<u64> = res["elements"].as_array().expect("draw.rect returns elements").iter().filter_map(|v| v.as_u64()).collect();
        let present = raw(&s);
        let returned_el = present.iter().find(|e| e.id.0 == returned_id).expect("returned element exists");
        assert!(is_fill(returned_el), "returned element must be a fill");
        let cx = match &returned_el.kind {
            ElementKind::Shape(sh) => sh.path.bounds().transformed(&returned_el.transform).center().x,
            other => panic!("expected raw shape, got {other:?}"),
        };
        assert!((cx - expect_cx).abs() < 2.0, "returned element {returned_id} center x={cx} should be near {expect_cx} (not across the dividing stroke)");
        assert_eq!(elements, vec![returned_id], "elements {elements:?} must not include the fill across the dividing stroke");
        assert!(s.execute_command("element.select", &json!({"ids": [returned_id]})).is_ok());
    }
}

#[test]
fn break_apart_fill_and_named_stroke_over_occluded_stroke_keeps_name() {
    let mut s = Session::new(anicraft_doc::Document::default());
    run(&mut s, "draw.object_drawing", json!({"on": false}));
    run(&mut s, "draw.line", json!({"x0": 0, "y0": 40, "x1": 100, "y1": 40, "stroke": "#000000", "stroke_width": 2}));
    run(&mut s, "draw.object_drawing", json!({"on": true}));
    let f = run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 100, "h": 80, "fill": "#cc3333", "stroke": null}));
    let s2 = run(&mut s, "draw.line", json!({"x0": 0, "y0": 40, "x1": 100, "y1": 40, "stroke": "#000000", "stroke_width": 2}));
    let f_id = f["element"].as_u64().unwrap();
    let s2_id = s2["element"].as_u64().unwrap();
    run(&mut s, "element.select", json!({"ids": [s2_id]}));
    run(&mut s, "element.rename", json!({"name": "TopLine"}));
    run(&mut s, "element.select", json!({"ids": [f_id, s2_id]}));
    run(&mut s, "modify.break_apart", json!({}));
    let stroke_names: Vec<String> = raw(&s).iter().filter(|e| !is_fill(e)).map(|e| e.name.clone()).collect();
    assert_eq!(stroke_names, vec!["TopLine".to_string()]);
}
