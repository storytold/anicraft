//! Which layers' artwork snaps (#947, View › Snapping): this layer, all visible layers (the
//! default) or visible unlocked layers, through the commands.

use crate::{Session, ViewAids};
use anicraft_doc::{ElementKind, LayerId};
use anicraft_geom::{Path, Vec2};
use serde_json::{Value, json};
use std::sync::Arc;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

const SCOPES: [&str; 3] = ["layer", "visible", "unlocked"];

/// An upright line at x = `x`, from y = -100 to 100, on the active layer.
fn target_line(s: &mut Session, x: f32) {
    run(s, "draw.line", json!({"x0": x, "y0": -100, "x1": x, "y1": 100, "stroke": "#0000ff"}));
}

/// The layer "Art" with a symbol instance (0, 0)–(20, 20) and a loose raw line ending at
/// (50, 200), which are what the tests move.
fn art() -> (Session, LayerId, u64) {
    let mut s = Session::default();
    let art = s.layer;
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 20, "h": 20, "fill": "#ff0000", "stroke": null}));
    run(&mut s, "modify.convert_to_symbol", json!({"name": "Box", "kind": "graphic"}));
    let instance = s.selection.id_list()[0];
    run(&mut s, "draw.line", json!({"x0": 0, "y0": 200, "x1": 50, "y1": 200, "stroke": "#000000", "object": false}));
    run(&mut s, "edit.deselect", json!({}));
    (s, art, instance)
}

fn new_layer(s: &mut Session) -> u64 {
    run(s, "layer.new", json!({}))["layer"].as_u64().unwrap()
}

/// `art()` with a target line at x = 100 that is `kind`: on the same layer, or on another one.
fn scene(kind: &str) -> (Session, u64) {
    let (mut s, art, instance) = art();
    if kind == "same" {
        target_line(&mut s, 100.0);
    } else {
        let other = new_layer(&mut s);
        target_line(&mut s, 100.0);
        match kind {
            "visible" => {}
            "locked" => {
                run(&mut s, "layer.toggle_lock", json!({"layer": other, "on": true}));
            }
            "hidden" => {
                run(&mut s, "layer.toggle_visible", json!({"layer": other, "on": false}));
            }
            "guide" => {
                run(&mut s, "layer.set_type", json!({"layer": other, "type": "guide"}));
            }
            "folder hidden" | "folder locked" => {
                let folder = run(&mut s, "layer.new_folder", json!({"wrap": true}))["layer"].as_u64().unwrap();
                if kind == "folder hidden" {
                    run(&mut s, "layer.toggle_visible", json!({"layer": folder, "on": false}));
                } else {
                    run(&mut s, "layer.toggle_lock", json!({"layer": folder, "on": true}));
                }
            }
            _ => panic!("{kind}"),
        }
    }
    run(&mut s, "layer.select", json!({"layer": art.0}));
    run(&mut s, "edit.deselect", json!({}));
    (s, instance)
}

/// Drags the instance until its left corner is 6 short of x = 100: whether it snapped there.
fn drag_selection(s: &mut Session, instance: u64) -> bool {
    run(s, "element.select", json!({"ids": [instance]}));
    let r = run(s, "element.translate", json!({"dx": 94, "dy": 0, "snap": 10, "from": [94, 0]}));
    let snapped = !r["snapped"].is_null();
    if snapped {
        assert!((r["dx"].as_f64().unwrap() - 100.0).abs() < 1e-3, "{r}");
    }
    snapped
}

fn drag_point(s: &mut Session) -> bool {
    let r = run(s, "raw.move_point", json!({"x": 50, "y": 200, "to_x": 94, "to_y": 0, "snap": 10}));
    let snapped = !r["snapped"].is_null();
    if snapped {
        assert!((r["x"].as_f64().unwrap() - 100.0).abs() < 1e-3, "{r}");
    }
    snapped
}

fn draw_point(s: &mut Session) -> bool {
    !run(s, "draw.snap", json!({"x": 94, "y": 0, "snap": 10}))["snapped"].is_null()
}

#[test]
fn a_symbol_dragged_near_a_path_on_another_layer_snaps_to_it_by_default() {
    for kind in ["visible", "guide"] {
        let (mut s, instance) = scene(kind);
        assert!(drag_selection(&mut s, instance), "{kind}");
    }
}

#[test]
fn each_scope_takes_the_same_layers_for_a_selection_a_point_and_drawing() {
    // [this layer, all visible layers, visible unlocked layers]
    let cases = [
        ("same", [true, true, true]),
        ("visible", [false, true, true]),
        ("guide", [false, true, true]),
        ("locked", [false, true, false]),
        ("folder locked", [false, true, false]),
        ("hidden", [false, false, false]),
        ("folder hidden", [false, false, false]),
    ];
    let mut wrong = Vec::new();
    for (kind, snaps) in cases {
        for (scope, want) in SCOPES.into_iter().zip(snaps) {
            let fresh = || {
                let (mut s, instance) = scene(kind);
                run(&mut s, "view.snap_scope", json!({"scope": scope}));
                (s, instance)
            };
            let (mut s, instance) = fresh();
            let got = [drag_selection(&mut s, instance), drag_point(&mut fresh().0), draw_point(&mut fresh().0)];
            if got != [want; 3] {
                wrong.push(format!("{kind}, {scope}: [selection, point, drawing] = {got:?}, want {want}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn what_moves_is_never_its_own_target() {
    for scope in SCOPES {
        let (mut s, instance) = scene("same");
        run(&mut s, "view.snap_scope", json!({"scope": scope}));
        // The line moves with the instance: nothing else is near.
        run(&mut s, "edit.select_all", json!({}));
        let r = run(&mut s, "element.translate", json!({"dx": 74, "dy": 0, "snap": 10, "from": [94, 0]}));
        assert!(r["snapped"].is_null(), "{scope}: {r}");
        run(&mut s, "edit.deselect", json!({}));
        // A point 6 from where its own line was (the drag above moved it 74).
        let r = run(&mut s, "raw.move_point", json!({"x": 124, "y": 200, "to_x": 130, "to_y": 200, "snap": 10}));
        assert!(r["snapped"].is_null(), "{scope}: {r}");
        run(&mut s, "element.select", json!({"ids": [instance]}));
        let r = run(&mut s, "draw.snap", json!({"x": 80, "y": 0, "snap": 10, "moving": true}));
        assert!(r["snapped"].is_null(), "{scope}: {r}");
    }
}

#[test]
fn another_layers_artwork_is_snapped_to_where_its_parent_puts_it() {
    let (mut s, art, instance) = art();
    let parent = new_layer(&mut s);
    run(&mut s, "draw.rect", json!({"x": 300, "y": 300, "w": 10, "h": 10, "fill": "#00ff00", "stroke": null}));
    let lead = s.selection.id_list()[0];
    let child = new_layer(&mut s);
    target_line(&mut s, 70.0);
    run(&mut s, "layer.set_parent", json!({"layer": child, "parent": parent}));
    run(&mut s, "layer.select", json!({"layer": parent}));
    run(&mut s, "element.select", json!({"ids": [lead]}));
    run(&mut s, "element.translate", json!({"dx": 30, "dy": 0}));
    assert_eq!(s.elements_on(LayerId(child)).len(), 1);
    run(&mut s, "layer.select", json!({"layer": art.0}));
    run(&mut s, "edit.deselect", json!({}));
    assert!(drag_selection(&mut s, instance), "the line shows at x = 100");
}

/// What moves may follow a parent layer too: it snaps by where the stage shows it.
#[test]
fn artwork_on_a_layer_with_a_parent_snaps_by_where_it_shows() {
    let (mut s, art, instance) = art();
    let parent = new_layer(&mut s);
    run(&mut s, "draw.rect", json!({"x": 300, "y": 300, "w": 10, "h": 10, "fill": "#00ff00", "stroke": null}));
    let lead = s.selection.id_list()[0];
    new_layer(&mut s);
    target_line(&mut s, 100.0);
    run(&mut s, "layer.set_parent", json!({"layer": art.0, "parent": parent}));
    run(&mut s, "layer.select", json!({"layer": parent}));
    run(&mut s, "element.select", json!({"ids": [lead]}));
    run(&mut s, "element.translate", json!({"dx": 30, "dy": 0}));
    run(&mut s, "layer.select", json!({"layer": art.0}));
    run(&mut s, "element.select", json!({"ids": [instance]}));
    assert!((s.selection_bounds().max.x - 50.0).abs() < 1e-3);
    // Its right edge comes to x = 94, 6 short of the line.
    let r = run(&mut s, "element.translate", json!({"dx": 44, "dy": 0, "snap": 10}));
    assert!((r["dx"].as_f64().unwrap() - 50.0).abs() < 1e-3, "{r}");
    assert!((s.selection_bounds().max.x - 100.0).abs() < 1e-3, "{:?}", s.selection_bounds());
}

#[test]
fn a_point_on_a_layer_with_a_parent_goes_where_it_is_dragged() {
    let (mut s, art, _) = art();
    let parent = new_layer(&mut s);
    run(&mut s, "draw.rect", json!({"x": 300, "y": 300, "w": 10, "h": 10, "fill": "#00ff00", "stroke": null}));
    let lead = s.selection.id_list()[0];
    run(&mut s, "layer.set_parent", json!({"layer": art.0, "parent": parent}));
    run(&mut s, "element.select", json!({"ids": [lead]}));
    run(&mut s, "element.translate", json!({"dx": 30, "dy": 0}));
    run(&mut s, "layer.select", json!({"layer": art.0}));
    run(&mut s, "edit.deselect", json!({}));
    // The line's end is stored at x = 50 and shows at x = 80.
    run(&mut s, "raw.move_point", json!({"x": 80, "y": 200, "to_x": 94, "to_y": 200, "slop": 0.5}));
    let ends: Vec<f32> = s
        .visible_elements()
        .iter()
        .filter_map(|e| match &e.kind {
            ElementKind::Shape(sh) => Some(sh.path.bounds().max.x + e.transform.translation().x),
            _ => None,
        })
        .collect();
    assert_eq!(ends.len(), 1);
    assert!((ends[0] - 94.0).abs() < 1e-2, "{ends:?}");
}

#[test]
fn choosing_the_scope_is_not_an_edit_and_refuses_what_it_does_not_know() {
    let mut s = Session::default();
    assert_eq!(run(&mut s, "view.aids", json!({}))["snap_scope"], "visible");
    let (doc, steps) = (s.doc.clone(), s.history_len());
    for scope in SCOPES {
        assert_eq!(run(&mut s, "view.snap_scope", json!({"scope": scope}))["snap_scope"], scope);
    }
    assert!(s.doc == doc);
    assert_eq!(s.history_len(), steps);
    for bad in [json!({"scope": "everything"}), json!({}), json!({"scope": 2})] {
        assert!(s.execute("view.snap_scope", &bad).is_err(), "{bad}");
    }
    assert_eq!(run(&mut s, "view.aids", json!({}))["snap_scope"], "unlocked", "a refused scope changes nothing");
}

#[test]
fn a_saved_scope_comes_back_and_a_strange_one_costs_no_other_preference() {
    let mut s = Session::default();
    run(&mut s, "view.snap_scope", json!({"scope": "layer"}));
    run(&mut s, "view.rulers", json!({"on": true}));
    let saved = serde_json::to_value(s.aids).unwrap();
    assert_eq!(serde_json::from_value::<ViewAids>(saved.clone()).unwrap(), s.aids);
    for strange in [None, Some(json!("everything")), Some(json!(7))] {
        let mut v = saved.clone();
        match &strange {
            Some(x) => v["snap_scope"] = x.clone(),
            None => {
                v.as_object_mut().unwrap().remove("snap_scope");
            }
        }
        let a: ViewAids = serde_json::from_value(v).unwrap();
        assert!(a.rulers, "{strange:?}");
        assert_eq!(serde_json::to_value(a).unwrap()["snap_scope"], "visible", "{strange:?}");
    }
}

/// An instance of a 20 × 20 symbol with its left edge at x = 100, on the active layer.
fn target_instance(s: &mut Session) {
    run(s, "draw.rect", json!({"x": 100, "y": -10, "w": 20, "h": 20, "fill": "#00ff00", "stroke": null}));
    run(s, "modify.convert_to_symbol", json!({"name": "Post", "kind": "graphic"}));
}

#[test]
fn a_symbol_attracts_drawing_but_not_a_dragged_selection_or_point() {
    for kind in ["same", "other"] {
        let fresh = || {
            let (mut s, art, instance) = art();
            if kind == "other" {
                new_layer(&mut s);
            }
            target_instance(&mut s);
            run(&mut s, "layer.select", json!({"layer": art.0}));
            run(&mut s, "edit.deselect", json!({}));
            (s, instance)
        };
        let (mut s, instance) = fresh();
        assert!(!drag_selection(&mut s, instance), "{kind}: selection");
        assert!(!drag_point(&mut fresh().0), "{kind}: point");
        assert!(draw_point(&mut fresh().0), "{kind}: drawing");
    }
}

#[test]
fn this_layer_means_the_selections_layers_for_free_transform_handles() {
    let (mut s, art, instance) = art();
    let other = new_layer(&mut s);
    run(&mut s, "draw.rect", json!({"x": 400, "y": 400, "w": 10, "h": 10}));
    let held = s.selection.id_list()[0];
    target_line(&mut s, 100.0);
    run(&mut s, "layer.select", json!({"layer": art.0}));
    run(&mut s, "element.select", json!({"ids": [instance, held]}));
    s.layer = art;
    assert!(s.selected_layers().contains(&LayerId(other)));
    run(&mut s, "view.snap_scope", json!({"scope": "layer"}));
    let r = run(&mut s, "draw.snap", json!({"x": 94, "y": 50, "snap": 10, "moving": true}));
    assert!(!r["snapped"].is_null(), "{r}");
}

#[test]
fn the_moving_layers_are_kept_when_another_layer_has_too_much_to_look_at() {
    let mut s = Session::default();
    target_line(&mut s, 500.0);
    // The bottom layer's line becomes a zigzag of 30,000 segments, far from (94, 0) but with
    // bounds round it.
    let mut path = Path::new();
    path.move_to(Vec2::new(-500.0, -1000.0)).line_to(Vec2::new(500.0, -1000.0));
    for i in 0..30_000 {
        path.line_to(Vec2::new(200.0 + (i % 100) as f32, if i % 2 == 0 { 1000.0 } else { -1000.0 }));
    }
    let tl = crate::editing::edited_mut(&mut s.doc, s.scene, &s.editing).unwrap();
    let element = &mut Arc::make_mut(&mut Arc::make_mut(&mut tl.layers[0]).keyframes[0]).elements[0];
    let ElementKind::Shape(shape) = &mut Arc::make_mut(element).kind else { panic!("a line is a shape") };
    shape.path = Arc::new(path);
    let top = new_layer(&mut s);
    target_line(&mut s, 100.0);
    run(&mut s, "edit.deselect", json!({}));
    assert!(draw_point(&mut s), "the active layer's line is looked at first");
    new_layer(&mut s);
    assert!(!draw_point(&mut s), "nothing of its own: the zigzag alone is too much");
    assert_ne!(s.layer.0, top);
}

/// A mask layer showing x < `edge`, y < 180 (so not over the raw line of "Art") over a masked layer with `draw`'s artwork, above "Art".
fn masked(edge: i32, draw: impl Fn(&mut Session)) -> (Session, u64) {
    let (mut s, art, instance) = art();
    let below = new_layer(&mut s);
    draw(&mut s);
    let mask = new_layer(&mut s);
    run(&mut s, "draw.rect", json!({"x": -500, "y": -500, "w": 500 + edge, "h": 680, "fill": "#000000", "stroke": null, "object": true}));
    run(&mut s, "layer.set_properties", json!({"layer": mask, "type": "mask"}));
    run(&mut s, "layer.set_properties", json!({"layer": below, "type": "masked"}));
    assert!(s.display_list().items.iter().any(|i| i.layer == LayerId(below) && i.clip.is_some()), "the artwork is masked");
    run(&mut s, "layer.select", json!({"layer": art.0}));
    run(&mut s, "edit.deselect", json!({}));
    (s, instance)
}

#[test]
fn what_a_mask_hides_is_no_target_and_the_part_it_shows_is() {
    // A line at x = 100 with an end at (100, 0), wholly hidden, then wholly shown.
    let line = |s: &mut Session| {
        run(s, "draw.line", json!({"x0": 100, "y0": 0, "x1": 100, "y1": 150, "stroke": "#0000ff"}));
    };
    for (edge, shown) in [(60, false), (300, true)] {
        let (mut s, instance) = masked(edge, line);
        assert_eq!(drag_selection(&mut s, instance), shown, "selection, mask to {edge}");
        assert_eq!(drag_point(&mut masked(edge, line).0), shown, "point, mask to {edge}");
        assert_eq!(draw_point(&mut masked(edge, line).0), shown, "drawing, mask to {edge}");
    }
    // A level line at y = 3 that the mask shows up to x = 90: straight below (94, 0) it is
    // hidden, and what is left of x = 90 is still within reach.
    let level = |s: &mut Session| {
        run(s, "draw.line", json!({"x0": -300, "y0": 3, "x1": 400, "y1": 3, "stroke": "#0000ff"}));
    };
    // Only the masked layer is looked at: the mask layer's own edge is a target too.
    let snap = |edge| {
        let mut s = masked(edge, level).0;
        s.layer = s.timeline().layers[1].id;
        run(&mut s, "view.snap_scope", json!({"scope": "layer"}));
        run(&mut s, "draw.snap", json!({"x": 94, "y": 0, "snap": 10}))
    };
    let r = snap(90);
    let (x, y) = (r["x"].as_f64().unwrap(), r["y"].as_f64().unwrap());
    assert!(!r["snapped"].is_null() && (y - 3.0).abs() < 0.01 && (88.0..=90.0).contains(&x), "{r}");
    let r = snap(80);
    assert!(r["snapped"].is_null(), "what shows is out of reach: {r}");
}

#[test]
fn an_unfilled_line_in_a_coverage_mask_is_no_target() {
    // A mask layer whose artwork has a side at x = 100: a line alone reveals nothing in a coverage
    // mask, but does in an alpha one; a filled shape reveals in both.
    let scene = |fill: bool, mode: &str| {
        let (mut s, art, instance) = art();
        let below = new_layer(&mut s);
        let mask = new_layer(&mut s);
        if fill {
            run(&mut s, "draw.rect", json!({"x": 100, "y": 0, "w": 60, "h": 150, "fill": "#0000ff", "stroke": null, "object": true}));
        } else {
            target_line(&mut s, 100.0);
        }
        run(&mut s, "layer.set_properties", json!({"layer": mask, "type": "mask", "mask": mode}));
        run(&mut s, "layer.set_properties", json!({"layer": below, "type": "masked"}));
        let item = s.display_list().items.iter().find(|i| i.layer == LayerId(mask)).cloned().unwrap();
        assert!(item.masks.is_some() && item.fill.is_some() == fill && item.stroke.is_some() != fill);
        run(&mut s, "layer.select", json!({"layer": art.0}));
        run(&mut s, "edit.deselect", json!({}));
        (s, instance)
    };
    for (fill, mode, want) in [(false, "coverage", false), (false, "alpha", true), (true, "coverage", true)] {
        let (mut s, instance) = scene(fill, mode);
        let got = [drag_selection(&mut s, instance), drag_point(&mut scene(fill, mode).0), draw_point(&mut scene(fill, mode).0)];
        assert_eq!(got, [want; 3], "[selection, point, drawing], filled: {fill}, {mode}");
    }
}

#[test]
fn a_corner_does_not_snap_to_where_it_was_once_its_path_is_cut_at_a_junction() {
    let mut s = Session::default();
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 100, "h": 100, "fill": "#ff0000", "stroke": null, "object": false}));
    run(&mut s, "draw.line", json!({"x0": 50, "y0": -80, "x1": 50, "y1": 0, "stroke": "#000000", "object": false}));
    run(&mut s, "edit.deselect", json!({}));
    let _ = s.display_list();
    let r = run(&mut s, "raw.move_point", json!({"x": 100, "y": 0, "to_x": 106, "to_y": 0, "snap": 10, "merge": false}));
    assert!(r["snapped"].is_null() && (r["x"].as_f64().unwrap() - 106.0).abs() < 1e-3, "{r}");
}

#[test]
fn artwork_that_follows_the_dragged_object_does_not_attract_it() {
    for follows in [true, false] {
        let (mut s, art, instance) = art();
        let child = new_layer(&mut s);
        target_line(&mut s, if follows { 26.0 } else { 126.0 });
        if follows {
            run(&mut s, "layer.set_parent", json!({"layer": child, "parent": art.0}));
        }
        run(&mut s, "layer.select", json!({"layer": art.0}));
        run(&mut s, "element.select", json!({"ids": [instance]}));
        let r = run(&mut s, "element.translate", json!({"dx": 100, "dy": 0, "snap": 10, "from": [120, 0]}));
        assert_eq!(r["snapped"].is_null(), follows, "{r}");
    }
}

#[test]
fn a_shape_with_no_fill_and_no_line_is_a_target_only_where_its_layer_shows_outlines() {
    // A rectangle on another layer with its left side at x = 100: filled, then with the fill
    // taken off, then that with the layer shown as outlines.
    let scene = |filled: bool, outlines: bool| {
        let (mut s, art, instance) = art();
        new_layer(&mut s);
        run(&mut s, "draw.rect", json!({"x": 100, "y": -100, "w": 50, "h": 200, "fill": "#0000ff", "stroke": null, "object": true}));
        if !filled {
            run(&mut s, "element.set_fill", json!({"on": false}));
        }
        if outlines {
            run(&mut s, "layer.toggle_outline", json!({}));
        }
        let item = s.display_list().items.last().cloned().unwrap();
        assert_eq!((item.fill.is_some(), item.stroke.is_some(), item.outline.is_some()), (filled, false, outlines));
        run(&mut s, "layer.select", json!({"layer": art.0}));
        run(&mut s, "edit.deselect", json!({}));
        (s, instance)
    };
    for (filled, outlines, want) in [(true, false, true), (false, false, false), (false, true, true)] {
        let (mut s, instance) = scene(filled, outlines);
        let got = [drag_selection(&mut s, instance), drag_point(&mut scene(filled, outlines).0), draw_point(&mut scene(filled, outlines).0)];
        assert_eq!(got, [want; 3], "[selection, point, drawing], filled: {filled}, outlines: {outlines}");
    }
}
