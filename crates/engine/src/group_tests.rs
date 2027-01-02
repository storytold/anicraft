//! Groups and Combine Objects (ADR 0073).

use crate::Session;
use crate::cmds_group::even_odd_area;
use anicraft_doc::{Element, ElementId, ElementKind};
use anicraft_geom::{Affine, Vec2};
use serde_json::{Value, json};
use std::sync::Arc;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn id_of(v: &Value, key: &str) -> ElementId {
    ElementId(v[key].as_u64().unwrap_or_else(|| panic!("no {key} in {v}")))
}

fn top(s: &Session) -> Vec<Arc<Element>> {
    s.visible_elements()
}

/// Every drawn item's transform, path and fill, in order: what the movie shows, exactly.
fn picture(s: &Session) -> Vec<([u32; 6], usize, String)> {
    let dl = anicraft_doc::evaluate_scene(&s.doc, s.scene, s.frame);
    dl.items.iter().map(|i| (i.transform.m.map(f32::to_bits), i.path.cmds.len(), format!("{:?}{:?}{:?}", i.fill, i.stroke, i.color))).collect()
}

/// Three objects: a rotated, scaled red square, a blue oval and a green star; Object Drawing on.
fn three() -> (Session, [ElementId; 3]) {
    let mut s = Session::new(anicraft_doc::Document::default());
    let a = run(&mut s, "draw.rect", json!({"x": 10, "y": 20, "w": 100, "h": 60, "fill": "#ff0000", "stroke": "#000000"}));
    let a = id_of(&a, "element");
    run(&mut s, "element.set_transform", json!({"rotation": 33.0, "sx": 1.3, "sy": 0.7}));
    let b = id_of(&run(&mut s, "draw.ellipse", json!({"x": 140, "y": 50, "w": 80, "h": 50, "fill": "#0000ff"})), "element");
    let c = id_of(&run(&mut s, "draw.star", json!({"cx": 300, "cy": 200, "outer": 40, "fill": "#00ff00"})), "element");
    (s, [a, b, c])
}

#[test]
fn a_groups_registration_is_the_centre_of_what_was_grouped() {
    let (mut s, ids) = three();
    let before = picture(&s);
    run(&mut s, "element.select", json!({"ids": ids.map(|i| i.0)}));
    let center = s.selection_bounds().center();
    run(&mut s, "modify.group", json!({}));
    let at = top(&s)[0].transform.translation();
    assert!(at.distance(center) < 0.5, "registration {at:?}, centre of the artwork {center:?}");
    assert!(at.x > 1.0 && at.y > 1.0, "not the corner of the stage: {at:?}");
    assert_eq!(picture(&s), before, "grouping changes nothing drawn");
    run(&mut s, "modify.ungroup", json!({}));
    assert_eq!(picture(&s), before, "ungrouping changes nothing drawn");
}

#[test]
fn group_and_ungroup_keep_every_members_place_exactly() {
    let (mut s, ids) = three();
    let before = picture(&s);
    run(&mut s, "element.select", json!({"ids": ids.map(|i| i.0)}));
    let v = run(&mut s, "modify.group", json!({}));
    let g = id_of(&v, "group");
    assert_eq!(v["members"], json!(3));
    assert_eq!(top(&s).len(), 1, "one group on the layer");
    assert_eq!(s.selection.id_list(), vec![g.0]);
    assert_eq!(picture(&s), before, "grouping changes nothing drawn");
    // Picking anything in it picks the group.
    assert_eq!(s.hit_test(Vec2::new(300.0, 200.0), 1.0).map(|x| x.1), Some(g));
    // One undo step.
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(top(&s).len(), 3);
    run(&mut s, "edit.redo", json!({}));
    // Moved and scaled as one, then ungrouped: each member is where the group showed it, bit for bit.
    run(&mut s, "modify.transform", json!({"a": 1.5, "b": 0.2, "c": -0.1, "d": 0.8, "e": 12.5, "f": -7.25}));
    let moved = picture(&s);
    let v = run(&mut s, "modify.ungroup", json!({}));
    assert_eq!(v["members"], json!(3));
    assert_eq!(picture(&s), moved, "ungrouping changes nothing drawn");
    let back: Vec<ElementId> = top(&s).iter().map(|e| e.id).collect();
    assert_eq!(back, ids.to_vec(), "members keep their ids and order");
    assert_eq!(s.selection.id_list().len(), 3);
}

#[test]
fn groups_nest_and_take_the_topmost_members_place() {
    let (mut s, [a, b, c]) = three();
    let before = picture(&s);
    run(&mut s, "element.select", json!({"ids": [a.0, b.0]}));
    let g1 = id_of(&run(&mut s, "modify.group", json!({})), "group");
    // The group stands where its topmost member stood: under the star.
    assert_eq!(top(&s).iter().map(|e| e.id).collect::<Vec<_>>(), vec![g1, c]);
    run(&mut s, "element.select", json!({"ids": [g1.0, c.0]}));
    let g2 = id_of(&run(&mut s, "modify.group", json!({})), "group");
    assert_eq!(picture(&s), before);
    assert_eq!(crate::cmds_group::group_depth(&top(&s)[0]), 2);
    // Break Apart on a group ungroups it, one level.
    run(&mut s, "element.select", json!({"ids": [g2.0]}));
    run(&mut s, "modify.break_apart", json!({}));
    assert_eq!(top(&s).len(), 2);
    assert_eq!(picture(&s), before);
    // Ungroup a group that holds nothing selected says so.
    run(&mut s, "edit.deselect", json!({}));
    assert!(s.execute("modify.ungroup", &json!({})).is_err());
}

#[test]
fn a_group_opens_in_place_and_edits_there_with_every_tool() {
    let (mut s, ids) = three();
    run(&mut s, "element.select", json!({"ids": ids.map(|i| i.0)}));
    let g = id_of(&run(&mut s, "modify.group", json!({})), "group");
    let reg = top(&s)[0].transform.translation();
    run(&mut s, "modify.transform", json!({"a": 1, "b": 0, "c": 0, "d": 1, "e": 100, "f": 50}));
    // The translation is applied on top of the registration, which is the artwork's centre.
    let placed = reg + Vec2::new(100.0, 50.0);
    let steps = s.history_len();
    let v = run(&mut s, "symbol.edit", json!({"id": g.0}));
    assert_eq!(v["editing"][0]["group"], json!(g.0), "{v}");
    assert!(s.editing_group() && s.editing_symbol().is_none());
    assert_eq!(s.history_len(), steps, "opening is not an edit");
    let view = s.edit_view().unwrap_or_else(|| panic!("open"));
    assert!(view.in_place && view.origin.distance(placed) < 1e-3, "{view:?} registration {reg:?}");
    // Inside: the members, in the group's space.
    assert_eq!(top(&s).len(), 3);
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 10, "h": 10, "fill": "#123456"}));
    assert_eq!(top(&s).len(), 4);
    // A group is one layer and one frame.
    assert!(s.execute("layer.new", &json!({})).is_err());
    assert!(s.execute("timeline.insert_keyframe", &json!({})).is_err());
    let _ = s.execute("timeline.goto", &json!({"frame": 5}));
    assert_eq!(s.frame, 0, "the playhead stays on the group's frame");
    // The stage shows the edit where the group stands, the rest dimmed.
    let pic = s.stage_picture();
    assert!(pic.front.is_some());
    run(&mut s, "symbol.exit", json!({}));
    assert_eq!(s.selection.id_list(), vec![g.0], "the group is selected again");
    let members = top(&s)[0].kind.group_members();
    assert_eq!(members.len(), 4);
    let new = members.last().cloned().unwrap_or_else(|| panic!("member"));
    // The 10×10 rect was drawn at the group's local origin, so its own centre is 5 px from the registration.
    let world = top(&s)[0].transform.mul(&new.transform).translation();
    let want = placed + Vec2::new(5.0, 5.0);
    assert!(world.distance(want) < 1e-3, "new rect at {world:?}, want {want:?}");
    assert!(matches!(new.kind, ElementKind::Shape(_)));
    // Undo goes back inside, where the change was made.
    run(&mut s, "edit.undo", json!({}));
    assert!(s.editing_group());
    assert_eq!(top(&s).len(), 3);
    // An ungroup undone from inside closes the group when it goes.
    run(&mut s, "symbol.exit", json!({}));
    run(&mut s, "modify.ungroup", json!({}));
    assert!(s.editing.is_empty());
}

#[test]
fn raw_shapes_in_a_group_merge_only_with_each_other() {
    let mut s = Session::new(anicraft_doc::Document::default());
    run(&mut s, "draw.object_drawing", json!({"on": false}));
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 100, "h": 100, "fill": "#ff0000", "stroke": null}));
    run(&mut s, "edit.select_all", json!({}));
    let g = id_of(&run(&mut s, "modify.group", json!({})), "group");
    // A raw square drawn over it leaves the grouped square whole.
    run(&mut s, "draw.rect", json!({"x": 50, "y": 50, "w": 100, "h": 100, "fill": "#0000ff", "stroke": null}));
    let group = top(&s).into_iter().find(|e| e.id == g).unwrap_or_else(|| panic!("group"));
    let m = group.kind.group_members();
    assert_eq!(m.len(), 1);
    let ElementKind::Shape(sh) = &m[0].kind else { panic!("shape") };
    assert!((even_odd_area(&sh.path, &m[0].transform) - 10_000.0).abs() < 1.0);
    // The group sits above the raw drawing, as objects do. Inside, the square occupies local
    // −50..50 (its registration is the centre). A raw square from local (0, −50) covers stage
    // 50..150, 0..100 and joins it.
    run(&mut s, "symbol.edit", json!({"id": g.0}));
    run(&mut s, "draw.rect", json!({"x": 0, "y": -50, "w": 100, "h": 100, "fill": "#ff0000", "stroke": null}));
    let fills = top(&s);
    assert_eq!(fills.len(), 1, "one red fill: the two squares joined");
    run(&mut s, "symbol.exit", json!({}));
    // Ungrouped, the red fill merges with the blue square it now stands in.
    run(&mut s, "modify.ungroup", json!({}));
    let raw = top(&s);
    assert!(raw.iter().all(|e| matches!(&e.kind, ElementKind::Shape(sh) if sh.merge)), "all raw");
    let red: f64 = raw.iter().filter_map(|e| match &e.kind {
        ElementKind::Shape(sh) if sh.fill == Some(anicraft_doc::Paint::Solid(anicraft_doc::Rgba::hex(0xff0000))) => Some(even_odd_area(&sh.path, &e.transform)),
        _ => None,
    }).sum();
    // Red (150 × 100) on top of blue: all of it shows.
    assert!((red - 15_000.0).abs() < 2.0, "{red}");
}

#[test]
fn copies_of_a_group_ungroup_with_their_own_ids() {
    let (mut s, ids) = three();
    run(&mut s, "element.select", json!({"ids": ids.map(|i| i.0)}));
    run(&mut s, "modify.group", json!({}));
    run(&mut s, "edit.duplicate", json!({"dx": 10, "dy": 10}));
    run(&mut s, "edit.select_all", json!({}));
    run(&mut s, "modify.ungroup", json!({}));
    let all: Vec<u64> = top(&s).iter().map(|e| e.id.0).collect();
    let mut unique = all.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!((all.len(), unique.len()), (6, 6), "{all:?}");
}

#[test]
fn groups_save_and_open_and_older_files_have_none() {
    let (mut s, ids) = three();
    let plain = crate::format::to_json(&s.doc).unwrap_or_default();
    assert!(!plain.contains("Group"), "nothing new in files without groups");
    run(&mut s, "element.select", json!({"ids": [ids[0].0, ids[1].0]}));
    run(&mut s, "modify.group", json!({}));
    run(&mut s, "element.select", json!({"ids": [ids[2].0]}));
    let text = crate::format::to_json(&s.doc).unwrap_or_default();
    let back = crate::format::from_json(&text).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(back, s.doc);
    // Ids inside groups count: what a loaded document makes next is new.
    let mut d = back.clone();
    let next = d.alloc_id();
    assert!(next > ids.iter().map(|i| i.0).max().unwrap_or(0));
}

#[test]
fn symbols_inside_groups_count_as_used_and_go_with_their_symbol() {
    let mut s = Session::new(anicraft_doc::Document::default());
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 50, "h": 50, "fill": "#ff0000"}));
    let sym = run(&mut s, "modify.convert_to_symbol", json!({"name": "Box"}))["symbol"].as_u64().unwrap_or(0);
    run(&mut s, "draw.rect", json!({"x": 100, "y": 0, "w": 50, "h": 50, "fill": "#00ff00"}));
    run(&mut s, "edit.select_all", json!({}));
    run(&mut s, "modify.group", json!({}));
    assert!(s.doc.unused_items().is_empty(), "the instance inside the group uses it");
    assert_eq!(s.doc.library_uses().len(), 1);
    // Deleting the symbol takes its instance out of the group, and keeps the rest.
    run(&mut s, "library.delete", json!({"items": [{"symbol": sym}], "confirm": true}));
    let g = top(&s);
    assert_eq!(g.len(), 1);
    assert_eq!(g[0].kind.group_members().len(), 1);
}

/// Two 100 × 100 squares, overlapping by 50 × 50, as drawing objects; the second on top.
fn squares(s: &mut Session) {
    run(s, "draw.rect", json!({"x": 0, "y": 0, "w": 100, "h": 100, "fill": "#ff0000", "stroke": null}));
    run(s, "draw.rect", json!({"x": 50, "y": 50, "w": 100, "h": 100, "fill": "#0000ff", "stroke": null}));
    run(s, "edit.select_all", json!({}));
}

fn areas(s: &Session) -> Vec<f64> {
    top(s)
        .iter()
        .map(|e| match &e.kind {
            ElementKind::Shape(sh) => even_odd_area(&sh.path, &e.transform),
            ElementKind::Group { .. } => e.kind.group_members().iter().filter_map(|m| match &m.kind {
                ElementKind::Shape(sh) if sh.fill.is_some() => Some(even_odd_area(&sh.path, &e.transform.mul(&m.transform))),
                _ => None,
            }).sum(),
            _ => 0.0,
        })
        .collect()
}

#[test]
fn combine_objects_areas_are_exact() {
    let near = |a: &[f64], b: &[f64]| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.5);
    // Union of two colours: a group of the merged pieces, whose area is the union's.
    let mut s = Session::new(anicraft_doc::Document::default());
    squares(&mut s);
    let v = run(&mut s, "modify.combine", json!({"op": "union"}));
    assert_eq!(v["created"].as_array().map(Vec::len), Some(1));
    assert!(matches!(top(&s)[0].kind, ElementKind::Group { .. }));
    assert!(near(&areas(&s), &[17_500.0]), "{:?}", areas(&s));
    // Two squares, 0..100 and 50..150: the group's registration is the centre of that union.
    let at = top(&s)[0].transform.translation();
    assert!(at.distance(Vec2::new(75.0, 75.0)) < 1.0, "combine group registration {at:?}");
    // Intersect: the overlap, in the top's colour.
    let mut s = Session::new(anicraft_doc::Document::default());
    squares(&mut s);
    run(&mut s, "modify.intersect", json!({}));
    assert!(near(&areas(&s), &[2_500.0]), "{:?}", areas(&s));
    assert!(matches!(&top(&s)[0].kind, ElementKind::Shape(sh) if sh.fill == Some(anicraft_doc::Paint::Solid(anicraft_doc::Rgba::hex(0x0000ff))) && !sh.merge));
    // Punch: the bottom square less the top one, which goes.
    let mut s = Session::new(anicraft_doc::Document::default());
    squares(&mut s);
    run(&mut s, "modify.punch", json!({}));
    assert!(near(&areas(&s), &[7_500.0]), "{:?}", areas(&s));
    // Crop: the bottom square inside the top one.
    let mut s = Session::new(anicraft_doc::Document::default());
    squares(&mut s);
    run(&mut s, "modify.crop", json!({}));
    assert!(near(&areas(&s), &[2_500.0]), "{:?}", areas(&s));
    assert!(matches!(&top(&s)[0].kind, ElementKind::Shape(sh) if sh.fill == Some(anicraft_doc::Paint::Solid(anicraft_doc::Rgba::hex(0xff0000)))));
    // Union of one colour: one drawing object.
    let mut s = Session::new(anicraft_doc::Document::default());
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 100, "h": 100, "fill": "#ff0000", "stroke": null}));
    run(&mut s, "draw.rect", json!({"x": 50, "y": 50, "w": 100, "h": 100, "fill": "#ff0000", "stroke": null}));
    run(&mut s, "edit.select_all", json!({}));
    run(&mut s, "modify.union", json!({}));
    assert!(matches!(&top(&s)[0].kind, ElementKind::Shape(sh) if !sh.merge), "one object");
    assert!(near(&areas(&s), &[17_500.0]), "{:?}", areas(&s));
    // A hole punched in the middle: a ring, 100² − 40².
    let mut s = Session::new(anicraft_doc::Document::default());
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 100, "h": 100, "fill": "#ff0000", "stroke": null}));
    run(&mut s, "draw.rect", json!({"x": 30, "y": 30, "w": 40, "h": 40, "fill": "#0000ff", "stroke": null}));
    run(&mut s, "edit.select_all", json!({}));
    run(&mut s, "modify.punch", json!({}));
    assert!(near(&areas(&s), &[8_400.0]), "{:?}", areas(&s));
    // A circle cropped by a square through its centre: a quarter of π r² (cubic arcs: 0.03 %).
    let mut s = Session::new(anicraft_doc::Document::default());
    run(&mut s, "draw.ellipse", json!({"x": -100, "y": -100, "w": 200, "h": 200, "fill": "#ff0000", "stroke": null}));
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 200, "h": 200, "fill": "#0000ff", "stroke": null}));
    run(&mut s, "edit.select_all", json!({}));
    run(&mut s, "modify.crop", json!({}));
    let a = areas(&s);
    let quarter = std::f64::consts::PI * 100.0 * 100.0 / 4.0;
    assert!(a.len() == 1 && (a[0] - quarter).abs() < quarter * 0.001, "{a:?} vs {quarter}");
}

#[test]
fn combine_refuses_what_it_cannot_combine() {
    let mut s = Session::new(anicraft_doc::Document::default());
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 100, "h": 100, "fill": "#ff0000"}));
    run(&mut s, "edit.select_all", json!({}));
    assert!(s.execute("modify.union", &json!({})).is_err(), "one shape");
    run(&mut s, "draw.rect", json!({"x": 300, "y": 0, "w": 100, "h": 100, "fill": "#ff0000"}));
    run(&mut s, "edit.select_all", json!({}));
    assert!(s.execute("modify.intersect", &json!({})).is_err(), "apart: nothing in common");
    assert!(s.execute("modify.combine", &json!({"op": "xor"})).is_err());
    // The document is as it was after a refusal.
    assert_eq!(top(&s).len(), 2);
    // A line can't punch (it has no area).
    run(&mut s, "draw.line", json!({"x0": 0, "y0": 50, "x1": 400, "y1": 50, "stroke": "#000000"}));
    run(&mut s, "edit.select_all", json!({}));
    assert!(s.execute("modify.punch", &json!({})).is_err());
}

#[test]
fn create_object_turns_one_raw_shape_into_a_drawing_object_and_undoes() {
    let mut s = Session::new(anicraft_doc::Document::default());
    run(&mut s, "draw.object_drawing", json!({"on": false}));
    run(&mut s, "draw.rect", json!({"x": 20, "y": 30, "w": 100, "h": 60, "fill": "#ff0000", "stroke": null}));
    run(&mut s, "edit.select_all", json!({}));
    assert!(matches!(&top(&s)[0].kind, ElementKind::Shape(sh) if sh.merge), "starts as raw");
    let before_bounds = s.selection_bounds();
    let before_pic = picture(&s);
    let v = run(&mut s, "modify.create_object", json!({}));
    let created: Vec<u64> = v["created"].as_array().into_iter().flatten().filter_map(Value::as_u64).collect();
    assert_eq!(created.len(), 1, "{v}");
    let els = top(&s);
    assert_eq!(els.len(), 1);
    assert!(matches!(&els[0].kind, ElementKind::Shape(sh) if !sh.merge), "became a drawing object");
    assert_eq!(s.selection.id_list(), created, "new drawing object stays selected");
    let after_bounds = s.selection_bounds();
    assert!(after_bounds.min.distance(before_bounds.min) < 1e-3 && after_bounds.max.distance(before_bounds.max) < 1e-3, "bounds {after_bounds:?} vs {before_bounds:?}");
    assert_eq!(picture(&s), before_pic, "look unchanged");
    // Undo restores the raw shape.
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(top(&s).len(), 1);
    assert!(matches!(&top(&s)[0].kind, ElementKind::Shape(sh) if sh.merge), "undo restores raw");
    // Partial raw selection cut out by a marquee becomes a drawing object, and undo heals the cut.
    run(&mut s, "raw.select_rect", json!({"x0": 70, "y0": 0, "x1": 150, "y1": 120}));
    let total_before: f64 = areas(&s).into_iter().sum();
    let v = run(&mut s, "modify.create_object", json!({}));
    let cut_id = v["created"][0].as_u64().unwrap_or(0);
    assert_eq!(s.selection.id_list(), vec![cut_id]);
    let els = top(&s);
    assert_eq!(els.len(), 2);
    assert!(els.iter().any(|e| e.id.0 == cut_id && matches!(&e.kind, ElementKind::Shape(sh) if !sh.merge)), "marquee part became drawing object");
    assert!(els.iter().any(|e| e.id.0 != cut_id && matches!(&e.kind, ElementKind::Shape(sh) if sh.merge)), "rest stays raw");
    let total_after: f64 = areas(&s).into_iter().sum();
    assert!((total_after - total_before).abs() < 1.0, "{total_after} vs {total_before}");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(top(&s).len(), 1, "undo heals the marquee cut in one step");
    assert!(matches!(&top(&s)[0].kind, ElementKind::Shape(sh) if sh.merge));
}

#[test]
fn create_object_combines_two_separate_raw_shapes() {
    // Two separate raw shapes of the same fill become one drawing object.
    let mut s = Session::new(anicraft_doc::Document::default());
    run(&mut s, "draw.object_drawing", json!({"on": false}));
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 60, "h": 60, "fill": "#ff0000", "stroke": null}));
    run(&mut s, "draw.rect", json!({"x": 120, "y": 0, "w": 60, "h": 60, "fill": "#ff0000", "stroke": null}));
    run(&mut s, "edit.select_all", json!({}));
    assert_eq!(top(&s).len(), 2);
    let before_bounds = s.selection_bounds();
    let before_area: f64 = areas(&s).into_iter().sum();
    let v = run(&mut s, "modify.create_object", json!({}));
    let created: Vec<u64> = v["created"].as_array().into_iter().flatten().filter_map(Value::as_u64).collect();
    assert_eq!(created.len(), 1, "{v}");
    let els = top(&s);
    assert_eq!(els.len(), 1);
    assert!(matches!(&els[0].kind, ElementKind::Shape(sh) if !sh.merge), "one drawing object");
    assert_eq!(s.selection.id_list(), created);
    let after_bounds = s.selection_bounds();
    assert!(after_bounds.min.distance(before_bounds.min) < 1e-3 && after_bounds.max.distance(before_bounds.max) < 1e-3);
    assert!((areas(&s).into_iter().sum::<f64>() - before_area).abs() < 1.0);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(top(&s).len(), 2);
    // Two separate raw shapes of different fills become a group per Union's rule.
    let mut s = Session::new(anicraft_doc::Document::default());
    run(&mut s, "draw.object_drawing", json!({"on": false}));
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 60, "h": 60, "fill": "#ff0000", "stroke": null}));
    run(&mut s, "draw.rect", json!({"x": 120, "y": 0, "w": 60, "h": 60, "fill": "#0000ff", "stroke": null}));
    run(&mut s, "edit.select_all", json!({}));
    let before_area: f64 = areas(&s).into_iter().sum();
    let v = run(&mut s, "modify.create_object", json!({}));
    let created: Vec<u64> = v["created"].as_array().into_iter().flatten().filter_map(Value::as_u64).collect();
    assert_eq!(created.len(), 1, "{v}");
    assert_eq!(top(&s).len(), 1);
    assert!(matches!(top(&s)[0].kind, ElementKind::Group { .. }), "multi-colour union becomes a group");
    assert_eq!(s.selection.id_list(), created);
    assert!((areas(&s).into_iter().sum::<f64>() - before_area).abs() < 1.0);
}

#[test]
fn create_object_refuses_drawing_objects_and_non_shapes() {
    let mut s = Session::new(anicraft_doc::Document::default());
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 80, "h": 80, "fill": "#ff0000", "object": true}));
    run(&mut s, "edit.select_all", json!({}));
    let before = s.doc.clone();
    assert!(matches!(s.execute("modify.create_object", &json!({})), Err(crate::EngineError::State(_))), "only a drawing object selected");
    assert_eq!(s.doc, before, "document unchanged on refusal");
    // A symbol in the selection is refused like Combine Objects.
    run(&mut s, "modify.convert_to_symbol", json!({"name": "Sym"}));
    run(&mut s, "draw.rect", json!({"x": 100, "y": 0, "w": 50, "h": 50, "fill": "#00ff00", "object": false}));
    run(&mut s, "edit.select_all", json!({}));
    let before = s.doc.clone();
    assert!(matches!(s.execute("modify.create_object", &json!({})), Err(crate::EngineError::State(_))), "symbol in selection");
    assert_eq!(s.doc, before, "document unchanged on symbol refusal");
}

#[test]
fn combine_and_create_object_refuse_groups_past_max_depth() {
    let mut s = Session::new(anicraft_doc::Document::default());
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 40, "h": 40, "fill": "#ff0000", "stroke": null}));
    for _ in 0..anicraft_doc::MAX_GROUP_DEPTH {
        run(&mut s, "edit.select_all", json!({}));
        let g = id_of(&run(&mut s, "modify.group", json!({})), "group");
        run(&mut s, "symbol.edit", json!({"id": g.0}));
    }
    assert_eq!(crate::cmds_group::open_groups(&s), anicraft_doc::MAX_GROUP_DEPTH);
    // Two disjoint raw shapes with different fills would produce a group at depth MAX_GROUP_DEPTH + 1.
    run(&mut s, "edit.select_all", json!({}));
    run(&mut s, "edit.delete", json!({}));
    run(&mut s, "draw.object_drawing", json!({"on": false}));
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 40, "h": 40, "fill": "#ff0000", "stroke": null}));
    run(&mut s, "draw.rect", json!({"x": 80, "y": 0, "w": 40, "h": 40, "fill": "#0000ff", "stroke": null}));
    run(&mut s, "edit.select_all", json!({}));
    let before = s.doc.clone();
    for cmd in ["modify.create_object", "modify.union"] {
        assert!(matches!(s.execute(cmd, &json!({})), Err(crate::EngineError::State(ref m)) if m.contains("groups nest at most")), "{cmd} should refuse past max depth");
        assert_eq!(s.doc, before, "{cmd} leaves document unchanged on refusal");
    }
    // Punch and Crop on a stroked shape (fill + stroke produces a group) must also refuse.
    run(&mut s, "edit.select_all", json!({}));
    run(&mut s, "edit.delete", json!({}));
    run(&mut s, "draw.object_drawing", json!({"on": true}));
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 100, "h": 100, "fill": "#ff0000", "stroke": "#000000"}));
    run(&mut s, "draw.rect", json!({"x": 50, "y": 50, "w": 100, "h": 100, "fill": "#0000ff", "stroke": null}));
    run(&mut s, "edit.select_all", json!({}));
    let before = s.doc.clone();
    for cmd in ["modify.punch", "modify.crop"] {
        assert!(matches!(s.execute(cmd, &json!({})), Err(crate::EngineError::State(ref m)) if m.contains("groups nest at most")), "{cmd} should refuse past max depth");
        assert_eq!(s.doc, before, "{cmd} leaves document unchanged on refusal");
    }
    // Results that stay a single drawing object (not a group) remain allowed at MAX_GROUP_DEPTH.
    run(&mut s, "edit.select_all", json!({}));
    run(&mut s, "edit.delete", json!({}));
    run(&mut s, "draw.object_drawing", json!({"on": false}));
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 40, "h": 40, "fill": "#ff0000", "stroke": null}));
    run(&mut s, "draw.rect", json!({"x": 80, "y": 0, "w": 40, "h": 40, "fill": "#ff0000", "stroke": null}));
    run(&mut s, "edit.select_all", json!({}));
    run(&mut s, "modify.create_object", json!({}));
    assert_eq!(top(&s).len(), 1);
    assert!(matches!(&top(&s)[0].kind, ElementKind::Shape(sh) if !sh.merge), "same-fill create_object produces a drawing object");
    // Single-shape Create Object also stays allowed at MAX_GROUP_DEPTH.
    run(&mut s, "draw.rect", json!({"x": 200, "y": 0, "w": 40, "h": 40, "fill": "#00ff00", "stroke": null}));
    let raw_id = top(&s).iter().find(|e| matches!(&e.kind, ElementKind::Shape(sh) if sh.merge)).map(|e| e.id).unwrap_or_else(|| panic!("raw"));
    run(&mut s, "element.select", json!({"ids": [raw_id.0]}));
    run(&mut s, "modify.create_object", json!({}));
    assert!(top(&s).iter().all(|e| matches!(&e.kind, ElementKind::Shape(sh) if !sh.merge)), "single raw shape became a drawing object");
}

#[test]
fn create_object_refuses_warped_bitmap_fill_but_allows_warped_solid_fill() {
    // Mixed selection with a raw shape and a warped bitmap-fill drawing object: refused,
    // leaving the document, selection and undo history untouched.
    let mut s = Session::new(anicraft_doc::Document::default());
    let bm = anicraft_doc::BitmapId(s.doc.alloc_id());
    let mut rgba = Vec::with_capacity(40 * 20 * 4);
    for y in 0..20u32 {
        for x in 0..40u32 {
            rgba.extend_from_slice(&[(x * 6) as u8, (y * 12) as u8, 128, 255]);
        }
    }
    let png = anicraft_render::encode_png(40, 20, &rgba).unwrap_or_else(|e| panic!("encode_png: {e}"));
    s.doc.bitmaps.push(Arc::new(anicraft_doc::Bitmap::from_png(bm, "ramp.png", png).unwrap_or_else(|| panic!("bitmap"))));
    let bmp = id_of(&run(&mut s, "library.place", json!({"bitmap": bm.0, "x": 300, "y": 230})), "element");
    run(&mut s, "warp.pin_add", json!({"element": bmp.0, "x": 285, "y": 230}));
    let pin = run(&mut s, "warp.pin_add", json!({"element": bmp.0, "x": 315, "y": 230}))["pin"].as_u64().unwrap_or_else(|| panic!("pin"));
    run(&mut s, "warp.pin_move", json!({"element": bmp.0, "pin": pin, "x": 315, "y": 270}));
    assert!(
        top(&s).iter().any(|e| e.id == bmp && matches!(&e.kind, ElementKind::Shape(sh) if !sh.merge && sh.warp.is_some() && matches!(sh.fill, Some(anicraft_doc::Paint::Bitmap { .. })))),
        "placed bitmap must be a warped bitmap-fill drawing object"
    );
    run(&mut s, "draw.rect", json!({"x": 20, "y": 20, "w": 60, "h": 60, "fill": "#ff0000", "stroke": null, "object": false}));
    run(&mut s, "edit.select_all", json!({}));
    let before_doc = s.doc.clone();
    let before_sel = s.selection.id_list();
    let before_hist = s.history_len();
    assert!(
        matches!(s.execute("modify.create_object", &json!({})), Err(crate::EngineError::State(ref m)) if m.contains("warped bitmap")),
        "warped bitmap fill in mixed selection must be refused"
    );
    assert_eq!(s.doc, before_doc, "document unchanged on warped bitmap refusal");
    assert_eq!(s.selection.id_list(), before_sel, "selection unchanged on warped bitmap refusal");
    assert_eq!(s.history_len(), before_hist, "no undo step recorded on warped bitmap refusal");

    // Mixed selection with a raw shape and a warped solid-fill drawing object: still converts,
    // preserving the bent outline.
    let mut s = Session::new(anicraft_doc::Document::default());
    let solid = id_of(&run(&mut s, "draw.rect", json!({"x": 100, "y": 100, "w": 200, "h": 80, "fill": "#3080ff", "stroke": null, "object": true})), "element");
    run(&mut s, "warp.pin_add", json!({"element": solid.0, "x": 110, "y": 140}));
    let pin = run(&mut s, "warp.pin_add", json!({"element": solid.0, "x": 290, "y": 140}))["pin"].as_u64().unwrap_or_else(|| panic!("pin"));
    run(&mut s, "warp.pin_move", json!({"element": solid.0, "pin": pin, "x": 290, "y": 200}));
    let bent_bounds = top(&s)[0].bounds(&s.doc);
    assert!(bent_bounds.max.y > 180.0, "solid drawing object was bent downward: {bent_bounds:?}");
    run(&mut s, "draw.rect", json!({"x": 10, "y": 10, "w": 50, "h": 50, "fill": "#3080ff", "stroke": null, "object": false}));
    run(&mut s, "edit.select_all", json!({}));
    let before_area: f64 = areas(&s).into_iter().sum();
    let v = run(&mut s, "modify.create_object", json!({}));
    let created: Vec<u64> = v["created"].as_array().into_iter().flatten().filter_map(Value::as_u64).collect();
    assert_eq!(created.len(), 1, "{v}");
    let els = top(&s);
    assert_eq!(els.len(), 1);
    assert!(matches!(&els[0].kind, ElementKind::Shape(sh) if !sh.merge), "warped solid + raw same fill becomes a drawing object");
    assert_eq!(s.selection.id_list(), created);
    assert!(els[0].bounds(&s.doc).max.y >= bent_bounds.max.y - 1.0, "bent outline kept after Create Object");
    let after_area: f64 = areas(&s).into_iter().sum();
    assert!((after_area - before_area).abs() < 1.0, "combined area preserved: {after_area} vs {before_area}");
}

#[test]
fn ctrl_drag_pulls_a_sharp_corner_out_of_a_line() {
    // What the Selection tool's Ctrl-drag runs (issue #200): a point where the edge was grabbed,
    // then that point moved, in one gesture.
    let mut s = Session::new(anicraft_doc::Document::default());
    run(&mut s, "draw.object_drawing", json!({"on": false}));
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 100, "h": 100, "fill": "#ff0000", "stroke": "#000000"}));
    run(&mut s, "edit.deselect", json!({}));
    s.begin_gesture("Pull Corner");
    let v = run(&mut s, "raw.add_point", json!({"x": 50, "y": 0.4, "slop": 3}));
    let (x, y) = (v["x"].as_f64().unwrap_or(-1.0), v["y"].as_f64().unwrap_or(-1.0));
    assert!((x - 50.0).abs() < 0.5 && y.abs() < 1e-3, "{v}");
    run(&mut s, "raw.move_point", json!({"x": x, "y": y, "to_x": 50, "to_y": -40, "merge": false}));
    let ids: Vec<u64> = top(&s).iter().map(|e| e.id.0).collect();
    run(&mut s, "raw.merge", json!({"ids": ids}));
    s.end_gesture();
    // The fill gained a triangle 100 wide and 40 high: straight sides meeting at a sharp point.
    let fill = top(&s).into_iter().find(|e| matches!(&e.kind, ElementKind::Shape(sh) if sh.fill.is_some())).unwrap_or_else(|| panic!("fill"));
    let ElementKind::Shape(sh) = &fill.kind else { panic!("shape") };
    assert!((even_odd_area(&sh.path, &fill.transform) - 12_000.0).abs() < 0.5);
    assert!(sh.path.cmds.iter().all(|c| !matches!(c, anicraft_geom::PathCmd::CubicTo(..) | anicraft_geom::PathCmd::QuadTo(..))), "straight lines, no curve: {:?}", sh.path.cmds);
    assert!(s.history_len() >= 2);
    run(&mut s, "edit.undo", json!({}));
    let fill = top(&s).into_iter().find(|e| matches!(&e.kind, ElementKind::Shape(sh) if sh.fill.is_some())).unwrap_or_else(|| panic!("fill"));
    let ElementKind::Shape(sh) = &fill.kind else { panic!("shape") };
    assert!((even_odd_area(&sh.path, &fill.transform) - 10_000.0).abs() < 0.5, "one undo step");
}

#[test]
fn alt_drag_copies_leave_the_original_whole() {
    // What the Selection tool's Alt-drag runs: a copy in place, moved, dropped into the drawing.
    let mut s = Session::new(anicraft_doc::Document::default());
    run(&mut s, "draw.object_drawing", json!({"on": false}));
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 100, "h": 100, "fill": "#ff0000", "stroke": null}));
    run(&mut s, "element.pick", json!({"x": 50, "y": 50}));
    s.begin_gesture("Copy");
    run(&mut s, "edit.duplicate", json!({"dx": 0, "dy": 0}));
    run(&mut s, "element.translate", json!({"dx": 200, "dy": 0}));
    run(&mut s, "draw.drop", json!({}));
    s.end_gesture();
    let a: Vec<f64> = areas(&s);
    assert!(a.len() == 2 && a.iter().all(|x| (x - 10_000.0).abs() < 0.5), "{a:?}");
}

#[test]
fn groups_draw_their_colour_effect_and_fade_as_one() {
    let (mut s, ids) = three();
    run(&mut s, "element.select", json!({"ids": ids.map(|i| i.0)}));
    run(&mut s, "modify.group", json!({}));
    run(&mut s, "element.set_alpha", json!({"alpha": 0.5}));
    let dl = s.display_list();
    assert_eq!(dl.groups.len(), 1, "a translucent group composites as one");
    assert!(dl.items.iter().all(|i| i.group == Some(0)));
    assert!((dl.effective_alpha(&dl.items[0]) - 0.5).abs() < 1e-6);
    // Placement composes: a member's item is the group's transform times its own.
    let g = top(&s)[0].clone();
    let m = g.kind.group_members()[0].clone();
    let want = Affine::IDENTITY.mul(&g.transform).mul(&m.transform);
    assert_eq!(dl.items[0].transform.m, want.m);
}

/// Gives the first Library symbol a frame per width, each a box that wide.
fn boxes(s: &mut Session, widths: &[f32]) {
    let sym = Arc::make_mut(&mut s.doc.library[0]);
    let l = Arc::make_mut(&mut sym.timeline.layers[0]);
    let el = l.keyframes[0].elements[0].clone();
    l.keyframes = (0..).zip(widths).map(|(i, &w)| {
        let mut el = (*el).clone();
        let ElementKind::Shape(sh) = &mut el.kind else { panic!("shape") };
        sh.path = Arc::new(anicraft_geom::Path::rect(0.0, 0.0, w, 20.0));
        let mut k = anicraft_doc::Keyframe::new(i, 1);
        k.elements = vec![Arc::new(el)];
        Arc::new(k)
    }).collect();
}

/// What the player shows: where each drawn item is across the stage, and its path.
fn played(s: &Session, st: &anicraft_doc::player::PlayerState) -> Vec<(f32, Arc<anicraft_geom::Path>)> {
    anicraft_doc::evaluate_player(&s.doc, st).items.iter().map(|i| (i.transform.m[4], i.path.clone())).collect()
}

/// #1090: the player knows an instance by its ids, so a copied group needs its own inside too.
#[test]
fn a_button_in_a_group_reacts_without_its_copies() {
    use anicraft_doc::player::{Event, NoScripts, start, step};
    for how in ["duplicate", "paste", "paste frames", "break apart", "break apart to layers"] {
        let mut s = Session::default();
        run(&mut s, "draw.rect", json!({"x": 100, "y": 100, "w": 20, "h": 20, "stroke": null}));
        run(&mut s, "modify.convert_to_symbol", json!({"name": "Button", "kind": "button"}));
        // Wider under the pointer.
        boxes(&mut s, &[20.0, 40.0]);
        // (In a group in a group.)
        run(&mut s, "modify.group", json!({}));
        run(&mut s, "modify.group", json!({}));
        let right = json!({"dx": 300, "dy": 0});
        match how {
            "duplicate" => {
                run(&mut s, "edit.duplicate", right);
            }
            "paste" => {
                run(&mut s, "edit.copy", json!({}));
                run(&mut s, "edit.paste_in_place", json!({}));
                run(&mut s, "element.translate", right);
            }
            "paste frames" => {
                run(&mut s, "timeline.copy_frames", json!({"frame": 0}));
                let layer = run(&mut s, "layer.new", json!({}))["layer"].clone();
                run(&mut s, "timeline.paste_frames", json!({"layer": layer, "frame": 0}));
                run(&mut s, "timeline.remove_frame", json!({"layer": layer, "frame": 1}));
                let pasted = s.elements_on(s.layer)[0].id.0;
                run(&mut s, "element.select", json!({"ids": [pasted]}));
                run(&mut s, "element.translate", right);
            }
            // Two instances of a symbol that holds the group.
            _ => {
                run(&mut s, "modify.convert_to_symbol", json!({"name": "Panel"}));
                run(&mut s, "edit.duplicate", right);
                if how == "break apart" {
                    run(&mut s, "edit.select_all", json!({}));
                    run(&mut s, "modify.break_apart", json!({}));
                } else {
                    let layer = s.layer;
                    for id in s.elements_on(layer).iter().map(|e| e.id.0).collect::<Vec<_>>() {
                        s.layer = layer;
                        run(&mut s, "element.select", json!({"ids": [id]}));
                        run(&mut s, "modify.break_apart_to_layers", json!({}));
                    }
                }
            }
        }
        let up = start(&s.doc, &mut NoScripts);
        let over = step(&s.doc, &up.state, &[Event::Move(Vec2::new(110.0, 110.0))], &mut NoScripts);
        let (up, over) = (played(&s, &up.state), played(&s, &over.state));
        assert_eq!((up.len(), over.len()), (2, 2), "{how}");
        let changed: Vec<f32> = up.iter().zip(&over).filter(|(a, b)| a != b).map(|(a, _)| a.0).collect();
        assert_eq!(changed, [110.0], "{how}: only the button under the pointer changes");
    }
}

/// How `clip_on_two_keyframes` holds its clip.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Held {
    Bare,
    Grouped,
    /// In one group on the first keyframe and in another on the second.
    Regrouped,
    /// In a group on the second keyframe only.
    GroupedLater,
    /// In a group in a group.
    Nested,
}

/// A movie clip on keyframes at frames 0 and 2 of 4.
fn clip_on_two_keyframes(held: Held) -> Session {
    let mut s = Session::default();
    run(&mut s, "draw.rect", json!({"x": 100, "y": 100, "w": 20, "h": 20, "stroke": null}));
    run(&mut s, "modify.convert_to_symbol", json!({"name": "Clip", "kind": "movie_clip"}));
    boxes(&mut s, &[10.0, 20.0, 30.0, 40.0]);
    if matches!(held, Held::Grouped | Held::Regrouped | Held::Nested) {
        run(&mut s, "modify.group", json!({}));
    }
    if held == Held::Nested {
        run(&mut s, "modify.group", json!({}));
    }
    run(&mut s, "timeline.insert_frame", json!({"frame": 0, "count": 3}));
    run(&mut s, "timeline.insert_keyframe", json!({"frame": 2}));
    if matches!(held, Held::Regrouped | Held::GroupedLater) {
        run(&mut s, "timeline.goto", json!({"frame": 2}));
        run(&mut s, "edit.select_all", json!({}));
        if held == Held::Regrouped {
            run(&mut s, "modify.ungroup", json!({}));
        }
        run(&mut s, "modify.group", json!({}));
    }
    s
}

/// The ids on `layer`'s keyframe at `frame`, those inside its groups too.
fn ids_at(s: &Session, layer: anicraft_doc::LayerId, frame: u32) -> Vec<ElementId> {
    fn within(e: &Element) -> Vec<ElementId> {
        std::iter::once(e.id).chain(e.kind.group_members().iter().flat_map(|m| within(m))).collect()
    }
    let k = s.timeline().layer(layer).and_then(|l| l.keyframe_at(frame)).unwrap_or_else(|| panic!("no keyframe"));
    k.elements.iter().flat_map(|e| within(e)).collect()
}

fn all_differ(ids: &[ElementId]) -> bool {
    ids.iter().collect::<std::collections::HashSet<_>>().len() == ids.len()
}

#[test]
fn a_clip_plays_on_across_the_keyframes_it_was_pasted_with() {
    use anicraft_doc::player::{NoScripts, start, step};
    // The last copies on one frame, and pastes onto every keyframe.
    for how in ["timeline.copy_frames", "frames.copy", "edit.copy"] {
        for held in [Held::Grouped, Held::Regrouped, Held::GroupedLater, Held::Nested, Held::Bare] {
            let mut s = clip_on_two_keyframes(held);
            run(&mut s, "timeline.goto", json!({"frame": 0}));
            run(&mut s, "edit.select_all", json!({}));
            run(&mut s, how, json!({"frame": 0, "count": 4, "first": 0, "last": 3}));
            if how == "timeline.copy_frames" {
                let layer = run(&mut s, "layer.new", json!({}))["layer"].clone();
                run(&mut s, "timeline.paste_frames", json!({"layer": layer, "frame": 0}));
            } else {
                run(&mut s, "frames.paste", json!({"first": 0, "last": 3}));
            }
            let mut now = start(&s.doc, &mut NoScripts);
            for frame in 0..4 {
                let shown = played(&s, &now.state);
                assert!(shown.len() == 2 && shown[0] == shown[1], "{how}, {held:?}, frame {frame}: the pasted clip is where the original is");
                now = step(&s.doc, &now.state, &[], &mut NoScripts);
            }
        }
    }
}

/// How wide the one clip on the stage is on each of the 4 frames: 10, 20, 30, 40 if it plays on.
fn widths(s: &Session) -> Vec<f32> {
    use anicraft_doc::player::{NoScripts, start, step};
    let mut now = start(&s.doc, &mut NoScripts);
    let mut out = Vec::new();
    for _ in 0..4 {
        out.extend(played(s, &now.state).iter().map(|(_, path)| path.bounds().width()));
        now = step(&s.doc, &now.state, &[], &mut NoScripts);
    }
    out
}

#[test]
fn a_clip_plays_on_when_its_symbol_is_broken_apart_to_layers() {
    for held in [Held::Grouped, Held::Regrouped, Held::GroupedLater, Held::Nested, Held::Bare] {
        let mut s = clip_on_two_keyframes(held);
        run(&mut s, "timeline.goto", json!({"frame": 0}));
        run(&mut s, "modify.layers_to_symbol", json!({}));
        run(&mut s, "edit.select_all", json!({}));
        run(&mut s, "modify.break_apart_to_layers", json!({}));
        assert_eq!(widths(&s), [10.0, 20.0, 30.0, 40.0], "{held:?}");
    }
}

/// Break Apart takes a group apart without copying it, so what its own groups hold keeps its ids
/// and plays on into the next keyframe.
#[test]
fn a_clip_in_a_nested_group_plays_on_when_the_outer_group_is_broken_apart() {
    let mut s = clip_on_two_keyframes(Held::Grouped);
    for f in [0, 2] {
        run(&mut s, "timeline.goto", json!({"frame": f}));
        run(&mut s, "edit.select_all", json!({}));
        run(&mut s, "modify.group", json!({}));
    }
    run(&mut s, "timeline.goto", json!({"frame": 0}));
    run(&mut s, "edit.select_all", json!({}));
    run(&mut s, "modify.break_apart", json!({}));
    assert_eq!(widths(&s), [10.0, 20.0, 30.0, 40.0]);
}

/// Keyframes that don't line up: one of the copies shares its new keyframe with other artwork,
/// and the clip is still one clip on both.
#[test]
fn a_clip_stays_one_clip_when_other_artwork_lands_beside_it() {
    let mut s = clip_on_two_keyframes(Held::Grouped);
    let from = s.layer;
    // Frame 0: other artwork alone. Frames 1 and 2: the clip.
    run(&mut s, "timeline.insert_keyframe", json!({"frame": 1}));
    run(&mut s, "timeline.goto", json!({"frame": 0}));
    run(&mut s, "edit.select_all", json!({}));
    run(&mut s, "edit.delete", json!({}));
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 9, "h": 9, "object": true}));
    assert_eq!(ids_at(&s, from, 1), ids_at(&s, from, 2));
    run(&mut s, "frames.copy", json!({"first": 0, "last": 3}));
    run(&mut s, "layer.new", json!({}));
    run(&mut s, "timeline.insert_keyframe", json!({"frame": 2}));
    run(&mut s, "frames.paste", json!({"first": 0, "last": 3}));
    let (first, second) = (ids_at(&s, s.layer, 0), ids_at(&s, s.layer, 2));
    assert_eq!((first.len(), second.len()), (3, 2));
    assert_eq!(first[1..], second[..], "the same group and clip on both");
}

/// A clip copied from two keyframes, pasted where one keyframe covers both frames, is two clips.
#[test]
fn copies_pasted_onto_one_keyframe_share_no_ids() {
    for (held, each) in [(Held::Grouped, 2), (Held::Regrouped, 2), (Held::Nested, 3), (Held::Bare, 1)] {
        let mut s = clip_on_two_keyframes(held);
        run(&mut s, "frames.copy", json!({"first": 0, "last": 3}));
        run(&mut s, "layer.new", json!({}));
        run(&mut s, "frames.paste", json!({"first": 0, "last": 3}));
        let ids = ids_at(&s, s.layer, 0);
        assert!(ids.len() == 2 * each && all_differ(&ids), "{held:?}: {ids:?}");
    }
}

/// Files saved before #1090 hold groups with the same ids inside. Copied together they come out
/// apart, and each stays itself on every keyframe.
#[test]
fn groups_saved_with_the_same_ids_inside_are_copied_apart() {
    for how in ["edit.duplicate", "edit.copy", "timeline.copy_frames", "frames.copy"] {
        let mut s = clip_on_two_keyframes(Held::Grouped);
        let layer = s.layer;
        for f in [0, 2] {
            s.frame = f;
            let els = &mut s.editable_keyframe().unwrap_or_else(|e| panic!("{e}")).elements;
            let mut twin = (*els[0]).clone();
            twin.id = ElementId(900);
            // In front on the first keyframe, behind on the second.
            els.insert(if f == 0 { 1 } else { 0 }, Arc::new(twin));
        }
        assert!(!all_differ(&ids_at(&s, layer, 2)));
        run(&mut s, "edit.select_all", json!({}));
        if how == "edit.duplicate" {
            run(&mut s, "modify.group", json!({}));
        }
        run(&mut s, how, json!({"frame": 0, "count": 4, "first": 0, "last": 3}));
        let copies = |s: &Session, f| ids_at(s, layer, f).split_off(if how == "timeline.copy_frames" { 0 } else { 4 });
        match how {
            "edit.duplicate" => {
                run(&mut s, "modify.ungroup", json!({}));
                let ids = ids_at(&s, layer, 2);
                assert!(ids.len() == 9 && all_differ(&ids[5..]), "{how}: {ids:?}");
            }
            "edit.copy" => {
                run(&mut s, "edit.paste_in_place", json!({}));
                let ids = copies(&s, 2);
                assert!(ids.len() == 4 && all_differ(&ids), "{how}: {ids:?}");
            }
            _ => {
                run(&mut s, if how == "frames.copy" { "frames.paste" } else { "timeline.paste_frames" }, json!({"first": 0, "last": 3, "layer": layer.0, "frame": 0}));
                let (first, second) = (copies(&s, 0), copies(&s, 2));
                assert!(first.len() == 4 && all_differ(&first), "{how}: {first:?}");
                assert_eq!([&first[2..], &first[..2]].concat(), second, "{how}: each group and its clip, now the other way round");
            }
        }
    }
}

/// The second group only comes in on the later keyframe, behind the first or on a layer above. It
/// is copied before the first there, and must not take over its clip.
#[test]
fn a_group_that_comes_in_later_does_not_take_over_a_clip() {
    for above in [false, true] {
        for how in ["timeline.copy_frames", "frames.copy"] {
            let mut s = clip_on_two_keyframes(Held::Grouped);
            let one = s.layer;
            let mut twin = (*s.elements_on(one)[0]).clone();
            twin.id = ElementId(900);
            if above {
                run(&mut s, "layer.new", json!({}));
                run(&mut s, "timeline.insert_keyframe", json!({"frame": 2}));
            }
            let two = s.layer;
            s.frame = 2;
            s.editable_keyframe().unwrap_or_else(|e| panic!("{e}")).elements.insert(0, Arc::new(twin));
            let layers = if above { vec![two.0, one.0] } else { vec![one.0] };
            run(&mut s, how, json!({"frame": 0, "count": 4, "first": 0, "last": 3, "layers": layers}));
            run(&mut s, if how == "frames.copy" { "frames.paste" } else { "timeline.paste_frames" }, json!({"first": 0, "last": 3, "layer": two.0, "frame": 0}));
            let from = |f| if how == "frames.copy" { ids_at(&s, one, f).len() / 2 } else { 0 };
            let (first, second) = (ids_at(&s, one, 0).split_off(from(0)), ids_at(&s, one, 2).split_off(from(2)));
            assert!(second.ends_with(&first), "{how}, above {above}: {first:?}, then {second:?}");
            assert!(all_differ(&second));
            if above {
                let other = ids_at(&s, two, 2);
                assert!(other.iter().rev().take(2).all(|id| !second.contains(id)), "{how}: {other:?} beside {second:?}");
            }
        }
    }
}

/// The same inside a group: one of its groups only comes in on the later keyframe.
#[test]
fn a_nested_group_that_comes_in_later_does_not_take_over_a_clip() {
    for how in ["timeline.copy_frames", "frames.copy"] {
        for at in [0, 1] {
            let mut s = clip_on_two_keyframes(Held::Nested);
            s.frame = 2;
            let outer = Arc::make_mut(&mut s.editable_keyframe().unwrap_or_else(|e| panic!("{e}")).elements[0]);
            let ElementKind::Group { members } = &mut outer.kind else { panic!("group") };
            let inside = &mut Arc::make_mut(&mut Arc::make_mut(&mut members.layers[0]).keyframes[0]).elements;
            let mut twin = (*inside[0]).clone();
            twin.id = ElementId(900);
            inside.insert(at, Arc::new(twin));
            run(&mut s, how, json!({"frame": 0, "count": 4, "first": 0, "last": 3}));
            let layer = run(&mut s, "layer.new", json!({}))["layer"].clone();
            run(&mut s, "timeline.insert_keyframe", json!({"frame": 2}));
            run(&mut s, if how == "frames.copy" { "frames.paste" } else { "timeline.paste_frames" }, json!({"first": 0, "last": 3, "layer": layer, "frame": 0}));
            let (first, mut second) = (ids_at(&s, s.layer, 0), ids_at(&s, s.layer, 2));
            assert!(second.len() == 5 && all_differ(&second), "{how}: {second:?}");
            // Without the newcomer and its clip.
            second.drain(if at == 0 { 1..3 } else { 3..5 });
            assert_eq!(first, second, "{how}, newcomer at {at}");
        }
    }
}

/// The same on another layer inside the group, below the first or above it.
#[test]
fn a_clip_on_another_layer_of_a_group_does_not_take_over_a_clip() {
    for how in ["timeline.copy_frames", "frames.copy"] {
        for at in [0, 1] {
            let mut s = clip_on_two_keyframes(Held::Grouped);
            s.frame = 2;
            let group = Arc::make_mut(&mut s.editable_keyframe().unwrap_or_else(|e| panic!("{e}")).elements[0]);
            let ElementKind::Group { members } = &mut group.kind else { panic!("group") };
            let mut other = (*members.layers[0]).clone();
            other.id = anicraft_doc::LayerId(900);
            members.layers.insert(at, Arc::new(other));
            run(&mut s, how, json!({"frame": 0, "count": 4, "first": 0, "last": 3}));
            let layer = run(&mut s, "layer.new", json!({}))["layer"].clone();
            run(&mut s, "timeline.insert_keyframe", json!({"frame": 2}));
            run(&mut s, if how == "frames.copy" { "frames.paste" } else { "timeline.paste_frames" }, json!({"first": 0, "last": 3, "layer": layer, "frame": 0}));
            let (first, mut second) = (ids_at(&s, s.layer, 0), ids_at(&s, s.layer, 2));
            assert!(second.len() == 3 && all_differ(&second), "{how}: {second:?}");
            // Without the newcomer: the layer below comes first.
            second.remove(if at == 0 { 2 } else { 1 });
            assert_eq!(first, second, "{how}, new layer at {at}");
        }
    }
}

/// Alt-dragging frames copies them with their ids, so a clip can be on two layers at once. Copied
/// together, the clip below still plays on, and the one above is another.
#[test]
fn a_clip_plays_on_below_an_alt_dragged_copy_of_it() {
    for how in ["timeline.copy_frames", "frames.copy"] {
        for held in [Held::Grouped, Held::Regrouped, Held::GroupedLater, Held::Nested, Held::Bare] {
            for by in [1, 3] {
                let mut s = clip_on_two_keyframes(held);
                let below = s.layer;
                let above = anicraft_doc::LayerId(run(&mut s, "layer.new", json!({}))["layer"].as_u64().unwrap_or_default());
                // The first keyframe also on the layer above, for one frame.
                run(&mut s, "timeline.move_spans", json!({"layer": below.0, "from": 0, "by": by, "layer_by": -1, "copy": true}));
                run(&mut s, "timeline.remove_frame", json!({"layer": above.0, "frame": by + 1}));
                assert_eq!(ids_at(&s, above, by), ids_at(&s, below, 0));
                run(&mut s, how, json!({"frame": 0, "count": 4, "first": 0, "last": 3, "layers": [above.0, below.0]}));
                run(&mut s, if how == "frames.copy" { "frames.paste" } else { "timeline.paste_frames" }, json!({"first": 0, "last": 3, "layer": above.0, "frame": 0}));
                let clip = |layer, f| ids_at(&s, layer, f).pop();
                assert_eq!(clip(below, 0), clip(below, 2), "{how}, {held:?}, by {by}: the same clip on both keyframes");
                assert_ne!(clip(above, by), clip(below, by), "{how}, {held:?}, by {by}: another clip above");
            }
        }
    }
}

/// The same with a long span: what starts under it, after a shorter one is over, is on together
/// with it.
#[test]
fn a_clip_is_copied_apart_from_one_that_started_long_before() {
    let mut s = Session::default();
    let bare = s.layer;
    run(&mut s, "layer.new", json!({}));
    let short = s.layer;
    run(&mut s, "layer.new", json!({}));
    let long = s.layer;
    run(&mut s, "draw.rect", json!({"x": 100, "y": 100, "w": 20, "h": 20, "stroke": null}));
    run(&mut s, "modify.convert_to_symbol", json!({"name": "Clip", "kind": "movie_clip"}));
    run(&mut s, "modify.group", json!({}));
    for (by, layer_by) in [(3, 1), (6, 2)] {
        run(&mut s, "timeline.move_spans", json!({"layer": long.0, "from": 0, "by": by, "layer_by": layer_by, "copy": true}));
    }
    run(&mut s, "timeline.insert_frame", json!({"layer": long.0, "frame": 0, "count": 9}));
    s.layer = bare;
    run(&mut s, "timeline.goto", json!({"frame": 6}));
    let group = ids_at(&s, bare, 6)[0].0;
    run(&mut s, "element.select", json!({"ids": [group]}));
    run(&mut s, "modify.ungroup", json!({}));
    assert_eq!(ids_at(&s, long, 6)[1..], ids_at(&s, bare, 6));
    run(&mut s, "timeline.copy_frames", json!({"frame": 0, "count": 10, "layers": [long.0, short.0, bare.0]}));
    run(&mut s, "timeline.paste_frames", json!({"layer": long.0, "frame": 0}));
    let ids = [ids_at(&s, long, 6), ids_at(&s, bare, 6)].concat();
    assert!(ids.len() == 3 && all_differ(&ids), "{ids:?}");
}

#[test]
fn stretches_of_frames_are_joined() {
    let mut on = crate::cmds_group::Frames::default();
    for frames in [0..10, 2..3, 12..14, 10..12, 20..21] {
        on.add(&frames);
    }
    assert_eq!(on.stretches().collect::<Vec<_>>(), [0..14, 20..21]);
    assert!(on.meet(&(4..5)) && !on.meet(&(14..20)), "after a short stretch inside a long one");
}

/// The same on two layers, where the second group starts while the first is showing.
#[test]
fn groups_with_the_same_ids_inside_are_copied_apart_across_layers() {
    for how in ["timeline.copy_frames", "frames.copy"] {
        let mut s = clip_on_two_keyframes(Held::Grouped);
        let one = s.layer;
        let mut twin = (*s.elements_on(one)[0]).clone();
        twin.id = ElementId(900);
        run(&mut s, "layer.new", json!({}));
        let two = s.layer;
        run(&mut s, "timeline.insert_keyframe", json!({"frame": 1}));
        s.frame = 1;
        s.editable_keyframe().unwrap_or_else(|e| panic!("{e}")).elements.push(Arc::new(twin));
        run(&mut s, how, json!({"frame": 0, "count": 4, "first": 0, "last": 3, "layers": [two.0, one.0]}));
        run(&mut s, if how == "frames.copy" { "frames.paste" } else { "timeline.paste_frames" }, json!({"first": 0, "last": 3, "layer": two.0, "frame": 0}));
        let skip = if how == "frames.copy" { 2 } else { 0 };
        for f in 1..4 {
            let ids = [ids_at(&s, one, f).split_off(skip), ids_at(&s, two, f).split_off(skip)].concat();
            assert!(ids.len() == 4 && all_differ(&ids), "{how}, frame {f}: {ids:?}");
        }
    }
}

/// A motion tween moves the object it names, so it follows that object's new id.
#[test]
fn a_copied_motion_tween_names_the_copied_object() {
    for how in ["paste frames", "break apart to layers"] {
        let mut s = Session::default();
        run(&mut s, "draw.rect", json!({"x": 100, "y": 100, "w": 20, "h": 20, "stroke": null}));
        run(&mut s, "modify.convert_to_symbol", json!({"name": "Clip", "kind": "movie_clip"}));
        run(&mut s, "timeline.insert_frame", json!({"frame": 0, "count": 3}));
        run(&mut s, "timeline.create_motion_tween", json!({"frame": 0}));
        let from = s.layer;
        if how == "paste frames" {
            run(&mut s, "timeline.copy_frames", json!({"frame": 0, "count": 4}));
            let layer = run(&mut s, "layer.new", json!({}))["layer"].clone();
            run(&mut s, "timeline.paste_frames", json!({"layer": layer, "frame": 0}));
        } else {
            run(&mut s, "modify.layers_to_symbol", json!({}));
            run(&mut s, "edit.select_all", json!({}));
            run(&mut s, "modify.break_apart_to_layers", json!({}));
        }
        let tweens: Vec<_> = s.timeline().layers.iter().filter(|l| l.id != from).flat_map(|l| &l.keyframes).filter_map(|k| k.motion.as_ref().map(|m| (m.target, k.elements[0].id))).collect();
        assert!(tweens.len() == 1 && tweens[0].0 == tweens[0].1, "{how}: {tweens:?}");
    }
}
