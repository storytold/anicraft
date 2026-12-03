//! Find and replace in the open script (#728), driven through the accessibility tree: the bar
//! opens from the command and from Cmd/Ctrl+F in the editor, finds and highlights every match,
//! steps through them, replaces one or all as one undo step, reports a pattern that isn't one,
//! opens Find in Scripts, and Escape goes back to the code without taking the stage's find key.

use crate::script_find_bar::shown_positions;
use crate::script_navigator_tests::{Ui, movie, open_panel};
use egui::accesskit::{Action, NodeId, Role};
use egui::{Event, Key, Modifiers};
use serde_json::json;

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

fn has(ui: &Ui, role: Role, label: &str) -> bool {
    ui.nodes.values().any(|n| n.role() == role && n.label() == Some(label))
}

/// Clicks the button or checkbox named `label` (the count and the notice are not controls).
fn click(ui: &mut Ui, label: &str) {
    let id = ui.nodes.iter().find(|(_, n)| matches!(n.role(), Role::Button | Role::CheckBox) && n.label() == Some(label)).map(|(id, _)| *id).unwrap_or_else(|| panic!("nothing clickable named {label:?} on screen: {:?}", said(ui)));
    ui.act(id, Action::Click);
}

/// Everything a screen reader hears in a label, so a count or a notice can be looked for.
fn said(ui: &Ui) -> Vec<String> {
    ui.nodes.values().flat_map(|n| [n.label().map(str::to_string), n.value().map(str::to_string)]).flatten().collect()
}

fn text_said(ui: &Ui, text: &str) -> bool {
    said(ui).iter().any(|t| t.contains(text))
}

/// Puts `text` in the field, replacing what is there (as typing over a selection does).
fn type_into(ui: &mut Ui, label: &str, text: &str) {
    ui.act(node(ui, Role::TextInput, label), Action::Focus);
    ui.frame(vec![
        Event::ModifiersChanged(Modifiers::COMMAND),
        Event::Key { key: Key::A, physical_key: Some(Key::A), pressed: true, repeat: false, modifiers: Modifiers::COMMAND },
        Event::Key { key: Key::A, physical_key: Some(Key::A), pressed: false, repeat: false, modifiers: Modifiers::COMMAND },
        Event::ModifiersChanged(Modifiers::NONE),
        Event::Text(text.into()),
    ]);
    ui.settle();
}

/// A key with its modifier held, as the window sends them.
fn chord(ui: &mut Ui, key: Key, modifiers: Modifiers) {
    ui.frame(vec![Event::ModifiersChanged(modifiers), Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers }]);
    ui.frame(vec![Event::ModifiersChanged(Modifiers::NONE), Event::Key { key, physical_key: Some(key), pressed: false, repeat: false, modifiers }]);
    ui.settle();
}

/// The movie with the code in it, the bar open and the keyboard in its Find field.
fn with_bar(script: &str) -> (Ui, u64) {
    let mut ui = open_panel(movie());
    let top = ui.app.s.timeline().layers[0].id.0;
    ui.app.run("script.set", json!({"layer": top, "frame": 0, "text": script}));
    ui.settle();
    ui.app.invoke("script.find_in");
    ui.settle();
    (ui, top)
}

#[test]
fn cmd_f_in_the_editor_opens_the_bar_and_escape_goes_back_to_the_code() {
    let mut ui = open_panel(movie());
    // The first script is shown; the keyboard goes into the code.
    ui.act(node(&ui, Role::MultilineTextInput, "Frame script"), Action::Focus);
    assert_eq!(ui.focused_label().as_deref(), Some("Frame script"));
    chord(&mut ui, Key::F, Modifiers::COMMAND);
    assert!(has(&ui, Role::TextInput, "Find"), "the bar shows its Find field: {:?}", said(&ui));
    assert!(ui.app.script_bar.open);
    assert!(!ui.app.find.open, "the global Find and Replace window stays shut");

    ui.press(Key::Escape, Modifiers::NONE);
    assert!(!ui.app.script_bar.open && !has(&ui, Role::TextInput, "Find"), "Escape closes the bar");
    assert_eq!(ui.focused_label().as_deref(), Some("Frame script"), "and the keyboard is back in the code");
}

#[test]
fn cmd_f_on_the_stage_still_opens_find_and_replace() {
    let mut ui = open_panel(movie());
    // Nothing in the Actions panel has the keyboard: Cmd/Ctrl+F is the stage's, as before.
    chord(&mut ui, Key::F, Modifiers::COMMAND);
    assert!(!ui.app.script_bar.open, "the script bar is not opened from elsewhere");
    assert!(ui.app.find.open, "Edit › Find and Replace is");
}

#[test]
fn typing_finds_every_match_and_next_and_previous_walk_them_with_a_count() {
    let (mut ui, _) = with_bar("stop(); stop(); play();");
    type_into(&mut ui, "Find", "stop");
    assert!(text_said(&ui, "Match 1 of 2"), "the count names the current match: {:?}", said(&ui));
    // Next and Previous are commands, and wrap round.
    click(&mut ui, "Next match");
    assert!(text_said(&ui, "Match 2 of 2"), "{:?}", said(&ui));
    click(&mut ui, "Next match");
    assert!(text_said(&ui, "Match 1 of 2"), "after the last one it wraps: {:?}", said(&ui));
    click(&mut ui, "Previous match");
    assert!(text_said(&ui, "Match 2 of 2"), "before the first one it wraps back: {:?}", said(&ui));
    // A narrower search says so; nothing found says "No matches".
    type_into(&mut ui, "Find", "nothing-here");
    assert!(text_said(&ui, "No matches"), "{:?}", said(&ui));
}

#[test]
fn match_case_whole_word_and_regular_expression_change_what_is_found() {
    let (mut ui, _) = with_bar("stop(); Stop(); stoppable();");
    type_into(&mut ui, "Find", "stop");
    assert!(text_said(&ui, "Match 1 of 3"), "{:?}", said(&ui));
    click(&mut ui, "Match case");
    assert!(text_said(&ui, "Match 1 of 2"), "the two lower-case ones: {:?}", said(&ui));
    click(&mut ui, "Whole word");
    assert!(text_said(&ui, "Match 1 of 1"), "stoppable is not a word of its own: {:?}", said(&ui));
    // A pattern: the checkbox says it is on, and the field is read as one.
    click(&mut ui, "Match case");
    click(&mut ui, "Whole word");
    type_into(&mut ui, "Find", "st.p");
    assert!(text_said(&ui, "No matches"), "without the option, the dot is a dot: {:?}", said(&ui));
    click(&mut ui, "Regular expression");
    assert!(text_said(&ui, "Match 1 of 3"), "{:?}", said(&ui));
}

#[test]
fn an_invalid_pattern_is_reported_in_the_bar_without_an_error_or_a_crash() {
    let (mut ui, _) = with_bar("stop();");
    type_into(&mut ui, "Find", "(");
    click(&mut ui, "Regular expression");
    assert!(text_said(&ui, "pattern"), "the bar says the pattern isn't one: {:?}", said(&ui));
    assert!(ui.app.status.as_ref().is_none_or(|s| !s.error), "a half-typed pattern is not an error on the status line");
    // Typing on repairs it.
    type_into(&mut ui, "Find", "stop");
    assert!(text_said(&ui, "Match 1 of 1"), "{:?}", said(&ui));
}

#[test]
fn replace_replaces_the_current_match_then_replace_all_is_one_undo_step() {
    let (mut ui, top) = with_bar("stop(); stop(); play();");
    type_into(&mut ui, "Find", "stop");
    click(&mut ui, "Replace mode");
    type_into(&mut ui, "Replace with", "halt");
    let steps = ui.app.s.history().undo_len();
    click(&mut ui, "Replace");
    assert_eq!(ui.editor().as_deref(), Some("halt(); stop(); play();"), "the current match only");
    assert_eq!(ui.app.s.history().undo_len(), steps + 1, "one undo step");
    click(&mut ui, "Replace All");
    assert_eq!(ui.editor().as_deref(), Some("halt(); halt(); play();"));
    let status = ui.app.status.as_ref().map(|s| s.text.clone()).unwrap_or_default();
    assert!(status.contains("Replaced 1 match"), "the status says how many: {status}");
    assert_eq!(ui.app.s.history().undo_len(), steps + 2, "every replacement is one more step");
    ui.app.run("edit.undo", json!({}));
    ui.settle();
    assert_eq!(ui.editor().as_deref(), Some("halt(); stop(); play();"), "and that step undoes the lot");
    assert!(matches!(
        ui.app.s.timeline().layer(anicraft_engine::doc::LayerId(top)).and_then(|l| l.keyframe_at(0)).and_then(|k| k.script.as_ref()),
        Some(anicraft_engine::doc::actions::FrameScript::Source(s)) if s.text == "halt(); stop(); play();"
    ));
}

#[test]
fn replace_moves_on_to_the_next_match_and_wraps_to_the_top() {
    let (mut ui, _) = with_bar("a(); a(); a();");
    type_into(&mut ui, "Find", "a");
    click(&mut ui, "Replace mode");
    type_into(&mut ui, "Replace with", "b");
    click(&mut ui, "Next match");
    click(&mut ui, "Next match");
    assert!(text_said(&ui, "Match 3 of 3"), "{:?}", said(&ui));
    click(&mut ui, "Replace");
    assert!(text_said(&ui, "Match 1 of 2"), "after the last match, Replace goes back to the top: {:?}", said(&ui));
    click(&mut ui, "Replace");
    assert!(text_said(&ui, "Match 1 of 1"), "and on to the next: {:?}", said(&ui));
    assert_eq!(ui.editor().as_deref(), Some("b(); a(); b();"));
}

#[test]
fn replace_all_left_blank_clears_the_script() {
    let (mut ui, top) = with_bar("stop();");
    type_into(&mut ui, "Find", "stop();");
    click(&mut ui, "Replace mode");
    let steps = ui.app.s.history().undo_len();
    click(&mut ui, "Replace All");
    assert!(ui.editor().as_deref().is_some_and(str::is_empty), "the code is empty: {:?}", ui.editor());
    assert!(ui.app.s.timeline().layer(anicraft_engine::doc::LayerId(top)).and_then(|l| l.keyframe_at(0)).is_some_and(|k| k.script.is_none()), "a script left blank is cleared");
    assert_eq!(ui.app.s.history().undo_len(), steps + 1);
    assert!(text_said(&ui, "cleared the script"), "{:?}", said(&ui));
}

#[test]
fn the_bar_opens_find_in_scripts_from_its_button() {
    let (mut ui, _) = with_bar("stop();");
    click(&mut ui, "Find in Scripts");
    assert!(ui.app.script_find.open, "Edit › Find in Scripts opens from the bar");
    assert!(ui.app.script_bar.open, "the bar stays open behind it");
}

#[test]
fn a_carriage_return_line_break_maps_one_to_one_for_the_editor() {
    let raw = "stop();\r\nplay();\r\n";
    let shown = raw.replace("\r\n", "\n");
    assert_eq!(shown_positions(raw, &[0, 8, 9, 17]), vec![0, 7, 8, 15], "a CR LF is one character in the editor");
    assert_eq!(raw.chars().nth(8), Some('\n'), "the index names the break, not the CR before it");
    assert_eq!(shown.chars().nth(7), Some('\n'));
    assert_eq!(shown.chars().nth(8), Some('p'), "the start of the second line");
    assert_eq!(shown.chars().nth(15), Some('\n'), "the last line break too");
}
