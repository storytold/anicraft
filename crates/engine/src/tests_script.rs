//! Kept scripts through the engine (ADR 0013 tier 1): `script.*` commands with undo, the file
//! round trip and its repairs, and that nothing runs them (Test Movie, the HTML export).

use crate::{Session, format};
use anicraft_doc::actions::{FrameScript, Language};
use anicraft_doc::{ElementKind, LayerKind, SymbolId, SymbolKind, sample};
use serde_json::{Value, json};

const AS3: &str = "import flash.events.MouseEvent;\r\n\tstop(); // “wait”\n";

fn kept(s: &Session, layer: usize, key: usize) -> Option<(Language, String)> {
    s.doc.timeline(0).layers[layer].keyframes[key].script.as_ref().and_then(FrameScript::source).map(|x| (x.language, x.text.clone()))
}

#[test]
fn a_kept_script_replaces_actions_in_one_undo_step_and_lists_verbatim() {
    let mut s = Session::new(sample::interactive());
    let layer = s.doc.timeline(0).layers[0].id.0;
    let v = s.execute("script.set", &json!({"layer": layer, "frame": 0, "text": AS3})).unwrap();
    assert_eq!((v["language"].as_str(), v["lines"].as_u64(), v["replaced"].as_str()), (Some("actionscript3"), Some(2), Some("actions")));
    assert_eq!(kept(&s, 0, 0), Some((Language::ActionScript3, AS3.to_string())), "byte for byte");
    assert_eq!(s.undo_label(), Some("Set Frame Script"));
    // Changing the document's script language updates kept scripts in one undo step; new scripts
    // inherit it without a per-frame language parameter.
    assert!(s.execute("script.set", &json!({"layer": layer, "frame": 0, "language": "actionscript1or2"})).is_err());
    s.execute("script.set_language", &json!({"language": "actionscript1or2"})).unwrap();
    s.execute("script.set", &json!({"layer": layer, "frame": 0, "text": "stop();"})).unwrap();
    assert_eq!(kept(&s, 0, 0), Some((Language::ActionScript1or2, "stop();".into())));
    let list = s.execute("script.list", &json!({})).unwrap();
    assert_eq!(list["script_language"].as_str(), Some("actionscript1or2"));
    assert_eq!(list["frames"].as_array().map(Vec::len), Some(1));
    assert_eq!((list["frames"][0]["text"].as_str(), list["frames"][0]["scene"].as_u64(), list["frames"][0]["layer_name"].as_str()), (Some("stop();"), Some(0), Some("Actions")));
    assert!(s.execute("script.list", &json!({"text": false})).unwrap()["frames"][0].get("text").is_none());
    // `actions.list` shows it too (without the text), with the timeline's "a" marker source.
    let a = s.execute("actions.list", &json!({})).unwrap();
    assert!(a["frames"].as_array().unwrap().iter().any(|f| f["script"]["language"] == "actionscript1or2"), "{a}");
    // Undo goes back step by step, to the actions it replaced.
    for _ in 0..3 {
        s.undo().unwrap();
    }
    assert!(matches!(&s.doc.timeline(0).layers[0].keyframes[0].script, Some(FrameScript::Actions(a)) if a.len() == 1));
    // Clearing a kept script leaves actions alone; an empty text clears too.
    assert_eq!(s.execute("script.clear", &json!({"layer": layer, "frame": 0})).unwrap()["cleared"], 0);
    assert!(s.doc.timeline(0).layers[0].keyframes[0].script.is_some());
    s.execute("script.set", &json!({"layer": layer, "frame": 5, "text": "trace(1);"})).unwrap();
    assert_eq!(s.execute("script.set", &json!({"layer": layer, "frame": 5, "text": "  \n"})).unwrap()["cleared"], 1);
    assert!(s.doc.timeline(0).layers[0].keyframes[1].script.is_none());
}

#[test]
fn document_script_language_updates_all_scripts_normalizes_paste_and_infers_legacy_files() {
    let mut s = Session::new(sample::interactive());
    let layer = s.doc.timeline(0).layers[0].id.0;
    let sym = s.doc.library[0].id.0;
    let sym_layer = s.doc.library[0].timeline.layers[0].id.0;
    s.execute("script.set", &json!({"layer": layer, "frame": 0, "text": "stop();"})).unwrap();
    s.execute("script.set", &json!({"symbol": sym, "layer": sym_layer, "frame": 0, "text": "play();"})).unwrap();

    // Switching document language re-tags both scene and symbol scripts in one undo step.
    let res = s.execute("script.set_language", &json!({"language": "actionscript1or2"})).unwrap();
    assert_eq!((res["language"].as_str(), res["updated_scripts"].as_u64()), (Some("actionscript1or2"), Some(2)));
    assert_eq!(s.doc.script_language, Language::ActionScript1or2);
    assert_eq!(kept(&s, 0, 0), Some((Language::ActionScript1or2, "stop();".into())));
    assert_eq!(
        s.doc.library[0].timeline.layers[0].keyframes[0].script.as_ref().and_then(FrameScript::source).map(|x| x.language),
        Some(Language::ActionScript1or2)
    );
    // `script.check` defaults to the document's active script language.
    let chk = s.execute("script.check", &json!({"text": "stop();"})).unwrap();
    assert_eq!(chk["runs"], false, "AS1/2 script does not run in the AS3-subset player");

    // Legacy `.anicraft` JSON without top-level `script_language` infers `ActionScript1or2` from kept scripts.
    let mut raw: Value = serde_json::to_value(&s.doc).unwrap();
    raw.as_object_mut().unwrap().remove("script_language");
    let loaded: anicraft_doc::Document = serde_json::from_value(raw).unwrap();
    assert_eq!(loaded.script_language, Language::ActionScript1or2);

    // Pasting frames from an AS1/2 document into an AS3 document normalizes the pasted script's language.
    s.execute("timeline.copy_frames", &json!({"layer": layer, "from": 0, "to": 0})).unwrap();
    let mut dest = Session { frame_clipboard: s.frame_clipboard.clone(), ..Default::default() };
    assert_eq!(dest.doc.script_language, Language::ActionScript3);
    dest.execute("timeline.paste_frames", &json!({"frame": 0})).unwrap();
    assert_eq!(kept(&dest, 0, 0), Some((Language::ActionScript3, "stop();".into())));

    // Single undo restores both scripts and document language back to AS3.
    s.undo().unwrap();
    assert_eq!(s.doc.script_language, Language::ActionScript3);
    assert_eq!(kept(&s, 0, 0), Some((Language::ActionScript3, "stop();".into())));
}

#[test]
fn group_member_scripts_are_normalized_with_document_language() {
    use anicraft_doc::{Element, ElementId, Keyframe, Layer, LayerId, Timeline, actions::SourceScript};
    use std::sync::Arc;

    let mut doc = anicraft_doc::Document::default();
    let mut member_key = Keyframe::new(0, 1);
    member_key.script = Some(FrameScript::Source(Arc::new(SourceScript::new(Language::ActionScript1or2, "stop();"))));
    let mut member_layer = Layer::new(LayerId(doc.alloc_id()), "Inner");
    member_layer.keyframes = vec![Arc::new(member_key)];
    let group_id = ElementId(doc.alloc_id());
    let group = Element {
        id: group_id,
        name: String::new(),
        transform: Default::default(),
        color: Default::default(),
        kind: ElementKind::Group { members: Timeline { layers: vec![Arc::new(member_layer)] } },
    };
    let layer = Arc::make_mut(&mut doc.timeline_mut(0).layers[0]);
    Arc::make_mut(&mut layer.keyframes[0]).elements.push(Arc::new(group));

    // Legacy load infers AS1/2 from the nested group script.
    let mut raw: Value = serde_json::to_value(&doc).unwrap();
    raw.as_object_mut().unwrap().remove("script_language");
    let loaded: anicraft_doc::Document = serde_json::from_value(raw).unwrap();
    assert_eq!(loaded.script_language, Language::ActionScript1or2);

    // Changing the document language updates the nested group script too.
    let updated = doc.set_script_language(Language::ActionScript3);
    assert_eq!(updated, 1);
    let ElementKind::Group { members } = &doc.timeline(0).layers[0].keyframes[0].elements[0].kind else { panic!("expected group") };
    let lang = members.layers[0].keyframes[0].script.as_ref().and_then(FrameScript::source).map(|s| s.language);
    assert_eq!(lang, Some(Language::ActionScript3));
}

#[test]
fn bad_script_params_are_refused_whole() {
    let mut s = Session::new(sample::interactive());
    let layer = s.doc.timeline(0).layers[0].id.0;
    let before = s.doc.clone();
    for bad in [
        json!({}),
        json!({"layer": layer, "text": 5}),
        json!({"layer": layer, "text": "x", "language": "cobol"}),
        json!({"layer": layer, "text": "x".repeat(anicraft_doc::actions::MAX_SOURCE_BYTES + 1)}),
        json!({"layer": layer, "frame": 0, "language": "other"}),
        json!({"layer": u64::MAX, "text": "x"}),
        json!({"symbol": u64::MAX, "text": "x"}),
        json!({"layer": layer, "frame": 99_999, "text": "x"}),
    ] {
        assert!(s.execute("script.set", &bad).is_err(), "accepted {}", bad.to_string().chars().take(80).collect::<String>());
    }
    for bad in [json!({"class": "two words"}), json!({"class": "1x"}), json!({"class": "", "base": "Base"}), json!({"class": "Main", "base": "Base"}), json!({"symbol": u64::MAX, "class": "A"}), json!({})] {
        assert!(s.execute("script.set_class", &bad).is_err(), "accepted {bad}");
    }
    assert!(s.doc == before, "a refused command changes nothing");
}

#[test]
fn any_symbol_and_guide_layers_keep_scripts_and_classes() {
    let mut s = Session::new(sample::interactive());
    // A button: actions don't run there, but a script it came with is still kept.
    let button = s.doc.library.iter().find(|x| x.kind == SymbolKind::Button).unwrap().id.0;
    assert!(s.execute("actions.set", &json!({"symbol": button, "actions": [{"op": "stop"}]})).is_err());
    s.execute("script.set", &json!({"symbol": button, "text": "stop();"})).unwrap();
    assert!(s.doc.symbol(SymbolId(button)).unwrap().timeline.layers[0].keyframes[0].script.is_some());
    // A guide layer.
    s.execute("layer.select", &json!({"index": 0})).unwrap();
    s.execute("layer.set_type", &json!({"type": "guide"})).unwrap();
    assert_eq!(s.doc.timeline(0).layers[0].kind, LayerKind::Guide);
    s.execute("script.set", &json!({"frame": 0, "text": "// notes"})).unwrap();
    assert!(s.execute("actions.set", &json!({"frame": 0, "actions": [{"op": "stop"}]})).is_err(), "guides don't run actions");
    // Linkage classes and the document class.
    s.execute("script.set_class", &json!({"symbol": button, "class": "ui.PlayButton", "base": "flash.display.SimpleButton"})).unwrap();
    s.execute("script.set_class", &json!({"class": " com.example.Main "})).unwrap();
    let list = s.execute("script.list", &json!({})).unwrap();
    assert_eq!(list["document_class"], "com.example.Main");
    assert_eq!(list["classes"], json!([{"symbol": button, "name": "Play Button", "class": "ui.PlayButton", "base": "flash.display.SimpleButton"}]));
    assert_eq!(s.undo_label(), Some("Set Script Class"));
    s.execute("script.set_class", &json!({"symbol": button, "class": ""})).unwrap();
    assert!(s.doc.symbol(SymbolId(button)).unwrap().linkage.is_none());
}

/// A `.anicraft` text from its JSON, the path table first (as the reader streams it).
fn file(v: &Value) -> String {
    format!(r#"{{"format":{},"version":{},"paths":{},"document":{}}}"#, v["format"], v["version"], v["paths"], v["document"])
}

#[test]
fn kept_scripts_survive_the_file_and_hostile_ones_are_dropped_whole() {
    let mut s = Session::new(sample::interactive());
    let layer = s.doc.timeline(0).layers[0].id.0;
    let spinner = s.doc.library.iter().find(|x| x.kind == SymbolKind::MovieClip).unwrap().id.0;
    s.execute("script.set", &json!({"layer": layer, "frame": 0, "text": AS3})).unwrap();
    s.execute("script.set_class", &json!({"symbol": spinner, "class": "Spinner", "base": "flash.display.MovieClip"})).unwrap();
    s.execute("script.set_class", &json!({"class": "Main"})).unwrap();
    let text = format::to_json(&s.doc).unwrap();
    let mut v: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["document"]["scenes"][0]["timeline"]["layers"][0]["keyframes"][0]["script"], json!({"source": {"language": "actionscript3", "text": AS3}}));
    assert_eq!(v["document"]["document_class"], "Main");
    let back = format::from_json(&text).unwrap();
    assert!(back == s.doc, "the file opens as the same document");
    // A file from before (no fields) opens with none; the version didn't change.
    let mut old = v.clone();
    old["document"].as_object_mut().unwrap().remove("document_class");
    let d = format::from_json(&file(&old)).unwrap();
    assert!(d.document_class.is_empty());
    assert_eq!(v["version"], 3);
    // Hostile: an empty script, one too long, a class that isn't a name, an unknown language.
    let script = &mut v["document"]["scenes"][0]["timeline"]["layers"][0]["keyframes"];
    script[0]["script"] = json!({"source": {"language": "other", "text": ""}});
    script[1]["script"] = json!({"source": {"text": "x".repeat(anicraft_doc::actions::MAX_SOURCE_BYTES + 1)}});
    v["document"]["document_class"] = json!("not a class");
    let sym = v["document"]["library"].as_array_mut().unwrap().iter_mut().find(|x| x["id"] == spinner).unwrap();
    sym["linkage"] = json!({"class": "a..b"});
    let d = format::from_json(&file(&v)).unwrap();
    assert!(d.timeline(0).layers[0].keyframes[0].script.is_none() && d.timeline(0).layers[0].keyframes[1].script.is_none());
    assert!(d.document_class.is_empty() && d.symbol(SymbolId(spinner)).unwrap().linkage.is_none());
    v["document"]["scenes"][0]["timeline"]["layers"][0]["keyframes"][2]["script"] = json!({"source": {"language": "cobol", "text": "x"}});
    assert!(format::from_json(&file(&v)).is_err(), "an unknown language is a malformed file, as an unknown action is");
}

#[test]
fn scripts_in_the_subset_run_and_the_rest_are_kept_and_said_so() {
    let mut s = Session::new(sample::interactive());
    let layer = s.doc.timeline(0).layers[0].id.0;
    // A script that stops the movie and traces, on the show keyframe instead of its actions.
    let v = s.execute("script.set", &json!({"layer": layer, "frame": 1, "text": "trace(\"xyzzy-\" + 1); stop();"})).unwrap();
    assert_eq!((v["runs"].as_bool(), v["problems"].as_array().map(Vec::len)), (Some(true), Some(0)), "{v}");
    let v = s.execute("control.test_movie", &json!({"frames": 20, "events": [{"tick": 2, "type": "click", "x": 640, "y": 400}]})).unwrap();
    let lines: Vec<&str> = v["output"].as_array().unwrap().iter().filter_map(|l| l["line"].as_str()).collect();
    assert_eq!(lines.first().copied(), Some("Frame script runs: Scene 1 › Actions, frame 2"), "{lines:?}");
    assert!(lines.contains(&"xyzzy-1"), "{lines:?}");
    assert!(v["state"]["frame"].as_u64().unwrap() < 10 && v["state"]["playing"] == false, "it stopped: {}", v["state"]);
    // The HTML export runs it too, as the same actions.
    let out = anicraft_render::html::to_html(&s.doc, &anicraft_render::html::HtmlOptions::default()).unwrap();
    assert!(out.html.contains("xyzzy-") && !out.report.keys().any(|k| k.starts_with("kept frame scripts")), "{:?}", out.report);
    // One outside the subset doesn't run at all, and Test Movie says where and why.
    let v = s.execute("script.set", &json!({"layer": layer, "frame": 1, "text": "stop();
var n:int = 1; switch (n) { }"})).unwrap();
    assert_eq!(v["runs"], false);
    assert_eq!(v["problems"][0], json!({"line": 2, "column": 16, "message": "`switch` statements aren't supported yet"}));
    let v = s.execute("control.test_movie", &json!({"frames": 20, "events": [{"tick": 2, "type": "click", "x": 640, "y": 400}]})).unwrap();
    assert_eq!(v["output"][0]["line"], "Frame script not run: Scene 1 › Actions, frame 2: line 2, column 16: `switch` statements aren't supported yet");
    assert!(v["state"]["frame"].as_u64().unwrap() > 10, "it played on: {}", v["state"]);
    let out = anicraft_render::html::to_html(&s.doc, &anicraft_render::html::HtmlOptions::default()).unwrap();
    assert!(out.report.keys().any(|k| k.starts_with("kept frame scripts")), "{:?}", out.report);
    assert!(!out.html.contains("var n:int"), "a kept script's text isn't exported");
    let list = s.execute("script.list", &json!({"text": false})).unwrap();
    assert_eq!((list["frames"][0]["runs"].as_bool(), list["frames"][0]["problems"][0]["line"].as_u64()), (Some(false), Some(2)));
    // Plug-ins may read and write kept scripts, as they may actions.
    for id in ["script.set", "script.clear", "script.list", "script.set_class", "script.check"] {
        assert!(crate::cmds_plugin::plugin_may_call(id).is_ok(), "{id}");
    }
}

#[test]
fn script_check_says_what_a_text_would_do_and_changes_nothing() {
    let mut s = Session::new(sample::interactive());
    let before = s.doc.clone();
    let v = s.execute("script.check", &json!({"text": "stop();
btn.addEventListener(MouseEvent.CLICK, go);
function go(e:MouseEvent):void { gotoAndPlay(\"run\"); }
navigateToURL(new URLRequest(\"x\"));"})).unwrap();
    assert_eq!(v["runs"], true);
    assert_eq!(v["steps"], 3);
    assert_eq!(v["program"]["body"][1]["s"], "listen");
    assert_eq!(v["program"]["body"][1]["at"]["path"], "btn");
    assert_eq!(v["program"]["functions"][0]["name"], "go");
    assert_eq!(v["notes"][0]["line"], 4);
    // Names from other frames are listed; the text alone can't say whether they are there.
    let v = s.execute("script.check", &json!({"text": "score += bonus(2);"})).unwrap();
    assert_eq!((v["runs"].as_bool(), v["uses"].clone()), (Some(true), json!([{"name": "score", "line": 1, "column": 1, "call": false}, {"name": "bonus", "line": 1, "column": 10, "call": true}])));
    let v = s.execute("script.check", &json!({"text": "stop();", "language": "actionscript1or2"})).unwrap();
    assert_eq!((v["runs"].as_bool(), v["problems"][0]["line"].as_u64()), (Some(false), Some(0)));
    assert!(s.execute("script.check", &json!({})).is_err());
    assert!(s.doc == before && s.undo_label().is_none());
}

#[test]
fn scripts_link_through_their_timeline_and_test_movie_plays_keys() {
    let mut s = Session::new(sample::interactive());
    let layer = s.doc.timeline(0).layers[0].id.0;
    // Frame 2 uses a variable and a function that no frame declares yet: it doesn't run.
    let v = s.execute("script.set", &json!({"layer": layer, "frame": 1, "text": "stop();\nstage.addEventListener(KeyboardEvent.KEY_DOWN, onKey);\nfunction onKey(e:KeyboardEvent):void { hits++; trace(\"key \" + e.keyCode + \" \" + hits + \" \" + Math.floor(Math.random() * 1000)); }"})).unwrap();
    assert_eq!(v["runs"], false, "{v}");
    assert_eq!(v["problems"][0]["message"], "`hits` isn't a variable of this timeline (declare it with `var` in one of its frame scripts)");
    let out = s.execute("control.test_movie", &json!({"frames": 5})).unwrap();
    assert!(out["output"][0]["line"].as_str().unwrap().starts_with("Frame script not run: Scene 1 › Actions, frame 2: line 3"), "{}", out["output"]);
    // Declaring it on frame 1 links frame 2.
    s.execute("script.set", &json!({"layer": layer, "frame": 0, "text": "var hits:int = 0;"})).unwrap();
    let list = s.execute("script.list", &json!({"text": false})).unwrap();
    assert!(list["frames"].as_array().unwrap().iter().all(|f| f["runs"] == true), "{list}");
    let play = |s: &mut Session, seed: u64| {
        let v = s.execute("control.test_movie", &json!({"frames": 6, "seed": seed, "events": [{"tick": 3, "type": "key_down", "key": "LEFT"}, {"tick": 4, "type": "key", "key": "a"}, {"tick": 5, "type": "key_down", "key": 32}]})).unwrap();
        v["output"].as_array().unwrap().iter().filter_map(|l| l["line"].as_str().map(str::to_string)).filter(|l| l.starts_with("key ")).collect::<Vec<_>>()
    };
    let a = play(&mut s, 1);
    assert_eq!(a.len(), 3, "{a:?}");
    assert!(a[0].starts_with("key 37 1 ") && a[1].starts_with("key 65 2 ") && a[2].starts_with("key 32 3 "), "{a:?}");
    assert_eq!(play(&mut s, 1), a, "the same seed plays the same");
    assert_ne!(play(&mut s, 2), a, "another seed draws other numbers");
    for bad in [json!({"tick": 1, "type": "key_down"}), json!({"tick": 1, "type": "key_down", "key": 0}), json!({"tick": 1, "type": "key_up", "key": "WIGGLE"})] {
        assert!(s.execute("control.test_movie", &json!({"events": [bad]})).is_err());
    }
}

/// Dynamic and input text fields (ADR 0066), end to end through commands: Text type, instance
/// names, the file format, and a headless Test Movie that types into a field.
#[test]
fn text_fields_are_made_named_saved_and_typed_into() {
    if anicraft_text::Fonts::get().families().is_empty() {
        return; // A computer without fonts: the player tests cover fields with a test layout.
    }
    let mut s = Session::default();
    let ok = |s: &mut Session, id: &str, p: Value| s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"));
    ok(&mut s, "text.create", json!({"text": "0", "x": 20, "y": 20, "size": 20}));
    assert!(s.execute("instance.set_name", &json!({"name": "score_txt"})).unwrap_err().to_string().contains("static text has no instance name"));
    assert!(s.execute("text.field", &json!({"type": "dynamic", "lines": "password"})).unwrap_err().to_string().contains("only input text"));
    ok(&mut s, "text.field", json!({"type": "dynamic", "width": 200, "border": true}));
    ok(&mut s, "instance.set_name", json!({"name": "score_txt"}));
    let field = |s: &Session, name: &str| s.doc.timeline(0).layers[0].keyframes[0].elements.iter().find(|e| e.name == name).cloned().unwrap();
    let ElementKind::Text(t) = &field(&s, "score_txt").kind else { panic!("text") };
    assert_eq!((t.kind(), t.box_width), (anicraft_doc::TextKind::Dynamic, 200.0));
    assert!(t.outline.bounds().min.x >= anicraft_doc::FIELD_GUTTER - 0.5, "the text sits inside the gutter");
    // An empty input field, with a script reading it when Enter is pressed.
    ok(&mut s, "text.create", json!({"text": "", "type": "input", "x": 20, "y": 80, "size": 20}));
    ok(&mut s, "text.field", json!({"width": 200, "height": 30, "max_chars": 5}));
    ok(&mut s, "instance.set_name", json!({"name": "name_txt"}));
    ok(&mut s, "script.set", json!({"frame": 0, "text": "stop();\nstage.addEventListener(KeyboardEvent.KEY_DOWN, k);\nfunction k(e:KeyboardEvent):void { if (e.keyCode == Keyboard.ENTER) { score_txt.text = \"Hi \" + name_txt.text; trace(name_txt.length); } }"}));
    // Saved and opened again, the fields are the same.
    let dir = std::env::temp_dir().join(format!("anicraft-fields-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("fields.anicraft");
    ok(&mut s, "file.save", json!({"path": file.display().to_string()}));
    let mut back = Session::default();
    ok(&mut back, "file.open", json!({"path": file.display().to_string()}));
    assert_eq!(field(&back, "name_txt").kind, field(&s, "name_txt").kind);
    std::fs::remove_dir_all(&dir).ok();
    // Headless Test Movie: click the input field, type past its limit, press Enter.
    let v = ok(&mut back, "control.test_movie", json!({"frames": 3, "events": [{"tick": 1, "type": "click", "x": 40, "y": 92}, {"tick": 1, "type": "text", "text": "Adalovelace"}, {"tick": 2, "type": "key", "key": "ENTER"}]}));
    let fields = v["state"]["fields"].as_array().unwrap();
    let text_of = |n: &str| fields.iter().find(|f| f["name"] == n).map(|f| f["text"].clone()).unwrap();
    assert_eq!(text_of("name_txt"), "Adalo", "at most 5 characters");
    assert_eq!(text_of("score_txt"), "Hi Adalo");
    assert!(v["output"].as_array().unwrap().iter().any(|l| l["line"] == "5"), "{}", v["output"]);
    assert!(back.execute("control.test_movie", &json!({"events": [{"type": "text"}]})).is_err());
    // Plug-ins may set text types (document content, like the rest of text.*).
    assert!(crate::cmds_plugin::plugin_may_call("text.field").is_ok());
}

/// The rest of the text-field API (ADR 0107), end to end through commands: `htmlText` laid out
/// in its colours with this computer's fonts, change events from scripts and from the action
/// list, `maxChars` and `restrict`, in a headless Test Movie.
#[test]
fn html_text_change_events_and_limits_run_in_test_movie() {
    if anicraft_text::Fonts::get().families().is_empty() {
        return;
    }
    let mut s = Session::default();
    let ok = |s: &mut Session, id: &str, p: Value| s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"));
    ok(&mut s, "text.create", json!({"text": "0", "type": "dynamic", "x": 20, "y": 20, "size": 20}));
    ok(&mut s, "text.field", json!({"width": 300, "height": 60, "lines": "multiline"}));
    ok(&mut s, "instance.set_name", json!({"name": "out_txt"}));
    let input = ok(&mut s, "text.create", json!({"text": "", "type": "input", "x": 20, "y": 100, "size": 20}))["element"].as_u64().unwrap();
    ok(&mut s, "text.field", json!({"width": 200, "height": 30}));
    ok(&mut s, "instance.set_name", json!({"name": "name_txt"}));
    // The action list's change event: only on input fields, one undo step, listed, cleared.
    let steps = s.history().undo_len();
    let v = ok(&mut s, "actions.set", json!({"element": input, "event": "change", "actions": [{"op": "trace", "message": "edited"}]}));
    assert_eq!((v["event"].as_str(), v["actions"].as_u64()), (Some("change"), Some(1)));
    assert_eq!(s.history().undo_len(), steps + 1);
    let list = ok(&mut s, "actions.list", json!({}));
    assert!(list["instances"].as_array().unwrap().iter().any(|i| i["element"] == input && i["events"][0]["event"] == "change" && i["field"] == "input"), "{list}");
    let dynamic = s.doc.timeline(0).layers[0].keyframes[0].elements.iter().find(|e| e.name == "out_txt").unwrap().id.0;
    assert!(s.execute("actions.set", &json!({"element": dynamic, "event": "change", "actions": []})).unwrap_err().to_string().contains("only input text fields"));
    assert_eq!(ok(&mut s, "actions.clear", json!({"element": input, "event": "change"}))["cleared"], 1);
    s.undo().unwrap();
    ok(&mut s, "script.set", json!({"frame": 0, "text": "stop();\nvar n:int = 0;\nout_txt.htmlText = \"<p align=\\\"center\\\">Type <b>your</b> <font color=\\\"#cc0000\\\" size=\\\"28\\\">NAME</font></p>\";\nname_txt.maxChars = 6;\nname_txt.restrict = \"A-Z\";\nname_txt.addEventListener(Event.CHANGE, onChange);\nfunction onChange(e:Event):void { n++; out_txt.htmlText = \"<i>\" + e.target.text + \"</i> (\" + n + \")\"; }\ntrace(out_txt.htmlText);"}));
    // The file keeps it all.
    let saved = crate::format::to_json(&s.doc).unwrap();
    assert_eq!(crate::format::from_json(&saved).unwrap(), s.doc);
    // The first frame: styled text, read back as HTML in the subset.
    let v = ok(&mut s, "control.test_movie", json!({"frames": 1}));
    let line = v["output"].as_array().unwrap().iter().map(|l| l["line"].as_str().unwrap_or("").to_string()).find(|l| l.starts_with("<p")).expect("htmlText traced");
    assert!(line.starts_with("<p align=\"center\"><font face=") && line.contains("<b>your</b>") && line.contains("size=\"28\" color=\"#cc0000\">NAME</font></p>"), "{line}");
    // Typing: lower case and digits are refused, six capitals at most, one change per edit.
    let v = ok(&mut s, "control.test_movie", json!({"frames": 3, "events": [{"tick": 1, "type": "click", "x": 40, "y": 112}, {"tick": 1, "type": "text", "text": "aB1cDEFGHIJ"}]}));
    let fields = v["state"]["fields"].as_array().unwrap();
    let text_of = |n: &str| fields.iter().find(|f| f["name"] == n).map(|f| f["text"].clone()).unwrap();
    assert_eq!(text_of("name_txt"), "BDEFGH");
    assert_eq!(text_of("out_txt"), "BDEFGH (6)", "six edits, six events");
    let edited = v["output"].as_array().unwrap().iter().filter(|l| l["line"] == "edited").count();
    assert_eq!(edited, 6, "the action list's change event ran with each: {}", v["output"]);
    // The look a styled field gets: one piece per colour, laid out by the engine's fonts.
    let block = match &s.doc.timeline(0).layers[0].keyframes[0].elements.iter().find(|e| e.name == "out_txt").unwrap().kind {
        ElementKind::Text(t) => t.clone(),
        _ => panic!("text"),
    };
    let parsed = anicraft_doc::html_text::parse("black <font color=\"#ff0000\">red</font> <b>bold</b>", &block.char_style(), &block.para_style());
    let look = crate::player::field_look(&block, &parsed.text, Some(&parsed.styles)).expect("laid out");
    assert_eq!(look.pieces.len(), 2, "black and red");
    assert!(look.pieces[1].0.r > 0.9 && look.pieces[1].0.g < 0.1);
    let plain = crate::player::field_look(&block, &parsed.text, None).unwrap();
    assert!(plain.pieces.is_empty(), "one colour draws as one outline, as before");
    assert!(look.outline != plain.outline, "the bold run has its own glyphs");
    // Hostile HTML never reaches the layout as markup or stops the movie.
    ok(&mut s, "script.set", json!({"frame": 0, "text": "out_txt.htmlText = \"<script>x</script><a href=\\\"javascript:1\\\">a</a><font size=\\\"1e99\\\">b</font>\" + \"<b>\";\ntrace(out_txt.text);"}));
    let v = ok(&mut s, "control.test_movie", json!({"frames": 1}));
    assert!(v["output"].as_array().unwrap().iter().any(|l| l["line"] == "ab"), "{}", v["output"]);
}

/// Embedded glyphs (ADR 0107) through the commands: `text.field {embed}` keeps each character
/// once, the HTML export carries the outlines where the font's licence allows and says what it
/// did, and a document without embedded characters exports exactly as before.
#[test]
fn fields_embed_glyph_outlines_in_the_html_export() {
    if anicraft_text::Fonts::get().families().is_empty() {
        return;
    }
    let mut s = Session::default();
    let ok = |s: &mut Session, id: &str, p: Value| s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"));
    ok(&mut s, "text.create", json!({"text": "Score: 0", "type": "dynamic", "x": 20, "y": 20, "size": 20}));
    ok(&mut s, "instance.set_name", json!({"name": "score_txt"}));
    ok(&mut s, "script.set", json!({"frame": 0, "text": "score_txt.text = \"Score: 12\";"}));
    let dir = std::env::temp_dir().join(format!("anicraft-embed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let page = |s: &mut Session, name: &str| {
        let file = dir.join(name);
        let v = s.execute("file.export_html", &json!({"path": file.display().to_string()})).unwrap();
        (v, std::fs::read_to_string(&file).unwrap())
    };
    let (before, html) = page(&mut s, "plain.html");
    assert!(!html.contains("\"fonts\":") && before["fonts"].as_array().is_some_and(Vec::is_empty), "{before}");
    // Characters to embed: each once, controls dropped; one undo step; saved with the field.
    let steps = s.history().undo_len();
    ok(&mut s, "text.field", json!({"embed": "Score: 0123456789 Score\u{7}"}));
    assert_eq!(s.history().undo_len(), steps + 1);
    let field = |s: &Session| match &s.doc.timeline(0).layers[0].keyframes[0].elements[0].kind {
        ElementKind::Text(t) => t.field.clone().unwrap(),
        _ => panic!("text"),
    };
    assert_eq!(field(&s).embed, "Score: 0123456789");
    let saved = crate::format::to_json(&s.doc).unwrap();
    assert_eq!(crate::format::from_json(&saved).unwrap(), s.doc);
    assert!(s.execute("text.field", &json!({"embed": "x".repeat(anicraft_doc::MAX_EMBED_CHARS * 4 + 1)})).is_err());
    let (v, html) = page(&mut s, "embedded.html");
    let rows = v["fonts"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{v}");
    match rows[0]["state"].as_str().unwrap() {
        // The usual case: the outlines are in the page, and the report counts them.
        "embedded" => {
            let n = rows[0]["glyphs"].as_u64().unwrap();
            assert!((10..=17).contains(&n), "{v}");
            assert!(html.contains("\"fonts\":[{"), "the page carries the face");
            assert!(v["notes"].as_object().unwrap().iter().any(|(k, c)| k.starts_with("glyph outlines embedded") && c.as_u64() == Some(n)), "{v}");
            assert!(html.len() > before["bytes"].as_u64().unwrap() as usize, "the glyphs add to the page");
        }
        // A computer whose default face forbids embedding: nothing embedded, and it says so.
        other => {
            assert!(!html.contains("\"fonts\":"), "{other}");
            assert!(v["notes"].as_object().unwrap().keys().any(|k| k.contains("licence") || k.contains("installed")), "{v}");
        }
    }
    // An input field's embedded characters are noted, not used: the browser draws what is typed.
    ok(&mut s, "text.field", json!({"type": "input"}));
    let (v, _) = page(&mut s, "input.html");
    assert!(v["fonts"].as_array().unwrap().is_empty() && v["notes"].as_object().unwrap().keys().any(|k| k.starts_with("input fields with characters to embed")), "{v}");
    // A font that isn't on this computer is never swapped for another face's glyphs.
    ok(&mut s, "text.field", json!({"type": "dynamic"}));
    let mut doc = s.doc.clone();
    {
        let l = std::sync::Arc::make_mut(&mut std::sync::Arc::make_mut(&mut doc.scenes[0]).timeline.layers[0]);
        let k = std::sync::Arc::make_mut(&mut l.keyframes[0]);
        if let ElementKind::Text(t) = &mut std::sync::Arc::make_mut(&mut k.elements[0]).kind {
            std::sync::Arc::make_mut(t).font = "No Such Family 12345".into();
        }
    }
    let e = crate::embed::embedded_faces(&doc);
    assert!(e.faces.is_empty() && e.summary[0]["state"] == "not installed", "{:?}", e.summary);
    std::fs::remove_dir_all(&dir).ok();
}

fn sources(s: &Session) -> Vec<(Language, String)> {
    let mut out = Vec::new();
    for tl in s.doc.scenes.iter().map(|sc| &sc.timeline).chain(s.doc.library.iter().map(|sy| &sy.timeline)) {
        for l in &tl.layers {
            for k in &l.keyframes {
                if let Some(src) = k.script.as_ref().and_then(FrameScript::source) {
                    out.push((src.language, src.text.clone()));
                }
            }
        }
    }
    out
}

/// The `n` characters of `line_text` starting at the reported column.
fn at_column(hit: &Value, n: usize) -> String {
    let line = hit["line_text"].as_str().unwrap();
    let col = hit["column"].as_u64().unwrap() as usize;
    assert!(col >= 1, "{hit}");
    line.chars().skip(col - 1).take(n).collect()
}

#[test]
fn find_lists_source_scripts_in_document_order_with_character_columns() {
    let cmds = crate::commands();
    assert!(cmds.iter().any(|c| c.id == "script.find" && !c.menu.is_empty() && !c.mutates));
    assert!(cmds.iter().any(|c| c.id == "script.replace_all" && c.menu.is_empty() && c.mutates));

    let mut s = Session::new(sample::interactive());
    let layer = s.doc.timeline(0).layers[0].id.0;
    // Action lists are not scripts, and neither is a plug-in entry.
    assert_eq!(s.execute("script.find", &json!({"text": "stop"})).unwrap()["total"], 0);
    s.execute("actions.set", &json!({"plugin": "missing.plugin", "entry": "main", "layer": layer, "frame": 35})).unwrap();
    assert_eq!(s.execute("script.find", &json!({"text": "missing"})).unwrap()["total"], 0);
    assert!(s.execute("script.find", &json!({"text": ""})).is_err());
    assert!(s.execute("script.find", &json!({})).is_err());

    let steps = s.history().undo_len();
    s.execute("script.set", &json!({"layer": layer, "frame": 0, "text": "stop(); stop();\nnext();\nstop();"})).unwrap();
    let spinner = s.doc.library.iter().find(|x| x.name == "Spinner").unwrap();
    let (symbol, sym_layer) = (spinner.id.0, spinner.timeline.layers[0].id.0);
    s.execute("script.set", &json!({"symbol": symbol, "layer": sym_layer, "frame": 12, "text": "éstop();"})).unwrap();
    assert_eq!(s.history().undo_len(), steps + 2, "finding changes nothing; the two script.set steps are the history");

    let v = s.execute("script.find", &json!({"text": "stop"})).unwrap();
    let matches = v["matches"].as_array().unwrap();
    assert_eq!(v["total"].as_u64(), Some(matches.len() as u64));
    assert!(matches.len() > 1);
    assert!(matches.iter().all(|m| m.get("scene").is_some() != m.get("symbol").is_some()));
    let scene_at = matches.iter().position(|m| m.get("scene").is_some()).unwrap();
    let symbol_at = matches.iter().position(|m| m.get("symbol").is_some()).unwrap();
    assert!(scene_at < symbol_at, "scenes are listed before symbols: {matches:?}");
    assert!(matches.iter().filter(|m| m.get("scene").is_some()).all(|m| m["frame"] == 0));
    assert!(matches.iter().filter(|m| m.get("symbol").is_some()).all(|m| m["frame"] == 12 && m["symbol"] == symbol));

    let scene_hits: Vec<(u64, u64)> = matches.iter().filter(|m| m.get("scene").is_some()).map(|m| (m["line"].as_u64().unwrap(), m["column"].as_u64().unwrap())).collect();
    let mut ordered = scene_hits.clone();
    ordered.sort();
    assert_eq!(scene_hits, ordered, "matches in one script run down the text: {scene_hits:?}");
    let first_line = scene_hits[0].0;
    let on_first: Vec<u64> = scene_hits.iter().filter(|(l, _)| *l == first_line).map(|(_, c)| *c).collect();
    assert!(on_first.len() >= 2 && on_first[1] > on_first[0], "two matches on one line keep their order: {scene_hits:?}");
    assert!(scene_hits.iter().any(|(l, _)| *l > first_line), "a later line is a later match");
    assert!(matches.iter().filter(|m| m.get("scene").is_some()).all(|m| at_column(m, 4) == "stop"));

    let wide = matches.iter().find(|m| m["line_text"].as_str().unwrap().contains('é')).unwrap();
    let line = wide["line_text"].as_str().unwrap();
    let col = wide["column"].as_u64().unwrap() as usize;
    assert!(col - 1 < line.find("stop").unwrap(), "a column counts characters, so a multibyte prefix is one column: {wide}");
    assert_eq!(at_column(wide, 4), "stop");
}

#[test]
fn whole_word_and_match_case_drop_matches_the_looser_search_keeps() {
    let mut s = Session::new(sample::interactive());
    let layer = s.doc.timeline(0).layers[0].id.0;
    s.execute("script.set", &json!({"layer": layer, "frame": 0, "text": "stoppable();\nStop(); stop();"})).unwrap();
    let plain = s.execute("script.find", &json!({"text": "stop"})).unwrap();
    let word = s.execute("script.find", &json!({"text": "stop", "whole_word": true})).unwrap();
    let plain_n = plain["total"].as_u64().unwrap();
    let word_n = word["total"].as_u64().unwrap();
    assert!(word_n < plain_n && word_n >= 1, "whole word is a narrower search: {plain_n} vs {word_n}");
    for hit in word["matches"].as_array().unwrap() {
        assert!(at_column(hit, 4).eq_ignore_ascii_case("stop"), "{hit}");
        let line = hit["line_text"].as_str().unwrap();
        let col = hit["column"].as_u64().unwrap() as usize;
        let after: String = line.chars().skip(col - 1 + 4).take(1).collect();
        assert!(after.chars().all(|c| !c.is_alphanumeric() && c != '_'), "the hit is not a prefix of a longer word: {hit}");
    }
    let cased = s.execute("script.find", &json!({"text": "Stop", "match_case": true})).unwrap();
    assert!(cased["total"].as_u64().unwrap() < plain_n);
    assert!(cased["matches"].as_array().unwrap().iter().all(|m| at_column(m, 4) == "Stop"));
    assert!(plain["matches"].as_array().unwrap().iter().any(|m| at_column(m, 4) == "stop"), "without match case the other spelling is found too");
}

#[test]
fn replace_all_is_one_undo_and_does_not_search_what_it_inserts() {
    let mut s = Session::new(sample::interactive());
    let layer = s.doc.timeline(0).layers[0].id.0;
    s.execute("script.set", &json!({"layer": layer, "frame": 0, "text": "stop();"})).unwrap();
    let spinner = s.doc.library.iter().find(|x| x.name == "Spinner").unwrap();
    let (symbol, sym_layer) = (spinner.id.0, spinner.timeline.layers[0].id.0);
    s.execute("script.set", &json!({"symbol": symbol, "layer": sym_layer, "frame": 0, "text": "stop();"})).unwrap();
    s.execute("script.set_language", &json!({"language": "other"})).unwrap();

    let found = s.execute("script.find", &json!({"text": "stop"})).unwrap()["total"].as_u64().unwrap();
    assert!(found >= 2);
    let before = sources(&s);
    let steps = s.history().undo_len();
    let v = s.execute("script.replace_all", &json!({"text": "stop", "replacement": "halt"})).unwrap();
    assert_eq!(v["replaced"].as_u64(), Some(found));
    assert_eq!(v["skipped"].as_u64(), Some(0));
    assert_eq!(s.history().undo_len(), steps + 1, "every script changes in the one step");
    assert_eq!(s.execute("script.find", &json!({"text": "stop"})).unwrap()["total"], 0);
    assert_eq!(s.execute("script.find", &json!({"text": "halt"})).unwrap()["total"].as_u64(), Some(found));
    assert!(sources(&s).iter().all(|(_, t)| t.contains("halt")));
    assert!(sources(&s).iter().all(|(lang, _)| *lang == Language::Other), "a script keeps its language");
    s.undo().unwrap();
    assert_eq!(sources(&s), before);

    // Inserting the needle does not replace that insertion too.
    s.execute("script.set", &json!({"layer": layer, "frame": 0, "text": "q;"})).unwrap();
    let grew = s.execute("script.replace_all", &json!({"text": "q", "replacement": "qQ"})).unwrap();
    assert_eq!(grew["replaced"].as_u64(), Some(1));
    let text = sources(&s).into_iter().find(|(_, t)| t.contains('q')).unwrap().1;
    assert_eq!(text, "qQ;", "one extra character, not a second pass over the Q");
    s.execute("script.set", &json!({"layer": layer, "frame": 0, "text": "stop();"})).unwrap();
    s.execute("script.replace_all", &json!({"text": "stop", "replacement": "$1"})).unwrap();
    assert!(sources(&s).iter().any(|(_, t)| t.contains("$1")), "a dollar in the replacement stays as written");

    s.execute("script.set", &json!({"layer": layer, "frame": 0, "text": "stop();"})).unwrap();
    let steps = s.history().undo_len();
    let cleared = s.execute("script.replace_all", &json!({"text": "stop();", "replacement": ""})).unwrap();
    assert!(cleared["replaced"].as_u64().unwrap() >= 1);
    assert!(sources(&s).iter().all(|(_, t)| t != "stop();"));
    assert_eq!(s.history().undo_len(), steps + 1);
    s.undo().unwrap();
    assert!(sources(&s).iter().any(|(_, t)| t == "stop();"));

    let idle = s.history().undo_len();
    let none = s.execute("script.replace_all", &json!({"text": "no-such-token", "replacement": "x"})).unwrap();
    assert_eq!((none["replaced"].as_u64(), s.history().undo_len()), (Some(0), idle));
    assert!(s.execute("script.replace_all", &json!({"text": "stop"})).is_err());
}

// ----- find and replace in the open script (#728) ----------------------------------------------

/// The one script's text on the active layer at `frame`.
fn text_at(s: &Session, frame: u32) -> Option<String> {
    s.doc.timeline(0).layers[0].keyframe_at(frame).and_then(|k| k.script.as_ref()).and_then(FrameScript::source).map(|x| x.text.clone())
}

#[test]
fn find_in_searches_one_script_with_characters_and_regex_options() {
    let cmds = crate::commands();
    let spec = |id: &str| cmds.iter().find(|c| c.id == id).expect(id);
    assert_eq!((spec("script.find_in").menu, spec("script.find_in").mutates), ("Edit", false));
    assert!(spec("script.find_next").menu.is_empty() && !spec("script.find_next").mutates);
    assert!(spec("script.find_prev").menu.is_empty() && !spec("script.find_prev").mutates);
    assert!(spec("script.replace_in").menu.is_empty() && spec("script.replace_in").mutates);

    let mut s = Session::new(sample::interactive());
    let layer = s.doc.timeline(0).layers[0].id.0;
    s.execute("script.set", &json!({"layer": layer, "frame": 0, "text": "stop();\nStop(); stoppable();\néstop();"})).unwrap();
    // Another script holds the same text: only the named keyframe is searched.
    s.execute("script.set", &json!({"layer": layer, "frame": 1, "text": "stop(); stop();"})).unwrap();
    let steps = s.history().undo_len();
    let here = json!({"layer": layer, "frame": 0});
    let find = |s: &mut Session, p: Value| {
        let mut q = here.clone();
        q.as_object_mut().unwrap().extend(p.as_object().unwrap().clone());
        s.execute("script.find_in", &q).unwrap()
    };

    let plain = find(&mut s, json!({"text": "stop"}));
    assert_eq!(plain["total"].as_u64(), Some(4), "{plain}");
    assert!(plain["matches"].as_array().unwrap().iter().all(|m| {
        let a = m["start"].as_u64().unwrap() as usize;
        let b = m["end"].as_u64().unwrap() as usize;
        b - a == 4
    }));
    // Columns count characters, not bytes: the é before the match is one column.
    let after_e = plain["matches"].as_array().unwrap().iter().find(|m| m["line"] == 3).expect("the line with é");
    assert_eq!(after_e["column"].as_u64(), Some(2), "the é before the match is one column: {after_e}");
    assert_eq!(after_e["end"].as_u64().unwrap() - after_e["start"].as_u64().unwrap(), 4, "characters, as the é shows");

    let word = find(&mut s, json!({"text": "stop", "whole_word": true}));
    assert!(word["total"].as_u64().unwrap() < plain["total"].as_u64().unwrap(), "whole word drops stoppable: {word}");
    let cased = find(&mut s, json!({"text": "Stop", "match_case": true}));
    assert!(cased["matches"].as_array().unwrap().iter().all(|m| m["line"] == 2), "only the exact spelling: {cased}");

    // A regular expression is a pattern; without `regex` the same text is literal.
    let pattern = find(&mut s, json!({"text": "st.p\\(", "regex": true}));
    assert_eq!(pattern["total"].as_u64(), Some(3), "{pattern}");
    let literal = find(&mut s, json!({"text": "st.p\\(", "regex": false}));
    assert_eq!(literal["total"].as_u64(), Some(0), "without regex, every character matches itself");
    let bad = s.execute("script.find_in", &json!({"layer": layer, "frame": 0, "text": "(", "regex": true}));
    assert!(bad.is_err(), "an invalid pattern is refused, not a panic");
    assert!(s.execute("script.find_in", &json!({"layer": layer, "frame": 0, "text": ""})).is_err());
    assert_eq!(s.history().undo_len(), steps, "finding changes nothing");
    assert_eq!(text_at(&s, 0).as_deref(), Some("stop();\nStop(); stoppable();\néstop();"));

    // A keyframe that keeps no script has no match, rather than an error.
    s.execute("timeline.goto", &json!({"frame": 5})).unwrap();
    s.execute("timeline.insert_blank_keyframe", &json!({})).unwrap();
    assert_eq!(s.execute("script.find_in", &json!({"layer": layer, "frame": 5, "text": "stop"})).unwrap()["total"], 0);
}

#[test]
fn find_next_and_previous_walk_the_matches_and_wrap() {
    let mut s = Session::new(sample::interactive());
    let layer = s.doc.timeline(0).layers[0].id.0;
    s.execute("script.set", &json!({"layer": layer, "frame": 0, "text": "a(); a(); a();"})).unwrap();
    let step = |s: &mut Session, id: &str, at: Option<u64>| {
        let mut p = json!({"text": "a"});
        if let Some(a) = at {
            p["at"] = json!(a);
        }
        s.execute(id, &p).unwrap()
    };
    let first = step(&mut s, "script.find_next", None);
    assert_eq!((first["index"].as_u64(), first["total"].as_u64(), first["start"].as_u64()), (Some(0), Some(3), Some(0)));
    let second = step(&mut s, "script.find_next", Some(0));
    assert_eq!((second["index"].as_u64(), second["start"].as_u64(), second["wrapped"].as_bool()), (Some(1), Some(5), Some(false)));
    let last = step(&mut s, "script.find_next", Some(5));
    assert_eq!((last["index"].as_u64(), last["start"].as_u64(), last["wrapped"].as_bool()), (Some(2), Some(10), Some(false)));
    let round = step(&mut s, "script.find_next", Some(10));
    assert_eq!((round["index"].as_u64(), round["wrapped"].as_bool()), (Some(0), Some(true)), "after the last it wraps to the first");
    let back = step(&mut s, "script.find_prev", Some(0));
    assert_eq!((back["index"].as_u64(), back["wrapped"].as_bool()), (Some(2), Some(true)), "before the first it wraps to the last");
    let before = step(&mut s, "script.find_prev", Some(5));
    assert_eq!((before["index"].as_u64(), before["start"].as_u64()), (Some(0), Some(0)));
    let none = s.execute("script.find_next", &json!({"text": "nothing here"})).unwrap();
    assert!(none["index"].is_null() && none["total"] == 0, "{none}");
}

#[test]
fn replace_in_replaces_one_or_all_as_one_undo_and_clears_a_blank_script() {
    let mut s = Session::new(sample::interactive());
    let layer = s.doc.timeline(0).layers[0].id.0;
    s.execute("script.set", &json!({"layer": layer, "frame": 0, "text": "stop(); stop();\nplay();"})).unwrap();
    let before = text_at(&s, 0);
    let steps = s.history().undo_len();

    // Replace one match at a time: the one at the character given, then the next.
    let one = s.execute("script.replace_in", &json!({"text": "stop", "replacement": "halt", "at": 0})).unwrap();
    assert_eq!((one["replaced"].as_u64(), one["cleared"].as_bool()), (Some(1), Some(false)));
    assert_eq!(one["text"], "halt(); stop();\nplay();");
    assert_eq!(one["after"].as_u64(), Some(4), "the replacement ends at character 4, where the search goes on");
    assert_eq!(s.history().undo_len(), steps + 1);
    let stale = s.execute("script.replace_in", &json!({"text": "stop", "replacement": "halt", "at": 0}));
    assert!(stale.is_err(), "a match that is no longer there is refused, not replaced at another place");
    assert_eq!(s.history().undo_len(), steps + 1);

    // Replace All is one step for the whole script.
    let all = s.execute("script.replace_in", &json!({"text": "\\w+", "regex": true, "replacement": "$1!"})).unwrap();
    assert!(all["replaced"].as_u64().unwrap() >= 3, "{all}");
    assert_eq!(s.history().undo_len(), steps + 2);
    s.undo().unwrap();
    assert_eq!(text_at(&s, 0).as_deref(), Some("halt(); stop();\nplay();"), "one undo puts the script back");
    s.undo().unwrap();
    assert_eq!(text_at(&s, 0), before);

    // Regex replacement puts groups back; a plain replacement keeps a $ as written.
    s.execute("script.replace_in", &json!({"text": "(\\w+)", "regex": true, "replacement": "<$1>"})).unwrap();
    assert!(text_at(&s, 0).unwrap().contains("<stop>"), "{:?}", text_at(&s, 0));
    s.execute("script.replace_in", &json!({"text": "<stop>", "replacement": "$1"})).unwrap();
    assert!(text_at(&s, 0).unwrap().contains("$1"), "without regex, $ is literal");

    // A blank result clears the script; a language is kept; nothing matching changes nothing.
    s.execute("script.set_language", &json!({"language": "other"})).unwrap();
    s.execute("script.set", &json!({"layer": layer, "frame": 0, "text": "stop();"})).unwrap();
    let cleared = s.execute("script.replace_in", &json!({"text": "stop\\(\\);", "regex": true, "replacement": " "})).unwrap();
    assert_eq!((cleared["replaced"].as_u64(), cleared["cleared"].as_bool()), (Some(1), Some(true)));
    assert!(text_at(&s, 0).is_none(), "a script left blank is cleared");
    let steps = s.history().undo_len();
    let none = s.execute("script.replace_in", &json!({"text": "missing", "replacement": "x"})).unwrap();
    assert_eq!((none["replaced"].as_u64(), s.history().undo_len()), (Some(0), steps));
    assert!(s.execute("script.replace_in", &json!({"text": "x"})).is_err());
}

#[test]
fn replace_in_refuses_a_result_past_the_size_limit() {
    let mut s = Session::new(sample::interactive());
    let layer = s.doc.timeline(0).layers[0].id.0;
    let max = anicraft_doc::actions::MAX_SOURCE_BYTES;
    let long = format!("{}z", "a".repeat(max - 1));
    assert_eq!(long.len(), max);
    s.execute("script.set", &json!({"layer": layer, "frame": 0, "text": long})).unwrap();
    let before = text_at(&s, 0);
    let steps = s.history().undo_len();
    let too_big = s.execute("script.replace_in", &json!({"text": "z", "replacement": "zz"}));
    assert!(too_big.is_err(), "the result would pass the 1 MiB limit");
    assert_eq!(text_at(&s, 0), before, "a refused replacement changes nothing");
    assert_eq!(s.history().undo_len(), steps);
    // One that fits is fine.
    s.execute("script.replace_in", &json!({"text": "z", "replacement": "y"})).unwrap();
    assert!(text_at(&s, 0).unwrap().ends_with('y'));
}

#[test]
fn replace_all_skips_a_script_that_would_pass_the_size_limit_and_asks_past_the_threshold() {
    let mut s = Session::new(sample::interactive());
    let layer = s.doc.timeline(0).layers[0].id.0;
    let max = anicraft_doc::actions::MAX_SOURCE_BYTES;
    let long = format!("{}z", "a".repeat(max - 1));
    assert_eq!(long.len(), max);
    s.execute("script.set", &json!({"layer": layer, "frame": 0, "text": long})).unwrap();
    s.execute("script.set", &json!({"layer": layer, "frame": 1, "text": "z"})).unwrap();
    let found = s.execute("script.find", &json!({"text": "z"})).unwrap()["total"].as_u64().unwrap();
    assert!(found >= 2);
    let before = sources(&s);
    let steps = s.history().undo_len();
    let v = s.execute("script.replace_all", &json!({"text": "z", "replacement": "zz"})).unwrap();
    assert!(v["skipped"].as_u64().unwrap() >= 1);
    assert!(v["replaced"].as_u64().unwrap() >= 1 && v["replaced"].as_u64().unwrap() < found);
    let now = sources(&s);
    assert!(now.iter().any(|(_, t)| t.len() == max && t.ends_with('z')), "the script at the limit is unchanged");
    assert!(now.iter().any(|(_, t)| t == "zz"));
    assert_eq!(s.history().undo_len(), steps + 1);
    s.undo().unwrap();
    assert_eq!(sources(&s), before);

    let ask = crate::find::REPLACE_ASK;
    // The long script still held a z; replace it so the count is only this text.
    s.execute("script.set", &json!({"layer": layer, "frame": 0, "text": "z ".repeat(ask)})).unwrap();
    s.execute("script.set", &json!({"layer": layer, "frame": 1, "text": "no"})).unwrap();
    assert!(s.confirmation("script.replace_all", &json!({"text": "z", "replacement": "q"})).is_none());
    s.execute("script.set", &json!({"layer": layer, "frame": 0, "text": "z ".repeat(ask + 1)})).unwrap();
    let c = s.confirmation("script.replace_all", &json!({"text": "z", "replacement": "q"})).unwrap();
    assert!(!c.irreversible);
    assert!(c.message.contains(&(ask + 1).to_string()), "{}", c.message);
}

// ----- go to a line (#724) --------------------------------------------------------------------

/// Where `script.goto_line` puts the caret at `line`: its line, its character offset and the
/// script's line count.
fn goto(s: &mut Session, line: u64) -> (u64, u64, u64) {
    let v = s.execute("script.goto_line", &json!({"line": line})).unwrap();
    (v["line"].as_u64().unwrap(), v["index"].as_u64().unwrap(), v["total_lines"].as_u64().unwrap())
}

#[test]
fn goto_line_reports_the_start_of_a_line_and_clamps_out_of_range() {
    let cmds = crate::commands();
    let spec = cmds.iter().find(|c| c.id == "script.goto_line").expect("the command");
    assert_eq!((spec.label, spec.menu, spec.mutates), ("Go to Line", "Edit", false));
    assert!(crate::cmds_plugin::plugin_may_call("script.goto_line").is_ok(), "a plug-in may read where a line starts");

    let mut s = Session::new(sample::interactive());
    let layer = s.doc.timeline(0).layers[0].id.0;
    s.execute("script.set", &json!({"layer": layer, "frame": 0, "text": "a\nbb\nccc"})).unwrap();
    let steps = s.history().undo_len();
    // Line 1 starts at character 0, line 2 after "a\n" (2), line 3 after "bb\n" (5).
    assert_eq!(goto(&mut s, 1), (1, 0, 3));
    assert_eq!(goto(&mut s, 2), (2, 2, 3));
    assert_eq!(goto(&mut s, 3), (3, 5, 3));
    // A line below the first clamps to the first; past the last to the last.
    assert_eq!(goto(&mut s, 0), (1, 0, 3));
    assert_eq!(goto(&mut s, 99), (3, 5, 3));
    assert_eq!(goto(&mut s, u64::MAX), (3, 5, 3), "a huge line number clamps too, without a panic");
    assert_eq!(s.history().undo_len(), steps, "going to a line changes nothing");

    // A file's CR LF still starts line 2 after the two characters the pair takes up.
    s.execute("script.set", &json!({"layer": layer, "frame": 0, "text": "a\r\nb\r\nc"})).unwrap();
    assert_eq!(goto(&mut s, 2), (2, 3, 3));
    assert_eq!(goto(&mut s, 3), (3, 6, 3));

    // Offsets count characters, not bytes: é and € are one each.
    s.execute("script.set", &json!({"layer": layer, "frame": 0, "text": "é€\nβ"})).unwrap();
    assert_eq!(goto(&mut s, 2), (2, 3, 2));

    // A keyframe with no script is one empty line, not an error.
    s.execute("timeline.goto", &json!({"frame": 5})).unwrap();
    s.execute("timeline.insert_blank_keyframe", &json!({})).unwrap();
    assert_eq!(s.execute("script.goto_line", &json!({"line": 4})).unwrap(), json!({"line": 1, "column": 1, "index": 0, "total_lines": 1}));

    // A missing or non-numeric line is refused, not read as a panic or a guess.
    assert!(s.execute("script.goto_line", &json!({})).is_err());
    assert!(s.execute("script.goto_line", &json!({"line": -1})).is_err());
    assert!(s.execute("script.goto_line", &json!({"line": "three"})).is_err());
}


// ----- the script editor's view options (#725) -------------------------------------------------

#[test]
fn script_view_options_toggle_and_are_set_without_changing_the_document() {
    let cmds = crate::commands();
    for id in ["script.word_wrap", "script.invisibles", "script.line_numbers", "script.folding_margin", "script.fold_toggle", "script.fold_all"] {
        let spec = cmds.iter().find(|c| c.id == id).unwrap_or_else(|| panic!("{id} is registered"));
        assert_eq!((spec.menu, spec.mutates), ("View", false), "{id} is a View setting, not an edit");
        assert!(crate::cmds_plugin::plugin_may_call(id).is_err(), "a plug-in can't change how the code shows: {id}");
    }
    let mut s = Session::new(sample::interactive());
    assert_eq!(s.script_view, crate::ScriptView::default(), "as the editor opens");
    assert_eq!((s.script_view.word_wrap, s.script_view.invisibles, s.script_view.line_numbers, s.script_view.folding_margin), (false, false, true, true), "line numbers and folding on, wrapping and marks off");
    let steps = s.history().undo_len();
    // Leaving `on` out turns the option over; giving it sets it either way.
    let v = s.execute("script.word_wrap", &json!({})).unwrap();
    assert_eq!((v["word_wrap"].as_bool(), s.script_view.word_wrap), (Some(true), true));
    assert_eq!(s.execute("script.word_wrap", &json!({"on": false})).unwrap()["word_wrap"], false);
    let v = s.execute("script.invisibles", &json!({"on": true})).unwrap();
    assert_eq!((v["invisibles"].as_bool(), v["line_numbers"].as_bool()), (Some(true), Some(true)), "every option is answered");
    assert_eq!(s.execute("script.invisibles", &json!({})).unwrap()["invisibles"], false);
    assert_eq!(s.execute("script.line_numbers", &json!({"on": false})).unwrap()["line_numbers"], false);
    assert_eq!(s.execute("script.line_numbers", &json!({})).unwrap()["line_numbers"], true);
    assert_eq!(s.execute("script.line_numbers", &json!({"on": true})).unwrap()["line_numbers"], true);
    // None of it is an undo step or a change to the document.
    assert_eq!(s.history().undo_len(), steps);
    assert!(!s.is_dirty());
    // A value that isn't a bool is refused, not read as a toggle.
    assert!(s.execute("script.word_wrap", &json!({"on": "yes"})).is_err());
}

// ----- folding and the caret's blocks (#722) --------------------------------------------------

/// A script with a function, an array and a block comment, each over more than one line, on the
/// top layer's first keyframe.
fn blocked_script() -> (Session, u64, String) {
    let mut s = Session::new(sample::interactive());
    s.execute("scene.select", &json!({"scene": 0})).unwrap();
    let top = s.doc.timeline(0).layers[0].id.0;
    let text = "function greet(who:String):void {\n    trace(who);\n}\n\nvar names:Array = [\n    \"a\",\n    \"b\"\n];\n\n/* kept\n   on two lines */\nstop();\n";
    s.execute("script.set", &json!({"layer": top, "frame": 0, "text": text})).unwrap();
    (s, top, text.to_string())
}

#[test]
fn folding_margin_is_a_view_option_kept_beside_the_other_three() {
    let mut s = Session::new(sample::interactive());
    assert!(s.script_view.folding_margin, "the margin shows as the editor opens");
    let v = s.execute("script.folding_margin", &json!({})).unwrap();
    assert_eq!((v["folding_margin"].as_bool(), s.script_view.folding_margin), (Some(false), false), "leaving 'on' out turns it over");
    assert_eq!(s.execute("script.folding_margin", &json!({"on": true})).unwrap()["folding_margin"], true);
    assert!(s.execute("script.folding_margin", &json!({"on": "yes"})).is_err());
}

#[test]
fn a_block_folds_and_unfolds_at_its_line_without_touching_the_script() {
    let (mut s, _top, text) = blocked_script();
    let steps = s.history().undo_len();
    let dirty = s.is_dirty();
    // Line 2 is inside the function; line 6 inside the array; line 10 opens the comment.
    for (line, start, end) in [(2u64, 1u32, 3u32), (6, 5, 8), (10, 10, 11)] {
        let v = s.execute("script.fold_toggle", &json!({"line": line})).unwrap();
        assert_eq!((v["start"].as_u64(), v["end"].as_u64(), v["folded"].as_bool()), (Some(u64::from(start)), Some(u64::from(end)), Some(true)), "line {line}");
        assert!(s.script_view.folds.contains(&(start, end)));
        // Again unfolds it.
        let v = s.execute("script.fold_toggle", &json!({"line": line})).unwrap();
        assert_eq!(v["folded"].as_bool(), Some(false));
        assert!(!s.script_view.folds.contains(&(start, end)));
    }
    // A blank line outside every block has nothing to fold; a bad line is refused, not a panic,
    // and a line below 1 clamps to the first as Go to Line's does.
    assert!(s.execute("script.fold_toggle", &json!({"line": 4})).is_err());
    assert_eq!(s.execute("script.fold_toggle", &json!({"line": 0})).unwrap()["start"], 1);
    assert_eq!(s.execute("script.fold_toggle", &json!({"line": 0})).unwrap()["folded"], false, "the second turn takes it back");
    assert!(s.execute("script.fold_toggle", &json!({"line": u64::MAX})).is_err());
    assert!(s.execute("script.fold_toggle", &json!({"line": "two"})).is_err());
    // Folding is a view: no undo step, no change to the document or the script's text.
    assert_eq!(s.history().undo_len(), steps);
    assert_eq!(s.is_dirty(), dirty, "folding changes no document");
    assert!(s.script_view.folds.is_empty());
    assert_eq!(kept(&s, 0, 0), Some((Language::ActionScript3, text)), "the script is kept verbatim");
}

#[test]
fn fold_all_folds_every_block_or_unfolds_them_and_turns_over_when_asked() {
    let (mut s, _top, _text) = blocked_script();
    let v = s.execute("script.fold_all", &json!({})).unwrap();
    assert_eq!((v["folded"].as_bool(), v["folded_blocks"].as_u64()), (Some(true), Some(3)), "the function, the array and the comment");
    assert_eq!(s.script_view.folds.len(), 3);
    // Again, with nothing to unfold it folds again; folded, it unfolds.
    let v = s.execute("script.fold_all", &json!({})).unwrap();
    assert_eq!((v["folded"].as_bool(), v["folded_blocks"].as_u64()), (Some(false), Some(0)));
    assert!(s.script_view.folds.is_empty());
    assert_eq!(s.execute("script.fold_all", &json!({"fold": true})).unwrap()["folded_blocks"], 3);
    assert_eq!(s.execute("script.fold_all", &json!({"fold": true})).unwrap()["folded_blocks"], 3, "true keeps them folded");
    assert_eq!(s.execute("script.fold_all", &json!({"fold": false})).unwrap()["folded"], false);
    assert!(s.script_view.folds.is_empty());
    assert!(s.execute("script.fold_all", &json!({"fold": "yes"})).is_err());
}
