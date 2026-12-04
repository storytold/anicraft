//! Round-trip tests: export a document, parse the result structurally, and verify headers,
//! tag framing, and shape edge structure.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use anicraft_doc::{
    BlendMode, Cap, ColorEffect, Dash, Document, Element, ElementId, ElementKind, Join, Keyframe, Layer, LayerId,
    LoopMode, Paint, Rgba, Shape, Stage, Stroke, StrokeStyle, Symbol, SymbolId, SymbolKind, Timeline,
};
use anicraft_geom::{Affine as GeomAffine, FillRule, Path as GeomPath, Vec2};

use crate::export::{ExportOptions, export};
use crate::reader::{parse, shape_edges};

const DEFINE_SHAPE4: u16 = 83;
const DEFINE_SPRITE: u16 = 39;
const PLACE_OBJECT3: u16 = 70;
const FILE_ATTRIBUTES: u16 = 69;

fn make_doc() -> Document {
    Document { stage: Stage { width: 550, height: 400, fps: 24.0, background: Rgba::WHITE }, ..Document::default() }
}

fn add_shape(doc: &mut Document, path: GeomPath, fill: Option<Paint>, stroke: Option<Stroke>) {
    let shape = Shape { path: Arc::new(path), fill, stroke, fill_rule: FillRule::NonZero, merge: false, warp: None, primitive: None };
    let el = Element { id: ElementId(doc.alloc_id()), name: String::new(), transform: GeomAffine::IDENTITY, color: ColorEffect::None, kind: ElementKind::Shape(shape) };
    let tl = doc.timeline_mut(0);
    let layer = Arc::make_mut(&mut tl.layers[0]);
    let kf = Arc::make_mut(&mut layer.keyframes[0]);
    kf.elements.push(Arc::new(el));
}

fn set_frames(doc: &mut Document, n: u32) {
    let tl = doc.timeline_mut(0);
    let layer = Arc::make_mut(&mut tl.layers[0]);
    Arc::make_mut(&mut layer.keyframes[0]).duration = n;
}

fn export_doc(doc: &Document, compress: bool) -> Vec<u8> {
    export(doc, &ExportOptions { compress, version: 10, use_network: false, ..ExportOptions::default() }).expect("export").swf
}

#[test]
fn a_minimal_movie_exports_a_compressed_swf_with_as3() {
    let mut doc = make_doc();
    set_frames(&mut doc, 12);
    let data = export_doc(&doc, true);
    assert_eq!(&data[0..3], b"CWS");
    assert!(data[3] >= 10);
    let swf = parse(&data).expect("parse");
    assert_eq!(swf.version, 10);
    assert_eq!(swf.frame_rate, 24 * 256);
    assert_eq!(swf.frame_count, 12);
    // FileAttributes sets ActionScript3 (0x0800_0000).
    let fa = swf.tags.iter().find(|(c, _)| *c == FILE_ATTRIBUTES).expect("FileAttributes");
    assert_eq!(fa.1, vec![0x08, 0x00, 0x00, 0x00]);
    // Ends with End.
    assert_eq!(swf.tags.last().map(|(c, _)| *c), Some(0));
}

#[test]
fn uncompressed_movie_declares_its_exact_length() {
    let doc = make_doc();
    let data = export_doc(&doc, false);
    assert_eq!(&data[0..3], b"FWS");
    let declared = u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as usize;
    assert_eq!(declared, data.len());
    parse(&data).expect("parse");
}

#[test]
fn a_cubic_shape_exports_quadratic_edges() {
    let mut doc = make_doc();
    // A circle drawn with cubic arcs.
    add_shape(&mut doc, GeomPath::ellipse(0.0, 0.0, 80.0, 80.0), Some(Paint::Solid(Rgba::hex(0xff0000))), None);
    let data = export_doc(&doc, true);
    let swf = parse(&data).expect("parse");
    let shape = swf.tags.iter().find(|(c, _)| *c == DEFINE_SHAPE4).expect("DefineShape4");
    // Body is ShapeId (2 bytes) then the shape records.
    let (straight, curved, _moves) = shape_edges(&shape.1[2..]).expect("shape edges");
    assert!(curved > 0, "a cubic ellipse subdivides into quadratic curves: {straight} straight, {curved} curved");
}

#[test]
fn a_rect_exports_straight_edges() {
    let mut doc = make_doc();
    add_shape(&mut doc, GeomPath::rect(0.0, 0.0, 100.0, 100.0), Some(Paint::Solid(Rgba::hex(0x00ff00))), None);
    let data = export_doc(&doc, true);
    let swf = parse(&data).expect("parse");
    let shape = swf.tags.iter().find(|(c, _)| *c == DEFINE_SHAPE4).expect("DefineShape4");
    let char_id = u16::from_le_bytes([shape.1[0], shape.1[1]]);
    assert!(char_id >= 1, "SWF character IDs are 1-based (0 is root)");
    let (straight, curved, _) = shape_edges(&shape.1[2..]).expect("shape edges");
    assert_eq!(straight, 4, "a closed rectangle emits 4 straight edges");
    assert_eq!(curved, 0);
}

#[test]
fn gradient_fill_and_uniform_stroke_encode_valid_define_shape4_and_place_object3() {
    let mut doc = make_doc();
    let stops = vec![
        anicraft_doc::GradientStop { offset: 0.0, color: Rgba::hex(0xff0000) },
        anicraft_doc::GradientStop { offset: 1.0, color: Rgba::hex(0x0000ff) },
    ];
    let fill = Paint::Radial {
        center: Vec2::new(50.0, 50.0),
        radius: 50.0,
        stops,
        spread: anicraft_doc::Spread::Pad,
        linear_rgb: false,
        focal: 0.5,
        matrix: GeomAffine::IDENTITY,
    };
    let stroke = Stroke::new(Rgba::hex(0x112233), 3.0).with_style(StrokeStyle {
        cap: Cap::Square,
        join: Join::Miter,
        miter_limit: 4.0,
        dash: None,
    });
    add_shape(&mut doc, GeomPath::rect(10.0, 20.0, 100.0, 80.0), Some(fill), Some(stroke));

    let data = export_doc(&doc, false);
    let swf = parse(&data).expect("parse");
    let shape = swf.tags.iter().find(|(c, _)| *c == DEFINE_SHAPE4).expect("DefineShape4");
    let (straight, curved, _) = shape_edges(&shape.1[2..]).expect("gradient + stroke DefineShape4 parses");
    assert_eq!(straight, 4);
    assert_eq!(curved, 0);

    let place = swf.tags.iter().find(|(c, _)| *c == PLACE_OBJECT3).expect("PlaceObject3");
    // PlaceObject3 byte 0: HasMatrix (0x04) | HasCharacter (0x02) = 0x06; byte 1: 0x00.
    assert_eq!(place.1[0], 0x06, "PlaceObject3 flags1 must have HasMatrix | HasCharacter");
    assert_eq!(place.1[1], 0x00, "PlaceObject3 flags2 must be 0 when no blend/filters");
}

#[test]
fn a_dashed_stroke_expands_to_a_filled_shape() {
    let mut doc = make_doc();
    let style = StrokeStyle { cap: Cap::Round, join: Join::Round, miter_limit: 3.0, dash: Dash::dashed(6.0, 3.0) };
    let stroke = Stroke::new(Rgba::hex(0x0000ff), 4.0).with_style(style);
    add_shape(&mut doc, GeomPath::line(Vec2::new(0.0, 0.0), Vec2::new(100.0, 0.0)), None, Some(stroke));
    let data = export_doc(&doc, true);
    let swf = parse(&data).expect("parse");
    // The expanded outline is a filled shape (no line style). We only check it parses and has a shape.
    let shapes: Vec<_> = swf.tags.iter().filter(|(c, _)| *c == DEFINE_SHAPE4).collect();
    assert!(!shapes.is_empty());
    for (_, body) in &shapes {
        shape_edges(&body[2..]).expect("expanded stroke outline parses");
    }
}

#[test]
fn a_nested_movie_clip_exports_a_sprite_and_place_object() {
    let mut doc = make_doc();
    // A symbol containing one shape.
    let sid = SymbolId(doc.alloc_id());
    let mut layer = Layer::new(LayerId(doc.alloc_id()), "Layer 1");
    let shape = Shape { path: Arc::new(GeomPath::rect(0.0, 0.0, 50.0, 50.0)), fill: Some(Paint::Solid(Rgba::hex(0xff8800))), stroke: None, fill_rule: FillRule::NonZero, merge: false, warp: None, primitive: None };
    layer.keyframes[0] = Arc::new(Keyframe { start: 0, duration: 1, elements: vec![Arc::new(Element { id: ElementId(doc.alloc_id()), name: String::new(), transform: GeomAffine::IDENTITY, color: ColorEffect::None, kind: ElementKind::Shape(shape) })], tween: None, motion: None, hints: Vec::new(), label: String::new(), sound: None, script: None, pose: Default::default(), effects: Default::default() });
    let symbol = Symbol { id: sid, name: "Clip".into(), kind: SymbolKind::MovieClip, linkage: None, scale_grid: None, scale_grid_kept: None, timeline: Timeline { layers: vec![Arc::new(layer)] } };
    doc.library.push(Arc::new(symbol));

    // Place the symbol on the stage.
    let el_id = ElementId(doc.alloc_id());
    let tl = doc.timeline_mut(0);
    let layer = Arc::make_mut(&mut tl.layers[0]);
    let kf = Arc::make_mut(&mut layer.keyframes[0]);
    kf.elements.push(Arc::new(Element {
        id: el_id,
        name: "hero".into(),
        transform: GeomAffine::translate(10.0, 20.0),
        color: ColorEffect::None,
        kind: ElementKind::Symbol { symbol: sid, loop_mode: LoopMode::Loop, first_frame: 0, blend: BlendMode::Normal, filters: Vec::new(), events: Vec::new(), pivot: None },
    }));

    let data = export_doc(&doc, true);
    let swf = parse(&data).expect("parse");
    assert!(swf.tags.iter().any(|(c, _)| *c == DEFINE_SPRITE), "a DefineSprite for the symbol");
    assert!(swf.tags.iter().any(|(c, _)| *c == PLACE_OBJECT3), "a PlaceObject3 for the instance");
}

#[test]
fn export_is_deterministic() {
    let mut doc = make_doc();
    set_frames(&mut doc, 5);
    add_shape(&mut doc, GeomPath::rounded_rect(0.0, 0.0, 90.0, 60.0, 8.0), Some(Paint::Solid(Rgba::hex(0x336699))), None);
    let a = export_doc(&doc, true);
    let b = export_doc(&doc, true);
    assert_eq!(a, b);
}

#[test]
fn as3_frame_script_emits_verified_do_abc_and_symbol_class() {
    let mut doc = make_doc();
    set_frames(&mut doc, 3);
    let tl = doc.timeline_mut(0);
    let layer = Arc::make_mut(&mut tl.layers[0]);
    let kf = Arc::make_mut(&mut layer.keyframes[0]);
    kf.script = Some(anicraft_actions::FrameScript::Source(Arc::new(anicraft_actions::SourceScript::new(
        anicraft_actions::Language::ActionScript3,
        "var count:int = 1;\nstop();\ntrace(\"ready\");",
    ))));

    let out = export(&doc, &ExportOptions { compress: false, ..ExportOptions::default() }).expect("export");
    assert_eq!(out.report.scripts_compiled, 1);
    assert_eq!(out.report.scripts_unsupported, 0);

    let swf = parse(&out.swf).expect("parse");
    let do_abc = swf.tags.iter().find(|(c, _)| *c == 82).map(|(_, b)| b.as_slice()).expect("DoABC tag 82");
    assert!(swf.tags.iter().any(|(c, _)| *c == 76), "SymbolClass tag 76");
    // DoABC payload: 4-byte flags + NUL-terminated name + ABC bytes.
    let nul = do_abc[4..].iter().position(|&b| b == 0).expect("DoABC name NUL");
    let abc = &do_abc[4 + nul + 1..];
    let issues = anicraft_avm2::verify::verify(abc);
    assert!(issues.is_empty(), "AVM2 verifier issues: {issues:?}");
}

#[test]
fn as2_frame_and_instance_scripts_auto_select_avm1_swf8() {
    let mut doc = make_doc();
    set_frames(&mut doc, 3);
    // Add an AS2 frame script on frame 1.
    let tl = doc.timeline_mut(0);
    let layer = Arc::make_mut(&mut tl.layers[0]);
    let kf = Arc::make_mut(&mut layer.keyframes[0]);
    kf.script = Some(anicraft_actions::FrameScript::Source(Arc::new(anicraft_actions::SourceScript::new(
        anicraft_actions::Language::ActionScript1or2,
        "stop(); trace(\"avm1\");",
    ))));

    // Add a Button symbol and place an instance with an `on (release)` script.
    let btn_id = SymbolId(doc.alloc_id());
    let mut btn_layer = Layer::new(LayerId(doc.alloc_id()), "Up");
    let shape = Shape { path: Arc::new(GeomPath::rect(0.0, 0.0, 40.0, 20.0)), fill: Some(Paint::Solid(Rgba::hex(0x0088ff))), stroke: None, fill_rule: FillRule::NonZero, merge: false, warp: None, primitive: None };
    btn_layer.keyframes[0] = Arc::new(Keyframe { start: 0, duration: 1, elements: vec![Arc::new(Element { id: ElementId(doc.alloc_id()), name: String::new(), transform: GeomAffine::IDENTITY, color: ColorEffect::None, kind: ElementKind::Shape(shape) })], tween: None, motion: None, hints: Vec::new(), label: String::new(), sound: None, script: None, pose: Default::default(), effects: Default::default() });
    doc.library.push(Arc::new(Symbol { id: btn_id, name: "PlayBtn".into(), kind: SymbolKind::Button, linkage: None, scale_grid: None, scale_grid_kept: None, timeline: Timeline { layers: vec![Arc::new(btn_layer)] } }));

    let el_id = ElementId(doc.alloc_id());
    doc.set_instance_script(el_id, "on (release) { play(); }".into());
    let tl = doc.timeline_mut(0);
    let layer = Arc::make_mut(&mut tl.layers[0]);
    let kf = Arc::make_mut(&mut layer.keyframes[0]);
    kf.elements.push(Arc::new(Element {
        id: el_id,
        name: "play_btn".into(),
        transform: GeomAffine::translate(50.0, 50.0),
        color: ColorEffect::None,
        kind: ElementKind::Symbol { symbol: btn_id, loop_mode: LoopMode::Loop, first_frame: 0, blend: BlendMode::Normal, filters: Vec::new(), events: Vec::new(), pivot: None },
    }));

    let out = export(&doc, &ExportOptions { compress: false, ..ExportOptions::default() }).expect("export");
    assert_eq!(out.report.scripts_compiled, 2);
    assert_eq!(out.report.scripts_unsupported, 0);

    let swf = parse(&out.swf).expect("parse");
    assert_eq!(swf.version, 8, "AVM1 auto-target uses SWF v8");
    let fa = swf.tags.iter().find(|(c, _)| *c == FILE_ATTRIBUTES).expect("FileAttributes");
    assert_eq!(fa.1[0] & 0x08, 0, "FileAttributes.ActionScript3 must be 0 for AVM1");
    let do_action = swf.tags.iter().find(|(c, _)| *c == 12).map(|(_, b)| b.as_slice()).expect("DoAction tag 12");
    assert_eq!(anicraft_avm1::verify(do_action), Vec::<String>::new());
    let btn = swf.tags.iter().find(|(c, _)| *c == 34).map(|(_, b)| b.as_slice()).expect("DefineButton2 tag 34");
    let action_offset = u16::from_le_bytes([btn[3], btn[4]]);
    assert!(action_offset > 0, "DefineButton2 must have non-zero ActionOffset for on(release)");
}

#[test]
fn multi_scene_export_removes_previous_scene_objects_before_next_scene() {
    let mut doc = make_doc();
    add_shape(&mut doc, GeomPath::rect(0.0, 0.0, 40.0, 40.0), Some(Paint::Solid(Rgba::hex(0xff0000))), None);
    let mut scene2 = anicraft_doc::Scene::new("Scene 2");
    let lid = LayerId(doc.alloc_id());
    scene2.timeline.layers.push(Arc::new(Layer::new(lid, "Layer 1")));
    doc.scenes.push(Arc::new(scene2));

    let data = export_doc(&doc, false);
    let swf = parse(&data).expect("parse");
    // Between Scene 1's ShowFrame and Scene 2's ShowFrame, RemoveObject2 (tag 28) must clear Scene 1's shape.
    let first_show = swf.tags.iter().position(|(c, _)| *c == 1).expect("first ShowFrame");
    let has_remove_after = swf.tags[first_show + 1..].iter().any(|(c, _)| *c == 28);
    assert!(has_remove_after, "Scene 2 must remove live objects from Scene 1 via RemoveObject2");
}

#[test]
fn sibling_as2_class_emits_do_init_action_and_expands_includes() {
    let mut doc = make_doc();
    let tl = doc.timeline_mut(0);
    let layer = Arc::make_mut(&mut tl.layers[0]);
    let kf = Arc::make_mut(&mut layer.keyframes[0]);
    kf.script = Some(anicraft_actions::FrameScript::Source(Arc::new(anicraft_actions::SourceScript::new(
        anicraft_actions::Language::ActionScript1or2,
        "#include \"helper.as\"\nvar h = new Hero();",
    ))));

    let opts = ExportOptions {
        compress: false,
        as2_files: vec![
            ("helper.as".into(), "var ready = true;".into()),
            ("Hero.as".into(), "\u{feff}class Hero { var hp:Number = 5; function Hero() { hp = 10; } }".into()),
        ],
        ..ExportOptions::default()
    };
    let out = export(&doc, &opts).expect("export");
    assert_eq!(out.report.scripts_compiled, 2);
    assert_eq!(out.report.scripts_unsupported, 0);
    let swf = parse(&out.swf).expect("parse");
    assert!(swf.tags.iter().any(|(c, _)| *c == 59), "DoInitAction tag 59 must be emitted for Hero.as");
}

#[test]
fn button_state_sound_emits_define_button_sound_tag_17() {
    let mut doc = make_doc();
    let sid = anicraft_doc::SoundId(doc.alloc_id());
    let wav = anicraft_audio::wav::encode(11_025, 1, &[0.0, 0.25, -0.25, 0.0], anicraft_audio::wav::Bits::Int16);
    doc.sounds.push(Arc::new(anicraft_doc::Sound::from_data(sid, "blip.wav", wav).expect("wav")));

    let btn_id = SymbolId(doc.alloc_id());
    let mut btn_layer = Layer::new(LayerId(doc.alloc_id()), "States");
    let mut over_kf = Keyframe::new(1, 1);
    over_kf.sound = Some(anicraft_doc::FrameSound::new(sid));
    btn_layer.keyframes.push(Arc::new(over_kf));
    doc.library.push(Arc::new(Symbol {
        id: btn_id,
        name: "ClickBtn".into(),
        kind: SymbolKind::Button,
        linkage: None,
        scale_grid: None,
        scale_grid_kept: None,
        timeline: Timeline { layers: vec![Arc::new(btn_layer)] },
    }));

    let el_id = ElementId(doc.alloc_id());
    let tl = doc.timeline_mut(0);
    let layer = Arc::make_mut(&mut tl.layers[0]);
    let kf = Arc::make_mut(&mut layer.keyframes[0]);
    kf.elements.push(Arc::new(Element {
        id: el_id,
        name: String::new(),
        transform: GeomAffine::IDENTITY,
        color: ColorEffect::None,
        kind: ElementKind::Symbol { symbol: btn_id, loop_mode: LoopMode::Loop, first_frame: 0, blend: BlendMode::Normal, filters: Vec::new(), events: Vec::new(), pivot: None },
    }));

    let data = export_doc(&doc, false);
    let swf = parse(&data).expect("parse");
    let bs = swf.tags.iter().find(|(c, _)| *c == 17).map(|(_, b)| b.as_slice()).expect("DefineButtonSound tag 17");
    let sound0 = u16::from_le_bytes([bs[2], bs[3]]);
    let sound1 = u16::from_le_bytes([bs[4], bs[5]]);
    assert_eq!(sound0, 0, "Up state has no sound");
    assert!(sound1 > 0, "Over state (slot 1) must reference the defined sound");
}
