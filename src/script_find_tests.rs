//! Find in Scripts (#729), driven through the accessibility tree: the window opens from the
//! menu command, Find All lists every source script, choosing one shows it, and Replace All
//! is one undo step reported in the status bar.

use crate::script_navigator_tests::{Ui, movie, open_panel};
use anicraft_engine::Session;
use egui::accesskit::{Action, NodeId, Role};
use egui::Event;

fn node(ui: &Ui, role: Role, label: &str) -> NodeId {
    ui.nodes
        .iter()
        .find(|(_, n)| n.role() == role && n.label() == Some(label))
        .map(|(id, _)| *id)
        .unwrap_or_else(|| {
            let have: Vec<String> = ui.nodes.values().filter(|n| n.role() == role).filter_map(|n| n.label().map(str::to_string)).collect();
            panic!("no {role:?} named {label:?}; have {have:?}");
        })
}

fn buttons(ui: &Ui) -> Vec<String> {
    let mut v: Vec<String> = ui.nodes.values().filter(|n| n.role() == Role::Button).filter_map(|n| n.label().map(str::to_string)).collect();
    v.sort();
    v
}

fn type_into(ui: &mut Ui, label: &str, text: &str) {
    ui.act(node(ui, Role::TextInput, label), Action::Focus);
    ui.frame(vec![Event::Text(text.into())]);
    ui.settle();
}

fn source_texts(s: &Session) -> Vec<String> {
    let mut out = Vec::new();
    for tl in s.doc.scenes.iter().map(|sc| &sc.timeline).chain(s.doc.library.iter().map(|sy| &sy.timeline)) {
        for l in &tl.layers {
            for k in &l.keyframes {
                if let Some(src) = k.script.as_ref().and_then(anicraft_engine::doc::actions::FrameScript::source) {
                    out.push(src.text.clone());
                }
            }
        }
    }
    out
}

#[test]
fn find_all_lists_every_script_and_replace_all_is_one_undo_in_the_status_bar() {
    let mut ui = open_panel(movie());
    ui.app.invoke("script.find");
    ui.settle();
    assert!(ui.app.status.as_ref().is_none_or(|s| !s.error), "opening the window does not search with an empty query");
    let _case = node(&ui, Role::CheckBox, "Match case");
    let word = node(&ui, Role::CheckBox, "Whole word");
    let find_all = node(&ui, Role::Button, "Find All");
    assert!(ui.nodes[&find_all].is_disabled(), "Find All waits until there is text");
    ui.act(word, Action::Click);
    let word = node(&ui, Role::CheckBox, "Whole word");
    assert_eq!(ui.nodes[&word].toggled(), Some(egui::accesskit::Toggled::True));

    type_into(&mut ui, "Find", "stop");
    let find = node(&ui, Role::TextInput, "Find");
    assert_eq!(ui.nodes[&find].value(), Some("stop"));
    let find_all = node(&ui, Role::Button, "Find All");
    assert!(!ui.nodes[&find_all].is_disabled());
    ui.act(find_all, Action::Click);

    let rows: Vec<String> = buttons(&ui).into_iter().filter(|l| l.contains("stop();")).collect();
    assert!(rows.len() > 1, "{rows:?}");
    let scene = ui.app.s.doc.scenes[0].name.clone();
    assert!(rows.iter().any(|l| l.contains(&scene)), "a scene script is listed: {rows:?}");
    assert!(rows.iter().any(|l| l.contains("Spinner")), "a symbol script is listed: {rows:?}");

    let spinner = ui.nodes.iter().find(|(_, n)| n.role() == Role::Button && n.label().is_some_and(|l| l.contains("Spinner") && l.contains("stop();"))).map(|(id, _)| *id).unwrap_or_else(|| panic!("no Spinner row in {rows:?}"));
    ui.act(spinner, Action::Click);
    assert_eq!(ui.app.s.doc.symbol(ui.app.s.editing_symbol().expect("the symbol opens")).map(|s| s.name.as_str()), Some("Spinner"));
    assert!(ui.editor().is_some_and(|t| t.contains("stop")), "the Actions panel shows that script: {:?}", ui.editor());

    let before = source_texts(&ui.app.s);
    let steps = ui.app.s.history().undo_len();
    type_into(&mut ui, "Replace", "halt");
    ui.act(node(&ui, Role::Button, "Replace All"), Action::Click);
    let status = ui.app.status.as_ref().map(|s| s.text.clone()).unwrap_or_default();
    assert!(status.contains(&rows.len().to_string()), "the status bar reports how many matches changed: {status}");
    assert_eq!(ui.app.s.history().undo_len(), steps + 1, "every script is one undo step");
    let after = source_texts(&ui.app.s);
    assert!(after.iter().filter(|t| t.contains("halt")).count() > 1, "scripts other than the one on screen changed too: {after:?}");
    assert!(ui.editor().is_some_and(|t| t.contains("halt")), "the open script changed: {:?}", ui.editor());
    ui.app.run("edit.undo", serde_json::json!({}));
    ui.settle();
    assert_eq!(source_texts(&ui.app.s), before);
    assert!(ui.editor().is_some_and(|t| t.contains("stop")));
}
