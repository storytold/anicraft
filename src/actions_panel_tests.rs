//! The Actions panel as a person meets it (#748): the tree and the code and nothing else; the
//! no-code choices on a keyframe and the events of an instance, which are in Properties.

use crate::actions_panel::Holds;
use crate::frame_actions::runs_choices;
use crate::script_navigator::{Row, rows};
use crate::script_navigator_tests::{Ui, movie, open_panel, script};
use anicraft_engine::Session;
use anicraft_engine::doc::actions::{ButtonEvent, FrameScript};
use anicraft_engine::doc::{ElementKind, sample};
use egui::accesskit::{Action, NodeId};
use egui::Event;
use serde_json::json;
use std::collections::HashSet;

impl Ui {
    /// Every text the screen reader meets: names and values.
    fn texts(&self) -> Vec<String> {
        self.nodes.values().flat_map(|n| [n.label().map(str::to_string), n.value().map(str::to_string)]).flatten().collect()
    }

    fn has(&self, name: &str) -> bool {
        self.find(name).is_some()
    }

    /// The control (or text) named exactly `name`.
    fn find(&self, name: &str) -> Option<NodeId> {
        self.nodes.iter().find(|(_, n)| n.label() == Some(name) || n.value() == Some(name)).map(|(id, _)| *id)
    }

    fn click(&mut self, name: &str) {
        let id = self.find(name).unwrap_or_else(|| panic!("nothing named {name:?} on screen: {:?}", self.texts()));
        self.act(id, Action::Click);
    }

    /// What the keyframe on `layer` at `frame` of the scene being edited holds.
    fn held(&self, layer: u64, frame: u32) -> Option<FrameScript> {
        let l = self.app.s.timeline().layer(anicraft_engine::doc::LayerId(layer))?;
        l.keyframe_at(frame)?.script.clone()
    }
}

/// The movie with the playhead on its first script, a source keyframe on the top layer.
fn on_a_script() -> (Ui, u64) {
    let ui = open_panel(movie());
    let top = ui.app.s.timeline().layers[0].id.0;
    (ui, top)
}

#[test]
fn the_panel_is_the_tree_and_the_code_with_no_tabs_pickers_or_language_row() {
    let (ui, _) = on_a_script();
    let texts = ui.texts();
    // What the panel used to carry above the code: the Frame and Instance tabs, the Timeline and
    // Keyframe pickers, the Type row (Plug-in, Script) and a Language row.
    use egui::accesskit::Role;
    let found = |roles: &[Role], names: &[&str]| -> Vec<(Role, String)> { ui.nodes.values().filter(|n| roles.contains(&n.role()) && n.label().is_some_and(|l| names.contains(&l))).map(|n| (n.role(), n.label().unwrap_or_default().to_string())).collect() };
    assert_eq!(found(&[Role::ComboBox], &["Timeline", "Keyframe", "Plug-in", "Entry point"]), [], "no pickers");
    assert_eq!(found(&[Role::Button, Role::Tab, Role::RadioButton], &["Frame", "Instance", "Plug-in", "Script"]), [], "no tabs and no Type row");
    assert!(!texts.iter().any(|t| t == "Language"), "no language row: {texts:?}");
    // What it has: the tree, a location label, the code and the caret readout.
    assert!(ui.nodes.values().any(|n| n.role() == egui::accesskit::Role::Tree));
    assert!(texts.iter().any(|t| t.starts_with("Scene 1 › ") && t.ends_with(":1")), "the location names the scene (the movie has two), layer and frame: {texts:?}");
    assert!(ui.editor().is_some(), "the code is shown");
    assert!(ui.has("Line 1 of 1, Col 1"), "{texts:?}");
    assert!(!ui.has("Without code") && !ui.has("Use code") && !ui.has("Add action"), "no no-code toolbar or list editor: {texts:?}");
    assert!(ui.has("Runs"), "the no-code choices are in Properties › Frame actions: {texts:?}");
}

/// Opens Properties' Runs picker and picks `choice`.
fn runs(ui: &mut Ui, choice: &str) {
    open_runs(ui);
    ui.click(choice);
}

/// Opens the Runs picker (the combo box, not its row label, which has the same name).
fn open_runs(ui: &mut Ui) {
    let id = ui.nodes.iter().find(|(_, n)| n.role() == egui::accesskit::Role::ComboBox && n.label() == Some("Runs")).map(|(id, _)| *id).unwrap_or_else(|| panic!("no Runs picker: {:?}", ui.texts()));
    ui.act(id, Action::Click);
}

#[test]
fn the_location_names_the_symbol_inside_one_and_leaves_out_the_only_scene() {
    let mut ui = open_panel(movie());
    let loose = ui.items().iter().position(|(_, l, _)| l.starts_with("Loose")).expect("its group");
    ui.act(ui.items()[loose + 1].0, Action::Click);
    assert!(ui.texts().iter().any(|t| t.starts_with("Loose › ") && t.ends_with(":1")), "{:?}", ui.texts());
    // A movie with one scene says only where in it.
    let mut one = open_panel(Session::new(sample::interactive()));
    one.settle();
    let layer = one.app.s.timeline().layers[0].name.clone();
    assert!(one.texts().iter().any(|t| t.starts_with(&format!("{layer}:"))), "{:?}", one.texts());
    assert!(!one.texts().iter().any(|t| t.contains(" › ") && t.contains(&format!("{layer}:"))), "no scene name when the movie has one scene: {:?}", one.texts());
}

#[test]
fn the_caret_readout_counts_lines_and_columns() {
    let text = "ab\ncde\n\nf";
    assert_eq!(crate::actions_panel::caret_position(text, 0), (1, 1, 4));
    let after_newline = crate::actions_panel::caret_position(text, 3);
    assert_eq!((after_newline.0, after_newline.1), (2, 1), "past a line break the column starts over");
    let end = crate::actions_panel::caret_position(text, text.chars().count());
    assert!(end.0 == end.2 && end.1 > 1, "at the end it is on the last line, after its text: {end:?}");
    let multibyte = crate::actions_panel::caret_position("é€\nx", 2);
    assert_eq!((multibyte.0, multibyte.1), (1, 3), "columns count characters, not bytes");
    let tabbed = crate::actions_panel::caret_position("\ta", 1);
    assert_eq!(tabbed.1, 2, "a tab is one column");
}

#[test]
fn typing_on_a_keyframe_with_nothing_creates_a_script() {
    let mut ui = open_panel(movie());
    let top = ui.app.s.timeline().layers[0].id.0;
    ui.app.run("layer.select", json!({"layer": top}));
    ui.app.run("timeline.goto", json!({"frame": 10}));
    ui.app.run("timeline.insert_blank_keyframe", json!({}));
    ui.settle();
    assert!(ui.held(top, 10).is_none());
    assert_eq!(ui.editor().unwrap_or_default(), "", "the empty keyframe shows the code, empty");
    let editor = ui.nodes.iter().find(|(_, n)| n.label() == Some("Frame script")).map(|(id, _)| *id).expect("the editor");
    ui.act(editor, Action::Focus);
    ui.frame(vec![Event::Text("stop();".into())]);
    ui.settle();
    assert!(matches!(ui.held(top, 10), Some(FrameScript::Source(s)) if s.text == "stop();"), "{:?}", ui.held(top, 10));
}

#[test]
fn a_keyframe_switches_to_an_action_list_in_properties_and_back_one_undo_step_each() {
    let (mut ui, top) = on_a_script();
    assert!(matches!(ui.held(top, 0), Some(FrameScript::Source(_))));
    // Runs › Action list: the script goes (one undo step), the list editor is in Properties and
    // the panel says what the keyframe runs, read-only.
    runs(&mut ui, "Action list");
    assert!(ui.held(top, 0).is_none(), "the script is gone: {:?}", ui.held(top, 0));
    assert!(ui.has("Add action") && ui.editor().is_none(), "the list editor, and no code: {:?}", ui.texts());
    assert!(ui.has("This keyframe runs an action list, not code."), "{:?}", ui.texts());
    ui.app.run("edit.undo", json!({}));
    ui.settle();
    assert!(matches!(ui.held(top, 0), Some(FrameScript::Source(s)) if s.text == "stop();"), "one undo brings the script back");
    assert!(ui.editor().is_some() && !ui.has("Add action"));
    // Again, and an action added: the keyframe holds a list, the tree and the panel say so.
    runs(&mut ui, "Action list");
    ui.click("Add action");
    let first = anicraft_engine::doc::actions::KINDS[0].1;
    ui.click(first);
    assert!(matches!(ui.held(top, 0), Some(FrameScript::Actions(a)) if a.len() == 1), "{:?}", ui.held(top, 0));
    assert!(ui.items().iter().any(|(_, l, _)| l.ends_with("· action list")), "the tree lists the keyframe: {:?}", ui.items().iter().map(|r| r.1.clone()).collect::<Vec<_>>());
    assert!(ui.texts().iter().any(|t| t.starts_with("1. ")), "the panel lists what it does: {:?}", ui.texts());
    // Runs › Code: the list goes, the code editor is back, empty.
    runs(&mut ui, "Code");
    assert!(ui.held(top, 0).is_none());
    assert_eq!(ui.editor().as_deref().map(str::is_empty), Some(true), "{:?}", ui.texts());
    ui.app.run("edit.undo", json!({}));
    ui.settle();
    assert!(matches!(ui.held(top, 0), Some(FrameScript::Actions(a)) if a.len() == 1), "and that was one undo step too");
    assert!(ui.has("Add action"), "the list editor shows it again");
}

#[test]
fn a_plug_in_entry_is_offered_only_when_a_frame_script_plug_in_is_installed() {
    let none = runs_choices(false, Holds::Script);
    assert!(!none.iter().any(|c| c.0 == Holds::Plugin), "no plug-in installed: code and the action list");
    assert!(runs_choices(true, Holds::Script).iter().any(|c| c.0 == Holds::Plugin));
    assert!(runs_choices(false, Holds::Plugin).iter().any(|c| c.0 == Holds::Plugin), "one the keyframe holds stays listed");
    // In Properties: nothing is installed in a new session, so the picker has no plug-in entry.
    let (mut ui, _) = on_a_script();
    open_runs(&mut ui);
    assert!(ui.has("Action list"), "{:?}", ui.texts());
    assert!(!ui.has("Plug-in entry"), "no greyed or failing plug-in choice: {:?}", ui.texts());
}

#[test]
fn a_plug_in_entry_that_is_not_installed_is_listed_and_can_go_back_to_code() {
    let (mut ui, top) = on_a_script();
    ui.app.run("actions.set", json!({"layer": top, "frame": 0, "plugin": "missing.plugin", "entry": "main"}));
    ui.settle();
    assert!(matches!(ui.held(top, 0), Some(FrameScript::Plugin(_))));
    assert!(ui.items().iter().any(|(_, l, _)| l.ends_with("· plug-in")), "the tree lists it: {:?}", ui.items().iter().map(|r| r.1.clone()).collect::<Vec<_>>());
    assert!(ui.texts().iter().any(|t| t.contains("isn't installed here")), "it is still shown, as it is kept: {:?}", ui.texts());
    assert!(ui.has("This keyframe runs a plug-in entry, not code."), "{:?}", ui.texts());
    runs(&mut ui, "Code");
    assert!(ui.held(top, 0).is_none());
    assert!(ui.editor().is_some());
}

#[test]
fn the_tree_lists_scripts_action_lists_and_plug_in_entries_but_not_empty_keyframes() {
    let mut s = movie();
    s.execute("scene.select", &json!({"scene": 0})).unwrap();
    let top = s.timeline().layers[0].id.0;
    let held = |s: &Session| -> Vec<Holds> { rows(&s.doc, &HashSet::new()).into_iter().filter_map(|r| if let Row::Script { script, .. } = r { Some(script.holds) } else { None }).collect() };
    let before = held(&s);
    s.execute("layer.select", &json!({"layer": top})).unwrap();
    for (frame, what) in [(60u32, json!({"actions": [{"op": "stop"}]})), (61, json!({"plugin": "x.y"}))] {
        s.execute("timeline.goto", &json!({"frame": frame})).unwrap();
        s.execute("timeline.insert_keyframe", &json!({})).unwrap();
        let mut p = what;
        p["layer"] = json!(top);
        p["frame"] = json!(frame);
        s.execute("actions.set", &p).unwrap();
    }
    s.execute("timeline.goto", &json!({"frame": 62})).unwrap();
    s.execute("timeline.insert_blank_keyframe", &json!({})).unwrap();
    let now = held(&s);
    assert_eq!(now.len(), before.len() + 2, "the list and the plug-in entry have rows, the empty keyframe has none");
    assert!(now.contains(&Holds::Actions) && now.contains(&Holds::Plugin));
    script(&mut s, None, top, 62, "play();");
    assert_eq!(held(&s).len(), before.len() + 3);
}

// ----- line and column readout, and Go to Line (#724) -----------------------------------------

/// A script of four lines on the top layer's first keyframe.
fn four_lines() -> Session {
    let mut s = Session::new(sample::interactive());
    s.execute("scene.select", &json!({"scene": 0})).unwrap();
    let top = s.doc.timeline(0).layers[0].id.0;
    script(&mut s, None, top, 0, "one\ntwo\nthree\nfour");
    s
}

/// The dialog's line field, as a screen reader meets it.
fn line_field(ui: &Ui) -> NodeId {
    ui.nodes.iter().find(|(_, n)| n.label() == Some("Line number")).map(|(id, _)| *id).unwrap_or_else(|| panic!("no line field: {:?}", ui.texts()))
}

#[test]
fn the_readout_is_empty_when_no_code_is_shown() {
    let (mut ui, _) = on_a_script();
    assert!(ui.has("Line 1 of 1, Col 1"), "the readout is under the code: {:?}", ui.texts());
    runs(&mut ui, "Action list");
    assert!(ui.editor().is_none(), "the action list takes the code's place");
    assert!(ui.app.actions.caret.is_none(), "nothing to read out");
    assert!(!ui.texts().iter().any(|t| t.contains(", Col ")), "the readout is gone: {:?}", ui.texts());
}

#[test]
fn go_to_line_opens_with_the_caret_line_and_moves_the_caret_to_its_start() {
    let mut ui = open_panel(four_lines());
    assert!(ui.has("Line 1 of 4, Col 1"), "{:?}", ui.texts());
    ui.app.invoke("script.goto_line");
    ui.settle();
    assert!(ui.has("Go to Line"), "the dialog is up: {:?}", ui.texts());
    assert_eq!(ui.nodes[&line_field(&ui)].value(), Some("1"), "the field holds the current line");
    // Type the line: the field opened with its text selected.
    ui.frame(vec![Event::Text("3".into())]);
    ui.settle();
    ui.click("OK");
    assert_eq!(ui.app.actions.caret, Some((3, 1, 4)), "the caret went to line 3, column 1");
    assert_eq!(ui.focused_label().as_deref(), Some("Frame script"), "the keyboard is back in the code");
    assert!(ui.app.status.as_ref().is_some_and(|s| s.text == "Line 3, column 1"), "the move is announced: {:?}", ui.app.status.as_ref().map(|s| s.text.clone()));
    // Opening again pre-fills with where the caret now is.
    ui.app.invoke("script.goto_line");
    ui.settle();
    assert_eq!(ui.nodes[&line_field(&ui)].value(), Some("3"));
    // Return in the field confirms too.
    ui.frame(vec![Event::Text("2".into())]);
    ui.settle();
    ui.press(egui::Key::Enter, egui::Modifiers::NONE);
    assert_eq!(ui.app.actions.caret.map(|(l, c, _)| (l, c)), Some((2, 1)));
}

#[test]
fn escape_and_cancel_close_go_to_line_without_moving_the_caret() {
    let mut ui = open_panel(four_lines());
    // First go somewhere so Cancel has somewhere to leave alone.
    ui.app.invoke("script.goto_line");
    ui.settle();
    ui.frame(vec![Event::Text("3".into())]);
    ui.settle();
    ui.click("OK");
    let after = ui.app.actions.caret;
    assert_eq!(after.map(|(l, _, _)| l), Some(3));
    // Escape.
    ui.app.invoke("script.goto_line");
    ui.settle();
    ui.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!ui.has("Go to Line"), "the dialog is gone: {:?}", ui.texts());
    assert_eq!(ui.app.actions.caret, after, "the caret did not move");
    assert_eq!(ui.focused_label().as_deref(), Some("Frame script"), "the keyboard is back in the code");
    // Cancel, after typing another line.
    ui.app.invoke("script.goto_line");
    ui.settle();
    ui.frame(vec![Event::Text("1".into())]);
    ui.settle();
    ui.click("Cancel");
    assert!(!ui.has("Go to Line"));
    assert_eq!(ui.app.actions.caret, after, "Cancel leaves the caret too");
    assert_eq!(ui.focused_label().as_deref(), Some("Frame script"));
}

#[test]
fn a_problem_moves_the_caret_and_announces_where_it_went() {
    let mut s = Session::new(sample::interactive());
    s.execute("scene.select", &json!({"scene": 0})).unwrap();
    let top = s.doc.timeline(0).layers[0].id.0;
    script(&mut s, None, top, 0, "stop();\nswitch (x) {}");
    let mut ui = open_panel(s);
    let problem = ui
        .nodes
        .iter()
        .find(|(_, n)| {
            (n.label().is_some_and(|l| l.starts_with("Line 2, column")) || n.value().is_some_and(|v| v.starts_with("Line 2, column"))) && n.supports_action(Action::Click)
        })
        .map(|(id, _)| *id)
        .unwrap_or_else(|| panic!("no problem row: {:?}", ui.texts()));
    ui.act(problem, Action::Click);
    assert_eq!(ui.app.actions.caret.map(|(l, c, _)| (l, c)), Some((2, 1)), "the caret is on the problem");
    assert!(ui.app.status.as_ref().is_some_and(|s| s.text == "Line 2, column 1"), "and it is announced: {:?}", ui.app.status.as_ref().map(|s| s.text.clone()));
}

// ----- the code's view options (#725) ---------------------------------------------------------

/// The code editor's place on screen, as a screen reader meets it.
fn editor_rect(ui: &Ui) -> egui::Rect {
    let b = ui
        .nodes
        .values()
        .find(|n| n.role() == egui::accesskit::Role::MultilineTextInput && n.label() == Some("Frame script"))
        .and_then(|n| n.bounds())
        .unwrap_or_else(|| panic!("no editor on screen: {:?}", ui.texts()));
    egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32))
}

#[test]
fn hiding_line_numbers_takes_the_gutter_away_and_gives_the_code_its_width() {
    let (mut ui, _) = on_a_script();
    let with = editor_rect(&ui);
    ui.app.run("script.line_numbers", json!({"on": false}));
    ui.settle();
    let without = editor_rect(&ui);
    assert!(without.left() < with.left(), "the gutter is gone: {with:?} then {without:?}");
    assert!(without.width() > with.width(), "the code takes the gutter's width: {with:?} then {without:?}");
    assert!(!ui.app.prefs.line_numbers, "the choice is kept with the preferences");
    assert!(ui.app.status.as_ref().is_some_and(|s| s.text == "Line numbers hidden"), "the change is announced: {:?}", ui.app.status.as_ref().map(|s| s.text.clone()));
    // Back on, the gutter returns and the code gives the room back.
    ui.app.run("script.line_numbers", json!({"on": true}));
    ui.settle();
    let back = editor_rect(&ui);
    assert!(back.left() > without.left() && back.width() < without.width());
    assert!(ui.app.prefs.line_numbers);
}

#[test]
fn wrap_and_invisible_marks_change_how_the_code_shows_and_not_the_script() {
    let mut s = Session::new(sample::interactive());
    s.execute("scene.select", &json!({"scene": 0})).unwrap();
    let top = s.doc.timeline(0).layers[0].id.0;
    let text = "var a_long_name = 1;\n\tstop();";
    script(&mut s, None, top, 0, text);
    let mut ui = open_panel(s);
    assert_eq!(ui.editor().as_deref(), Some(text));
    ui.app.run("script.word_wrap", json!({"on": true}));
    ui.settle();
    assert_eq!(ui.editor().as_deref(), Some(text), "wrapping never rewrites the script");
    assert!(ui.app.s.script_view.word_wrap && ui.app.prefs.word_wrap, "on, and kept with the preferences");
    assert!(ui.app.status.as_ref().is_some_and(|s| s.text == "Word wrap on"), "{:?}", ui.app.status.as_ref().map(|s| s.text.clone()));
    ui.app.run("script.invisibles", json!({"on": true}));
    ui.settle();
    assert_eq!(ui.editor().as_deref(), Some(text), "marks are drawn over the text, not in it");
    assert!(ui.app.s.script_view.invisibles && ui.app.prefs.invisibles);
    assert!(ui.app.status.as_ref().is_some_and(|s| s.text == "Invisible characters shown"), "{:?}", ui.app.status.as_ref().map(|s| s.text.clone()));
    // A long line with wrapping on stays one line of the script, however many rows it takes.
    assert_eq!(crate::actions_panel::caret_position(text, text.chars().count()), (2, 9, 2), "the line count is the script's, not the rows'");
}

#[test]
fn script_view_preferences_round_trip_and_older_files_open_with_the_defaults() {
    let older = crate::prefs::Prefs::from_json(r#"{"ui_scale": 1.25}"#);
    assert_eq!((older.word_wrap, older.invisibles, older.line_numbers, older.folding_margin), (false, false, true, true), "line numbers and the folding margin on, wrapping and marks off");
    let chosen = crate::prefs::Prefs { word_wrap: true, invisibles: true, line_numbers: false, folding_margin: false, ..Default::default() };
    let back = crate::prefs::Prefs::from_json(&serde_json::to_string(&chosen).unwrap());
    assert_eq!((back.word_wrap, back.invisibles, back.line_numbers, back.folding_margin), (true, true, false, false));
}

// ----- instance events, in Properties -------------------------------------------------------

/// The interactive sample with its Play button selected.
fn on_the_button() -> Ui {
    let mut ui = open_panel(Session::new(sample::interactive()));
    ui.app.run("layer.select", json!({"index": 1}));
    let id = ui.app.s.visible_elements().iter().find(|e| e.name == "play_btn").map(|e| e.id.0).expect("the Play button");
    ui.app.run("element.select", json!({"ids": [id]}));
    ui.settle();
    ui
}

fn events_of_the_button(ui: &Ui) -> Vec<ButtonEvent> {
    let e = ui.app.s.visible_elements().into_iter().find(|e| e.name == "play_btn").expect("the button");
    match &e.kind {
        ElementKind::Symbol { events, .. } => events.iter().map(|h| h.event).collect(),
        _ => Vec::new(),
    }
}

#[test]
fn a_buttons_events_are_edited_in_properties_not_in_the_actions_panel() {
    let mut ui = on_the_button();
    assert!(ui.has("Events"), "Properties has an Events section for one selected button: {:?}", ui.texts());
    assert!(!ui.has("Instance") || ui.nodes.values().all(|n| n.label() != Some("Instance") || n.role() != egui::accesskit::Role::Button), "the Actions panel has no Instance tab");
    let had = events_of_the_button(&ui);
    assert!(!had.is_empty(), "the sample's button has an event");
    // Remove one through its button, then add it back from the menu: the same commands as ever.
    ui.click("Remove event");
    let after = events_of_the_button(&ui);
    assert_eq!(after.len(), had.len() - 1);
    ui.click("Add event");
    let back = had.iter().find(|e| !after.contains(e)).copied().expect("the removed event");
    ui.click(back.label());
    assert_eq!(events_of_the_button(&ui).len(), had.len(), "and the event is back");
    ui.app.run("edit.undo", json!({}));
    assert_eq!(events_of_the_button(&ui).len(), had.len() - 1, "adding it was one undo step");
}

#[test]
fn no_events_section_for_several_selected_or_none() {
    let mut ui = on_the_button();
    assert!(ui.has("Events"));
    ui.app.run("edit.select_all", json!({}));
    ui.settle();
    assert!(ui.app.s.selected_elements().len() > 1, "the button is selected with others");
    assert!(!ui.has("Events"), "events are edited for one instance at a time");
    ui.app.run("edit.deselect", json!({}));
    ui.settle();
    assert!(!ui.has("Events"), "nothing selected: {:?}", ui.texts());
}

#[test]
fn an_input_texts_change_event_is_edited_in_properties() {
    let mut ui = open_panel(Session::new(sample::interactive()));
    ui.app.run("text.create", json!({"x": 40.0, "y": 40.0, "text": "Name"}));
    let id = ui.app.s.visible_elements().iter().find(|e| matches!(e.kind, ElementKind::Text(_))).map(|e| e.id.0).expect("the text");
    ui.app.run("element.select", json!({"ids": [id]}));
    ui.app.run("text.field", json!({"type": "input"}));
    ui.settle();
    assert!(ui.has("Add change event"), "{:?}", ui.texts());
    ui.click("Add change event");
    let field = |ui: &Ui| ui.app.s.selected_elements().into_iter().find_map(|(_, e)| if let ElementKind::Text(t) = &e.kind { t.field.as_ref().map(|f| f.on_change.len()) } else { None });
    assert_eq!(field(&ui), Some(1), "the event holds an action");
    ui.click("Remove event");
    assert_eq!(field(&ui), Some(0));
}


// ----- folding and the caret's block (#722) --------------------------------------------------

/// A movie whose top layer's first keyframe keeps `text`.
fn with_script(text: &str) -> (Session, u64) {
    let mut s = Session::new(sample::interactive());
    s.execute("scene.select", &json!({"scene": 0})).unwrap();
    let top = s.doc.timeline(0).layers[0].id.0;
    script(&mut s, None, top, 0, text);
    (s, top)
}

/// The line numbers as the gutter shows them, one entry per logical line.
fn gutter_numbers(ui: &Ui) -> Vec<String> {
    ui.nodes
        .values()
        .filter(|n| n.role() == egui::accesskit::Role::Label)
        .filter_map(|n| n.value())
        .find(|v| v.contains('\n') && v.lines().all(|l| l.trim().parse::<u32>().is_ok()))
        .map(|v| v.lines().map(|l| l.trim().to_string()).collect())
        .unwrap_or_default()
}

#[test]
fn folding_a_block_hides_its_lines_skips_their_numbers_and_keeps_the_script() {
    let text = "function greet():void {\n    trace(\"hi\");\n}\nstop();";
    let (s, top) = with_script(text);
    let mut ui = open_panel(s);
    assert_eq!(ui.editor().as_deref(), Some(text));
    assert!(ui.has("Fold line 1"), "the function's fold box is a button: {:?}", ui.texts());
    assert_eq!(ui.nodes[&ui.find("Fold line 1").unwrap()].is_expanded(), Some(true), "the block says it is open");
    ui.click("Fold line 1");
    // Its inner lines are hidden, the outside line stays, and the numbers skip what is hidden.
    assert_eq!(ui.editor().as_deref(), Some("function greet():void {\nstop();"), "the script shows the block's first line and the rest");
    assert_eq!(gutter_numbers(&ui), ["1", "4"], "the numbers skip the hidden lines");
    assert!(ui.has("Unfold line 1"), "the box turns into an unfold button: {:?}", ui.texts());
    assert_eq!(ui.nodes[&ui.find("Unfold line 1").unwrap()].is_expanded(), Some(false), "and says it is closed");
    // The document still holds every line, byte for byte.
    assert!(matches!(ui.held(top, 0), Some(FrameScript::Source(s)) if s.text == text), "{:?}", ui.held(top, 0));
    assert!(ui.app.status.as_ref().is_some_and(|s| s.text == "Folded lines 1 to 3"), "the fold is announced: {:?}", ui.app.status.as_ref().map(|s| s.text.clone()));
    // Unfolding brings every line back cleanly.
    ui.click("Unfold line 1");
    assert_eq!(ui.editor().as_deref(), Some(text));
    assert_eq!(gutter_numbers(&ui), ["1", "2", "3", "4"]);
    assert!(matches!(ui.held(top, 0), Some(FrameScript::Source(s)) if s.text == text));
    assert!(ui.app.status.as_ref().is_some_and(|s| s.text == "Unfolded lines 1 to 3"));
}

#[test]
fn folding_and_unfolding_every_block_leaves_the_script_alone() {
    let text = "function f():void {\n    trace(1);\n}\nvar a:Array = [\n    1,\n    2\n];";
    let (s, top) = with_script(text);
    let mut ui = open_panel(s);
    ui.app.run("script.fold_all", json!({"fold": true}));
    ui.settle();
    assert_eq!(ui.app.s.script_view.folds.len(), 2, "the function and the array");
    assert_eq!(ui.editor().as_deref(), Some("function f():void {\nvar a:Array = ["), "only each block's first line shows");
    assert_eq!(gutter_numbers(&ui), ["1", "4"]);
    assert!(matches!(ui.held(top, 0), Some(FrameScript::Source(s)) if s.text == text), "the script is untouched");
    assert!(ui.app.status.as_ref().is_some_and(|s| s.text == "Folded every block"), "{:?}", ui.app.status.as_ref().map(|s| s.text.clone()));
    ui.app.run("script.fold_all", json!({"fold": false}));
    ui.settle();
    assert!(ui.app.s.script_view.folds.is_empty());
    assert_eq!(ui.editor().as_deref(), Some(text));
    assert_eq!(gutter_numbers(&ui), ["1", "2", "3", "4", "5", "6", "7"]);
}

#[test]
fn hiding_the_folding_margin_takes_it_away_and_keeps_the_choice() {
    let (s, _) = with_script("function f():void {\n    stop();\n}");
    let mut ui = open_panel(s);
    let with = editor_rect(&ui);
    ui.app.run("script.folding_margin", json!({"on": false}));
    ui.settle();
    let without = editor_rect(&ui);
    assert!(without.left() < with.left(), "the margin is gone: {with:?} then {without:?}");
    assert!(without.width() > with.width(), "the code takes its width: {with:?} then {without:?}");
    assert!(!ui.app.s.script_view.folding_margin && !ui.app.prefs.folding_margin, "the choice is kept with the preferences");
    assert!(ui.app.status.as_ref().is_some_and(|s| s.text == "Folding margin hidden"), "{:?}", ui.app.status.as_ref().map(|s| s.text.clone()));
    ui.app.run("script.folding_margin", json!({"on": true}));
    ui.settle();
    let back = editor_rect(&ui);
    assert!(back.left() > without.left() && back.width() < without.width());
    assert!(ui.app.prefs.folding_margin);
}

#[test]
fn editing_with_a_block_folded_opens_it_first_and_keeps_every_hidden_line() {
    let text = "function greet():void {\n    trace(\"hi\");\n}\nstop();";
    let (s, top) = with_script(text);
    let mut ui = open_panel(s);
    ui.click("Fold line 1");
    assert!(ui.editor().as_deref().is_some_and(|shown| shown.lines().count() < text.lines().count()), "the block is closed");
    // Taking the keyboard opens it first: typing can never land on a hidden line.
    let editor = ui.nodes.iter().find(|(_, n)| n.label() == Some("Frame script")).map(|(id, _)| *id).expect("the editor");
    ui.act(editor, Action::Focus);
    assert!(ui.app.s.script_view.folds.is_empty(), "no block stays folded under the keyboard");
    assert_eq!(ui.editor().as_deref(), Some(text), "every hidden line is back");
    assert!(ui.app.status.as_ref().is_some_and(|s| s.text == "Blocks unfolded to edit"), "{:?}", ui.app.status.as_ref().map(|s| s.text.clone()));
    ui.frame(vec![Event::Text("// edit\n".into())]);
    ui.settle();
    assert!(
        matches!(ui.held(top, 0), Some(FrameScript::Source(s)) if s.text.starts_with("// edit\n") && s.text.ends_with(text)),
        "the typed line is added and every original line is still there: {:?}",
        ui.held(top, 0)
    );
}
