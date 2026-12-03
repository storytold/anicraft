//! Code snippets through the engine (#732): inserting one into a frame script, snippets of the
//! user's own, and their files through `vfs` and the automation roots.

use crate::access::{self, Roots};
use crate::snippets::{self, BUILTIN};
use crate::{Session, vfs};
use anicraft_doc::actions::FrameScript;
use anicraft_doc::sample;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// The script on the first keyframe of the first layer of scene 1.
fn script(s: &Session) -> Option<String> {
    s.doc.timeline(0).layers[0].keyframes[0].script.as_ref().and_then(FrameScript::source).map(|x| x.text.clone())
}

#[test]
fn every_builtin_snippet_compiles_cleanly_in_the_actionscript_subset() {
    for b in BUILTIN {
        let code = b.code.replace(snippets::PLACEHOLDER, "hero");
        anicraft_doc::actions::as3::compile(&code).unwrap_or_else(|p| panic!("{}: {p:?}", b.key));
    }
    // A snippet that names an instance says so, and the library's listing agrees.
    let lib = snippets::SnippetLibrary::default();
    for e in lib.entries() {
        assert_eq!(e.needs_instance, e.code.contains(snippets::PLACEHOLDER), "{}", e.id);
        let code = e.code.replace(snippets::PLACEHOLDER, "hero");
        anicraft_doc::actions::as3::compile(&code).unwrap_or_else(|p| panic!("{}: {p:?}", e.id));
    }
}

#[test]
fn inserting_a_snippet_is_one_undo_step_at_the_caret_and_fills_in_the_instance() {
    let mut s = Session::new(sample::interactive());
    let layer = s.doc.timeline(0).layers[0].id.0;
    run(&mut s, "script.set", json!({"layer": layer, "frame": 0, "text": "play();"}));
    assert_eq!(s.undo_label(), Some("Set Frame Script"));

    // At the end by default, on a line of its own; one step, named after the command.
    let v = run(&mut s, "snippets.insert", json!({"snippet": "stop"}));
    assert_eq!(script(&s).as_deref(), Some("play();\nstop();"));
    assert_eq!(v["at"].as_u64().map(|n| n as usize), Some("play();\nstop();".chars().count()));
    assert_eq!(s.undo_label(), Some("Insert Snippet"));
    s.undo().unwrap();
    assert_eq!(script(&s).as_deref(), Some("play();"), "one undo takes the snippet out");
    s.undo().unwrap();
    assert!(matches!(&s.doc.timeline(0).layers[0].keyframes[0].script, Some(FrameScript::Actions(_))), "and the step before is the script's own");

    // A snippet with an instance fills every placeholder in, and the caret goes after it.
    run(&mut s, "script.set", json!({"layer": layer, "frame": 0, "text": "play();"}));
    let v = run(&mut s, "snippets.insert", json!({"snippet": "toggle_visible", "instance": "hero", "at": 0}));
    let text = script(&s).unwrap();
    assert!(text.starts_with("hero.visible = !hero.visible;\n") && text.ends_with("play();"), "{text}");
    assert!(!text.contains(snippets::PLACEHOLDER));
    assert_eq!(v["at"].as_u64().map(|n| n as usize), Some("hero.visible = !hero.visible;".chars().count()));
    assert_eq!(v["runs"], true, "{v}");
    // Without one, or with something that can't be an instance name, it refuses and changes nothing.
    for bad in [json!({"snippet": "toggle_visible"}), json!({"snippet": "toggle_visible", "instance": "two words"}), json!({"snippet": "toggle_visible", "instance": "1st"}), json!({"snippet": "nope"})] {
        let before = script(&s);
        assert!(s.execute("snippets.insert", &bad).is_err(), "accepted {bad}");
        assert_eq!(script(&s), before, "{bad}");
    }

    // A keyframe that runs an action list isn't code: it says where to change it.
    let mut t = Session::new(sample::interactive());
    let e = t.execute("snippets.insert", &json!({"snippet": "stop"})).unwrap_err().to_string();
    assert!(e.contains("action list") && e.contains("Properties"), "{e}");
    // The subset's compile check still applies to what it wrote: the built-in above compiled, and
    // a script with a problem is kept but reported as not running.
    let _ = anicraft_doc::actions::as3::compile(&script(&s).unwrap()).expect("the inserted code compiles");
}

#[test]
fn user_snippets_are_saved_changed_deleted_and_move_in_a_file() {
    vfs::use_memory();
    let mut s = Session::new(sample::interactive());
    assert!(s.execute("snippets.delete", &json!({"name": "stop"})).is_err(), "built-ins are read-only");
    assert!(s.execute("snippets.export", &json!({"path": "none.json"})).is_err(), "nothing of yours yet");

    let v = run(&mut s, "snippets.save", json!({"name": "Fade in", "code": "hero.alpha = 0;", "description": "Starts an instance transparent.", "topic": "Tricks"}));
    assert_eq!((v["name"].as_str(), v["replaced"].as_bool(), v["yours"].as_u64()), (Some("Fade in"), Some(false), Some(1)));
    // The same name replaces; `from` renames in place.
    assert_eq!(run(&mut s, "snippets.save", json!({"name": "fade IN", "code": "hero.alpha = 0;"}))["replaced"], true);
    let v = run(&mut s, "snippets.save", json!({"name": "Fade instance in", "from": "Fade in", "code": "hero.alpha = 0;", "topic": "Tricks"}));
    assert_eq!((v["name"].as_str(), v["replaced"].as_bool()), (Some("Fade instance in"), Some(true)));
    assert!(s.execute("snippets.save", &json!({"name": "Stop at this frame", "code": "stop();"})).is_err(), "a built-in's name");
    assert!(s.execute("snippets.save", &json!({"name": "Empty", "code": "  "})).is_err());
    assert!(s.execute("snippets.save", &json!({"name": "Wrong language", "code": "stop();", "language": "python"})).is_err());

    // The listing has the built-ins grouped by language and topic, and the user's own.
    let list = run(&mut s, "snippets.list", json!({}));
    assert_eq!(list["languages"][0]["name"], "ActionScript 3.0");
    assert_eq!(list["languages"][0]["topics"][0]["name"], "Timeline Navigation");
    assert!(list["languages"][0]["topics"].as_array().unwrap().iter().any(|t| t["name"] == "Tricks" && t["snippets"][0]["id"] == "Fade instance in"), "{list}");
    assert_eq!((list["yours"].as_u64(), list["languages"].as_array().map(Vec::len)), (Some(1), Some(1)));
    assert!(s.execute("snippets.list", &json!({"language": "python"})).is_err());

    // Into a file and back on another computer: a name already there gets a number.
    let v = run(&mut s, "snippets.export", json!({"path": "snippets.json"}));
    assert_eq!(v["snippets"].as_u64(), Some(1));
    let text = vfs::read_to_string(Path::new("snippets.json")).unwrap();
    assert!(text.contains("\"format\": \"anicraft-snippets\"") && text.contains("Fade instance in"));
    let mut t = Session::new(sample::interactive());
    run(&mut t, "snippets.save", json!({"name": "Fade instance in", "code": "stop();"}));
    let v = run(&mut t, "snippets.import", json!({"path": "snippets.json"}));
    assert_eq!(v["imported"], json!(["Fade instance in 2"]));
    assert_eq!(t.snippets.find("Fade instance in 2").map(|x| x.code.as_str()), Some("hero.alpha = 0;"));

    // A snippet of the user's inserts like a built-in; then delete it.
    let layer = t.doc.timeline(0).layers[0].id.0;
    run(&mut t, "script.set", json!({"layer": layer, "frame": 0, "text": "play();"}));
    run(&mut t, "snippets.insert", json!({"snippet": "Fade instance in 2", "at": 0}));
    assert_eq!(script(&t).as_deref(), Some("hero.alpha = 0;\nplay();"));
    assert_eq!(run(&mut t, "snippets.delete", json!({"name": "Fade instance in 2"}))["deleted"], "Fade instance in 2");
    assert!(t.snippets.find("Fade instance in 2").is_none());

    // Junk files are refused whole.
    vfs::put(Path::new("junk.json"), b"{\"format\": 3}".to_vec()).unwrap();
    for bad in [json!({"path": "junk.json"}), json!({"path": "missing.json"}), json!({})] {
        assert!(t.execute("snippets.import", &bad).is_err(), "{bad}");
    }
}

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn snippet_files_stay_inside_the_automation_roots() {
    let dir = std::env::temp_dir().join(format!("anicraft-snippets-roots-{}-{}", std::process::id(), vfs::random_suffix()));
    for d in ["work", "out", "secret"] {
        std::fs::create_dir_all(dir.join(d)).unwrap();
    }
    let scratch = Scratch(dir.clone());
    let (work, out) = (scratch.0.join("work"), scratch.0.join("out"));
    let roots = Arc::new(Roots::new(std::slice::from_ref(&work), Some(&out)).unwrap());
    // A person's file in the read root, and one no agent may see.
    std::fs::write(work.join("person.json"), b"{\"format\": \"anicraft-snippets\", \"version\": 1, \"snippets\": [{\"name\": \"From work\", \"code\": \"stop();\"}]}").unwrap();
    std::fs::write(scratch.0.join("secret").join("s.json"), b"{}").unwrap();

    let mut s = Session::new(sample::interactive());
    run(&mut s, "snippets.save", json!({"name": "Mine", "code": "stop();"}));
    {
        let _g = access::confine(roots);
        run(&mut s, "snippets.export", json!({"path": out.join("mine.json").display().to_string()}));
        let e = s.execute("snippets.export", &json!({"path": work.join("mine.json").display().to_string()})).unwrap_err().to_string();
        assert!(e.contains("automation write root"), "{e}");
        // Reading the person's file works; the write root is not a read root.
        let v = run(&mut s, "snippets.import", json!({"path": work.join("person.json").display().to_string()}));
        assert_eq!(v["imported"], json!(["From work"]));
        let e = s.execute("snippets.import", &json!({"path": out.join("mine.json").display().to_string()})).unwrap_err().to_string();
        assert!(e.contains("automation read root"), "{e}");
        let e = s.execute("snippets.import", &json!({"path": scratch.0.join("secret").join("s.json").display().to_string()})).unwrap_err().to_string();
        assert!(e.contains("automation read root"), "{e}");
    }
    // Without the policy the person's own commands may use any folder.
    run(&mut s, "snippets.export", json!({"path": work.join("mine.json").display().to_string()}));
}

#[test]
fn plug_ins_cannot_use_code_snippets() {
    use crate::cmds_plugin::plugin_may_call;
    for id in ["snippets.list", "snippets.insert", "snippets.save", "snippets.delete", "snippets.export", "snippets.import"] {
        assert!(plugin_may_call(id).is_err(), "{id}");
    }
}
