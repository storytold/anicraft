//! F5, F6 and F7 as the keys work in the editor (user reports #242 and #254).

use super::*;
use anicraft_doc::{Keyframe, LayerId};
use serde_json::json;
use std::sync::Arc;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    match s.execute(id, &p) {
        Ok(v) => v,
        Err(e) => panic!("{id} {p}: {e}"),
    }
}

fn spans(s: &Session, layer: LayerId) -> Vec<(u32, u32)> {
    s.timeline().layer(layer).unwrap().keyframes.iter().map(|k| (k.start, k.duration)).collect()
}

/// A layer whose keyframes are exactly `keys` (start, duration).
fn layer_with(s: &mut Session, keys: &[(u32, u32)]) -> LayerId {
    let id = LayerId(run(s, "layer.new", json!({}))["layer"].as_u64().unwrap());
    let l = s.layer_mut(Some(id)).unwrap();
    l.keyframes = keys.iter().map(|&(a, d)| Arc::new(Keyframe::new(a, d))).collect();
    id
}

#[test]
fn f5_with_no_frame_selection_extends_every_layer_that_reaches_the_playhead() {
    // The report's example: playhead at frame 5 (index 4).
    let mut s = Session::default();
    let l1 = layer_with(&mut s, &[(0, 8)]);
    let l2 = layer_with(&mut s, &[(0, 4)]);
    let l3 = layer_with(&mut s, &[(0, 6)]);
    let l4 = layer_with(&mut s, &[(0, 2), (2, 7)]);
    // Content only after the playhead, and a gap under it: both move along.
    let later = layer_with(&mut s, &[(6, 3)]);
    let gap = layer_with(&mut s, &[(0, 2), (7, 2)]);
    let first = s.timeline().layers.iter().find(|l| ![l1, l2, l3, l4, later, gap].contains(&l.id)).map(|l| l.id).unwrap();
    s.layer_mut(Some(first)).unwrap().keyframes = vec![Arc::new(Keyframe::new(0, 1))];
    s.layer = l2;
    s.set_frame(4);
    let v = run(&mut s, "timeline.insert_frame", json!({"all_layers": true}));
    assert_eq!(spans(&s, l1), vec![(0, 9)], "frames 1–8: extended");
    assert_eq!(spans(&s, l2), vec![(0, 4)], "frames 1–4 end before the playhead: unchanged, even when active");
    assert_eq!(spans(&s, l3), vec![(0, 7)], "frames 1–6: extended");
    assert_eq!(spans(&s, l4), vec![(0, 2), (2, 8)], "frames 1–9: extended");
    assert_eq!(spans(&s, later), vec![(7, 3)], "a key after the playhead moves one frame later");
    assert_eq!(spans(&s, gap), vec![(0, 2), (8, 2)], "a gap under the playhead grows by one");
    assert_eq!(spans(&s, first), vec![(0, 1)]);
    assert_eq!(v["layers"].as_array().unwrap().len(), 5);
    assert_eq!(s.frame, 4, "without advance the playhead stays");
    // One undo step takes it back on every layer.
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(spans(&s, l1), vec![(0, 8)]);
    assert_eq!(spans(&s, l4), vec![(0, 2), (2, 7)]);
    assert_eq!(spans(&s, gap), vec![(0, 2), (7, 2)]);
}

#[test]
fn f5_past_every_layer_lengthens_the_active_one() {
    let mut s = Session::default();
    let a = layer_with(&mut s, &[(0, 3)]);
    let b = layer_with(&mut s, &[(0, 5)]);
    s.layer = a;
    s.set_frame(9);
    run(&mut s, "timeline.insert_frame", json!({"all_layers": true, "advance": true}));
    assert_eq!(spans(&s, a), vec![(0, 10)], "extended up to the playhead");
    assert_eq!(spans(&s, b), vec![(0, 5)]);
    assert_eq!(s.frame, 9, "the frame made is the playhead's own");
}

#[test]
fn f5_does_not_add_frames_to_the_active_folder() {
    let mut s = Session::default();
    let artwork = s.layer;
    let folder = LayerId(run(&mut s, "layer.new_folder", json!({}))["layer"].as_u64().unwrap());
    let params = json!({"all_layers": true, "advance": true});

    let v = run(&mut s, "timeline.insert_frame", params.clone());
    assert_eq!(v["layers"], json!([artwork.0]));
    assert_eq!(spans(&s, artwork), [(0, 2)]);
    assert!(spans(&s, folder).is_empty());

    s.set_frame(9);
    let err = s.execute("timeline.insert_frame", &params).unwrap_err();
    assert!(matches!(err, EngineError::State(message) if message == "a folder holds layers, not frames; pick a layer inside it"));
    assert!(spans(&s, folder).is_empty());
    assert_eq!(spans(&s, artwork), [(0, 2)]);
}

#[test]
fn f5_advance_moves_the_playhead_onto_the_new_frame() {
    let mut s = Session::default();
    let a = layer_with(&mut s, &[(0, 1)]);
    s.layer = a;
    for want in 1..4 {
        let v = run(&mut s, "timeline.insert_frame", json!({"layer": a.0, "advance": true}));
        assert_eq!(s.frame, want);
        assert_eq!(v["playhead"], json!(want));
    }
    assert_eq!(spans(&s, a), vec![(0, 4)], "holding F5 walks along, one frame each");
}

#[test]
fn f6_on_a_keyframe_keys_the_next_frame_and_follows() {
    let mut s = Session::default();
    let a = layer_with(&mut s, &[(0, 1)]);
    s.layer = a;
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 10, "h": 10}));
    for want in 1..4 {
        run(&mut s, "timeline.insert_keyframe", json!({"advance": true}));
        assert_eq!(s.frame, want, "F6 on a keyframe makes the next one and goes there");
    }
    assert_eq!(spans(&s, a), vec![(0, 1), (1, 1), (2, 1), (3, 1)]);
    assert_eq!(s.timeline().layer(a).unwrap().keyframes[3].elements.len(), 1, "a copy of the drawing");
    // Inside a span (not on its key) F6 keys the playhead's own frame.
    run(&mut s, "timeline.insert_frame", json!({"layer": a.0, "frame": 3, "count": 3}));
    s.set_frame(5);
    run(&mut s, "timeline.insert_keyframe", json!({"advance": true}));
    assert_eq!(s.frame, 5);
    assert_eq!(spans(&s, a), vec![(0, 1), (1, 1), (2, 1), (3, 2), (5, 2)]);
    // Without advance (scripts), the old behaviour: nothing new on a keyframe.
    run(&mut s, "timeline.insert_keyframe", json!({}));
    assert_eq!(s.frame, 5);
    assert_eq!(spans(&s, a).len(), 5);
}

#[test]
fn f7_on_a_keyframe_makes_a_blank_one_next_instead_of_clearing() {
    let mut s = Session::default();
    let a = layer_with(&mut s, &[(0, 1)]);
    s.layer = a;
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 10, "h": 10}));
    run(&mut s, "timeline.insert_blank_keyframe", json!({"advance": true}));
    assert_eq!(s.frame, 1);
    let l = s.timeline().layer(a).unwrap();
    assert_eq!(l.keyframes[0].elements.len(), 1, "the drawing is kept");
    assert!(l.keyframes[1].elements.is_empty(), "a blank key on the next frame");
    // Across two layers it advances only when both are on a keyframe.
    let b = layer_with(&mut s, &[(0, 4)]);
    run(&mut s, "timeline.insert_blank_keyframe", json!({"layers": [a.0, b.0], "frame": 1, "advance": true}));
    assert_eq!(s.frame, 1);
    assert_eq!(spans(&s, b), vec![(0, 1), (1, 3)]);
}

/// #272: with frames 3..=5 selected, F7 makes each of them a blank keyframe and F6 makes each a
/// keyframe of what it showed, on every selected layer, in one undo step. Keyframes already in
/// the range keep their drawings.
#[test]
fn f6_and_f7_over_a_range_key_every_frame() {
    let mut s = Session::default();
    let a = layer_with(&mut s, &[(0, 10)]);
    let b = layer_with(&mut s, &[(0, 4), (4, 6)]);
    for (layer, frame) in [(a, 0), (b, 0), (b, 4)] {
        s.layer = layer;
        s.set_frame(frame);
        run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 10, "h": 10}));
    }
    let drawings = |s: &Session, id| s.timeline().layer(id).unwrap().keyframes.iter().map(|k| k.elements.len()).collect::<Vec<_>>();
    let before = s.doc.clone();
    run(&mut s, "timeline.insert_blank_keyframe", json!({"layers": [a.0, b.0], "frame": 3, "count": 3}));
    assert_eq!(spans(&s, a), vec![(0, 3), (3, 1), (4, 1), (5, 5)]);
    assert_eq!(drawings(&s, a), vec![1, 0, 0, 0], "the frames before the range keep the drawing");
    // Layer b already had a keyframe at 4: it stays, with its drawing.
    assert_eq!(spans(&s, b), vec![(0, 3), (3, 1), (4, 1), (5, 5)]);
    assert_eq!(drawings(&s, b), vec![1, 0, 1, 0]);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.doc, before, "one undo step for the whole range");

    // F6 over the same range: each frame is a keyframe showing what it showed.
    run(&mut s, "timeline.insert_keyframe", json!({"layers": [a.0, b.0], "frame": 3, "count": 3}));
    assert_eq!(spans(&s, a), vec![(0, 3), (3, 1), (4, 1), (5, 5)]);
    assert_eq!(drawings(&s, a), vec![1, 1, 1, 1]);
    assert_eq!(spans(&s, b), vec![(0, 3), (3, 1), (4, 1), (5, 5)]);
    assert_eq!(drawings(&s, b), vec![1, 1, 1, 1]);

    // The range is checked, and stops at the last frame the timeline allows.
    assert!(s.execute("timeline.insert_blank_keyframe", &json!({"frame": 0, "count": 0})).is_err());
    assert!(s.execute("timeline.insert_keyframe", &json!({"frame": 0, "count": 10_001})).is_err());
    let _ = s.execute("timeline.insert_blank_keyframe", &json!({"layer": a.0, "frame": MAX_FRAME - 1, "count": 50}));
    assert!(s.timeline().layer(a).unwrap().end_frame() <= MAX_FRAME + 1);
}

#[test]
fn advance_at_the_last_frame_stays_in_range() {
    let mut s = Session::default();
    let a = layer_with(&mut s, &[(MAX_FRAME - 1, 2)]);
    s.layer = a;
    s.set_frame(MAX_FRAME);
    assert!(s.execute("timeline.insert_frame", &json!({"advance": true})).is_err());
    s.layer_mut(Some(a)).unwrap().keyframes = vec![Arc::new(Keyframe::new(MAX_FRAME, 1))];
    let _ = s.execute("timeline.insert_keyframe", &json!({"advance": true}));
    assert!(s.frame <= MAX_FRAME);
}

/// #561: Next and Previous Frame (`.` and `,`) stop at the last and the first frame instead of
/// going round to the other end.
#[test]
fn stepping_stops_at_the_ends() {
    let mut s = Session::default();
    let l = s.layer;
    run(&mut s, "timeline.insert_frame", json!({"layer": l.0, "frame": 0, "count": 4}));
    let last = s.frame_count() - 1;
    run(&mut s, "timeline.goto", json!({"frame": last}));
    run(&mut s, "timeline.next_frame", json!({}));
    assert_eq!(s.frame, last, "the last frame stays");
    run(&mut s, "timeline.goto", json!({"frame": 0}));
    run(&mut s, "timeline.prev_frame", json!({}));
    assert_eq!(s.frame, 0, "the first frame stays");
    run(&mut s, "timeline.next_frame", json!({}));
    assert_eq!(s.frame, 1, "in between, one frame on");
}

/// Previous and Next Keyframe (#51; the test follows the one in outside PR #619): the active
/// layer's keyframes by default, any layer's when asked, and no move past the first or last.
#[test]
fn keyframe_stepping_follows_the_active_layer_or_every_layer_and_stops_at_the_ends() {
    let mut s = Session::default();
    let a = layer_with(&mut s, &[(0, 5), (5, 9), (14, 6)]);
    let b = layer_with(&mut s, &[(0, 9), (9, 11)]);
    run(&mut s, "layer.select", json!({"layer": a.0}));
    let go = |s: &mut Session, id: &str, p: Value| run(s, id, p)["frame"].as_u64().unwrap();

    run(&mut s, "timeline.goto", json!({"frame": 2}));
    assert_eq!(go(&mut s, "timeline.next_keyframe", json!({})), 5, "from inside a span, its end");
    assert_eq!(go(&mut s, "timeline.next_keyframe", json!({})), 14, "layer b's keyframe at 9 is not the active layer's");
    let stay = run(&mut s, "timeline.next_keyframe", json!({}));
    assert_eq!((stay["frame"].as_u64(), stay["moved"].as_bool()), (Some(14), Some(false)), "after the last keyframe it stays, and says so");
    assert_eq!(go(&mut s, "timeline.prev_keyframe", json!({"all_layers": true})), 9);
    assert_eq!(go(&mut s, "timeline.prev_keyframe", json!({"layer": b.0})), 0);
    assert_eq!(go(&mut s, "timeline.prev_keyframe", json!({})), 0, "before the first keyframe it stays");
    assert_eq!(s.frame, 0);

    // A folder has no keyframes: asked for alone it is refused with the reason, and among
    // every layer it changes nothing.
    let folder = run(&mut s, "layer.new_folder", json!({}))["layer"].as_u64().unwrap();
    assert!(s.execute("timeline.next_keyframe", &json!({"layer": folder})).is_err());
    assert_eq!(go(&mut s, "timeline.next_keyframe", json!({"all_layers": true})), 5);
}

/// #766: Auto Keyframe toggle for regular layers: moving or editing on a non-keyframe frame inserts
/// a keyframe first (copying what shows there, like F6), leaves earlier frames unchanged, and undoes
/// in one step; off by default; playhead moves and selection-only commands never insert keyframes.
#[test]
fn auto_keyframe_inserts_keyframe_on_held_frame_and_undoes_in_one_step() {
    let mut s = Session::default();
    let layer = layer_with(&mut s, &[(0, 20)]);
    s.layer = layer;
    run(&mut s, "draw.rect", json!({"x": 10, "y": 10, "w": 40, "h": 40}));
    let elem_x = |s: &Session, frame: u32| -> f32 {
        s.timeline().layer(layer).unwrap().keyframe_at(frame).unwrap().elements[0].transform.translation().x
    };
    let x0 = elem_x(&s, 0);
    assert!(!s.auto_keyframe, "off by default");

    // Toggle off: editing on frame 10 edits frame 0's keyframe in place.
    run(&mut s, "timeline.goto", json!({"frame": 10}));
    run(&mut s, "edit.select_all", json!({}));
    run(&mut s, "element.translate", json!({"dx": 30, "dy": 0}));
    assert_eq!(spans(&s, layer), vec![(0, 20)], "no keyframe inserted when off");
    assert!(elem_x(&s, 0) > x0, "frame 0 was edited in place");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(elem_x(&s, 0), x0);

    // Toggle on: editor state (no undo step).
    let undo_before = s.history_len();
    assert_eq!(run(&mut s, "timeline.toggle_auto_keyframe", json!({}))["auto_keyframe"], json!(true));
    assert!(s.auto_keyframe);
    assert_eq!(s.history_len(), undo_before, "toggling does not add an undo step");

    // Playhead move and selection-only commands create no keyframes.
    run(&mut s, "timeline.goto", json!({"frame": 5}));
    run(&mut s, "timeline.goto", json!({"frame": 10}));
    run(&mut s, "edit.select_all", json!({}));
    run(&mut s, "edit.deselect", json!({}));
    run(&mut s, "raw.select_rect", json!({"x0": 0, "y0": 0, "x1": 30, "y1": 30}));
    assert_eq!(spans(&s, layer), vec![(0, 20)], "navigation and selection never insert keyframes");

    // Move the element at frame 10: frame 10 becomes a keyframe holding the moved element; frame 0
    // is untouched; one undo restores both.
    let before = s.doc.clone();
    run(&mut s, "element.translate", json!({"dx": 50, "dy": 15}));
    assert_eq!(spans(&s, layer), vec![(0, 10), (10, 10)]);
    assert_eq!(elem_x(&s, 0), x0, "earlier keyframe stays unchanged");
    assert!(elem_x(&s, 10) > elem_x(&s, 0), "new keyframe holds the moved element");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.doc, before, "one undo restores both the keyframe insertion and the edit");
    assert_eq!(spans(&s, layer), vec![(0, 20)]);

    // Already on a keyframe (frame 0): edits happen in place without creating another keyframe.
    run(&mut s, "timeline.goto", json!({"frame": 0}));
    run(&mut s, "edit.select_all", json!({}));
    run(&mut s, "element.translate", json!({"dx": 10, "dy": 0}));
    assert_eq!(spans(&s, layer), vec![(0, 20)]);
    assert!(elem_x(&s, 0) > x0);

    // Explicit `on: false` turns it back off.
    assert_eq!(run(&mut s, "timeline.toggle_auto_keyframe", json!({"on": false}))["auto_keyframe"], json!(false));
    assert!(!s.auto_keyframe);
}

/// #766 edge cases: empty frames past the layer's end follow F6; locked and hidden layers do not
/// auto-key; motion and classic tweens keep their own auto-keying; erase_all keys a held frame.
#[test]
fn auto_keyframe_edge_cases_past_end_locked_hidden_and_tweens() {
    let mut s = Session::default();
    run(&mut s, "timeline.toggle_auto_keyframe", json!({"on": true}));

    // Past the layer's last keyframe: follows F6 (extends previous key and copies its artwork).
    let a = layer_with(&mut s, &[(0, 5)]);
    s.layer = a;
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 20, "h": 20, "object": true}));
    run(&mut s, "timeline.goto", json!({"frame": 10}));
    run(&mut s, "draw.rect", json!({"x": 40, "y": 0, "w": 20, "h": 20, "object": true}));
    assert_eq!(spans(&s, a), vec![(0, 10), (10, 1)]);
    assert_eq!(s.timeline().layer(a).unwrap().keyframe_at(0).unwrap().elements.len(), 1);
    assert_eq!(s.timeline().layer(a).unwrap().keyframe_at(10).unwrap().elements.len(), 2);

    // Locked layer: edit refused, no keyframe inserted.
    let locked = layer_with(&mut s, &[(0, 15)]);
    s.layer = locked;
    run(&mut s, "timeline.goto", json!({"frame": 0}));
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 20, "h": 20, "object": true}));
    run(&mut s, "layer.toggle_lock", json!({"layer": locked.0, "on": true}));
    run(&mut s, "timeline.goto", json!({"frame": 7}));
    assert!(s.execute("draw.rect", &json!({"x": 10, "y": 10, "w": 10, "h": 10})).is_err());
    assert_eq!(spans(&s, locked), vec![(0, 15)]);

    // Hidden layer: does not auto-key a held frame.
    let hidden = layer_with(&mut s, &[(0, 15)]);
    s.layer = hidden;
    run(&mut s, "timeline.goto", json!({"frame": 0}));
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 20, "h": 20, "object": true}));
    run(&mut s, "layer.toggle_visible", json!({"layer": hidden.0, "on": false}));
    run(&mut s, "timeline.goto", json!({"frame": 7}));
    run(&mut s, "draw.rect", json!({"x": 10, "y": 10, "w": 10, "h": 10, "object": true}));
    assert_eq!(spans(&s, hidden), vec![(0, 15)], "hidden layer is not auto-keyed");

    // Motion tween: keeps property auto-keying without splitting the span.
    let mt = layer_with(&mut s, &[(0, 10)]);
    s.layer = mt;
    run(&mut s, "timeline.goto", json!({"frame": 0}));
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 20, "h": 20, "object": true}));
    run(&mut s, "timeline.create_motion_tween", json!({"layer": mt.0, "frame": 0}));
    let mt_spans_before = spans(&s, mt);
    run(&mut s, "timeline.goto", json!({"frame": 5}));
    run(&mut s, "edit.select_all", json!({}));
    run(&mut s, "element.translate", json!({"dx": 25, "dy": 0}));
    assert_eq!(spans(&s, mt), mt_spans_before, "motion tween stays one span");
    assert!(s.timeline().layer(mt).unwrap().keyframe_at(5).unwrap().motion.is_some());

    // erase_all on a held frame keys that frame and leaves frame 0 intact.
    let er = layer_with(&mut s, &[(0, 12)]);
    s.layer = er;
    run(&mut s, "timeline.goto", json!({"frame": 0}));
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 20, "h": 20, "object": true}));
    run(&mut s, "timeline.goto", json!({"frame": 6}));
    run(&mut s, "draw.erase_all", json!({}));
    assert_eq!(spans(&s, er), vec![(0, 6), (6, 6)]);
    assert_eq!(s.timeline().layer(er).unwrap().keyframe_at(0).unwrap().elements.len(), 1);
    assert!(s.timeline().layer(er).unwrap().keyframe_at(6).unwrap().elements.is_empty());
}

/// erase_all inside a classic tween clears only the playhead frame, with Auto Keyframe off too,
/// never the tween's starting keyframe.
#[test]
fn erase_all_inside_a_classic_tween_keeps_the_tweens_start() {
    for auto in [false, true] {
        let mut s = Session::default();
        run(&mut s, "timeline.toggle_auto_keyframe", json!({"on": auto}));
        let l = layer_with(&mut s, &[(0, 12)]);
        s.layer = l;
        run(&mut s, "timeline.goto", json!({"frame": 0}));
        run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 20, "h": 20, "object": true}));
        run(&mut s, "timeline.goto", json!({"frame": 10}));
        run(&mut s, "timeline.insert_keyframe", json!({}));
        run(&mut s, "timeline.goto", json!({"frame": 0}));
        run(&mut s, "timeline.create_tween", json!({"easing": "Linear"}));
        assert!(s.timeline().layer(l).unwrap().keyframe_at(5).unwrap().tween.is_some());
        run(&mut s, "timeline.goto", json!({"frame": 5}));
        run(&mut s, "draw.erase_all", json!({}));
        let layer = s.timeline().layer(l).unwrap();
        assert_eq!(layer.keyframe_at(0).unwrap().elements.len(), 1, "auto {auto}: the tween's start keeps its artwork");
        assert_eq!(layer.keyframe_at(5).unwrap().start, 5, "auto {auto}: the playhead frame was keyed");
        assert!(layer.keyframe_at(5).unwrap().elements.is_empty());
        assert_eq!(layer.keyframe_at(10).unwrap().elements.len(), 1);
    }
}
