//! The Actions panel as a person meets it (#748): the tree and the code and nothing else; the
//! no-code choices on a keyframe and the events of an instance, which are in Properties.

use crate::actions_panel::Holds;
use crate::frame_actions::runs_choices;
use crate::script_navigator::{Row, rows};
use crate::script_navigator_tests::{Ui, movie, open_panel, script};
use anicraft_engine::Session;
use anicraft_engine::doc::actions::{ButtonEvent, FrameScript};
use anicraft_engine::doc::{ElementKind, sample};
use egui::accesskit::{Action, Node, NodeId, Role};
use egui::{Event, Key, Modifiers};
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

    /// The column the caret readout under the code says.
    fn caret_col(&self) -> Option<u32> {
        self.texts().iter().find_map(|t| {
            let at = t.find("Col ")?;
            t.get(at + 4..)?.split_whitespace().next()?.parse().ok()
        })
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

fn lead(line: &str) -> usize {
    line.chars().take_while(|c| *c == ' ' || *c == '\t').count()
}

/// A blank keyframe with the code editor on screen, and its layer.
fn blank_editor() -> (Ui, u64) {
    let mut ui = open_panel(movie());
    let top = ui.app.s.timeline().layers[0].id.0;
    ui.app.run("layer.select", json!({"layer": top}));
    ui.app.run("timeline.goto", json!({"frame": 10}));
    ui.app.run("timeline.insert_blank_keyframe", json!({}));
    ui.settle();
    (ui, top)
}

fn focus_editor(ui: &mut Ui) {
    let id = ui.find("Frame script").unwrap_or_else(|| panic!("no editor: {:?}", ui.texts()));
    ui.act(id, Action::Focus);
}

fn type_in(ui: &mut Ui, text: &str) {
    ui.frame(vec![Event::Text(text.into())]);
    ui.settle();
}

fn code(ui: &Ui) -> String {
    ui.editor().unwrap_or_else(|| panic!("no script text: {:?}", ui.texts()))
}

#[test]
fn typing_a_bracket_closes_the_pair_and_a_typed_closer_does_not_step_over() {
    let (mut ui, _) = blank_editor();
    focus_editor(&mut ui);
    type_in(&mut ui, "(");
    let paired = code(&ui);
    let mid = ui.editor_range().expect("the caret after the pair");
    let chars: Vec<char> = paired.chars().collect();
    assert_eq!(mid.0, mid.1, "the caret is not a selection");
    assert_eq!((chars.get(mid.0.saturating_sub(1)).copied(), chars.get(mid.0).copied()), (Some('('), Some(')')), "the caret sits between the pair: {paired:?} at {mid:?}");
    type_in(&mut ui, ")");
    assert_eq!(code(&ui), paired, "the closer that was just inserted is stepped over");
    let after = ui.editor_range().expect("the caret moved");
    assert!(after.0 > mid.0 && after.0 == after.1, "the caret moved past that closer: {after:?}");

    // A closer already in the script, with no mark from this editor, is typed in.
    ui.app.run("script.set", json!({"text": "()"}));
    ui.settle();
    focus_editor(&mut ui);
    ui.editor_select(1, 1);
    type_in(&mut ui, ")");
    assert_eq!(code(&ui).chars().filter(|c| *c == ')').count(), 2, "a closer the editor did not insert is a character: {:?}", code(&ui));

    // A character typed over a selection replaces it, and a paste is kept as pasted.
    ui.app.run("script.set", json!({"text": "abcd"}));
    ui.settle();
    focus_editor(&mut ui);
    ui.editor_select(0, 4);
    type_in(&mut ui, "(");
    assert_eq!(code(&ui), "(", "a selection is replaced, not wrapped");
    ui.editor_select(1, 1);
    ui.frame(vec![Event::Paste("(\n  {".into())]);
    ui.settle();
    assert_eq!(code(&ui), "((\n  {", "pasted text is not closed or re-indented");
}

#[test]
fn return_keeps_the_indent_and_opens_a_line_between_braces() {
    let (mut ui, _) = blank_editor();
    ui.app.run("script.set", json!({"text": "  xy"}));
    ui.settle();
    focus_editor(&mut ui);
    let end = "  xy".chars().count();
    ui.editor_select(end, end);
    ui.press(Key::Enter, Modifiers::NONE);
    let text = code(&ui);
    let lines: Vec<&str> = text.split('\n').collect();
    assert!(lines.len() > 1, "{text:?}");
    assert_eq!(lead(lines[0]), lead(lines[1]), "the new line keeps this line's indent: {lines:?}");
    assert!(lines[0].contains("xy") && lines[1].trim().is_empty());

    let src = "  {} else {";
    let at = src.chars().position(|c| c == '{').expect("the brace") + 1;
    ui.app.run("script.set", json!({"text": src}));
    ui.settle();
    focus_editor(&mut ui);
    ui.editor_select(at, at);
    ui.press(Key::Enter, Modifiers::NONE);
    let text = code(&ui);
    let lines: Vec<&str> = text.split('\n').collect();
    assert!(lines.len() >= 3, "the closer moves to its own line: {text:?}");
    assert!(lead(lines[1]) > lead(lines[0]), "the line between is indented further: {lines:?}");
    assert_eq!(lead(lines[0]), lead(lines[2]), "the closer keeps the outer indent: {lines:?}");
    assert!(lines[2].trim_start().starts_with('}') && lines.iter().any(|l| l.contains("else")), "what followed the closer stays: {lines:?}");
    let caret = ui.editor_range().expect("the caret").1;
    assert_eq!(text.chars().take(caret).filter(|c| *c == '\n').count(), 1, "the caret is on the line between");
}

#[test]
fn tab_inserts_spaces_on_one_line_and_indents_and_outdents_several() {
    let (mut ui, _) = blank_editor();
    ui.app.run("script.set", json!({"text": "keep"}));
    ui.settle();
    focus_editor(&mut ui);
    ui.editor_select(4, 4);
    ui.press(Key::Tab, Modifiers::NONE);
    let once = code(&ui);
    assert!(once.starts_with("keep") && once.chars().any(char::is_whitespace) && !once.contains('\t'), "a caret on one line inserts spaces there: {once:?}");
    ui.press(Key::Z, Modifiers::COMMAND);
    assert_eq!(code(&ui), "keep", "that insert is one undo step");

    let src = "aa\nbb\ncc";
    let end = "aa\nbb\n".chars().count();
    ui.app.run("script.set", json!({"text": src}));
    ui.settle();
    focus_editor(&mut ui);
    ui.editor_select(0, end);
    ui.press(Key::Tab, Modifiers::NONE);
    let text = code(&ui);
    let lines: Vec<&str> = text.split('\n').collect();
    assert!(lead(lines[0]) > 0 && lead(lines[1]) > 0, "the lines the selection covers are indented: {lines:?}");
    assert_eq!(lead(lines[2]), 0, "a line the selection only ends on is left alone: {lines:?}");
    assert!(lines[0].contains("aa") && lines[1].contains("bb") && lines[2].contains("cc"));
    let (anchor, primary) = ui.editor_range().expect("the selection grew to the lines");
    assert!(primary > anchor, "the selection still covers more than a caret");
    ui.press(Key::Tab, Modifiers::SHIFT);
    assert_eq!(code(&ui), src, "outdent gives back what indent added");
}

#[test]
fn indent_comment_and_duplicate_are_commands_and_each_undoes_alone() {
    let (mut ui, _) = blank_editor();
    focus_editor(&mut ui);
    type_in(&mut ui, "x");
    ui.press(Key::CloseBracket, Modifiers::COMMAND);
    let indented = code(&ui);
    assert!(indented.contains('x') && lead(indented.lines().next().unwrap_or("")) > lead("x"), "the indent command indents the caret's line: {indented:?}");
    ui.press(Key::Z, Modifiers::COMMAND);
    assert_eq!(code(&ui), "x", "undo removes the indent and leaves the typing");
    ui.press(Key::Z, Modifiers::COMMAND);
    assert_eq!(code(&ui), "", "the typing was its own step");

    let src = "keep\n\n    note";
    ui.app.run("script.set", json!({"text": src}));
    ui.settle();
    focus_editor(&mut ui);
    ui.editor_select(0, src.chars().count());
    ui.press(Key::Slash, Modifiers::COMMAND);
    let text = code(&ui);
    let lines: Vec<&str> = text.split('\n').collect();
    assert!(lines[0].starts_with("//") && !lines[0][2..].starts_with("//"), "the mark goes at column 0: {lines:?}");
    assert!(lines[1].trim().is_empty(), "a blank line is unchanged: {lines:?}");
    assert!(lines[2].starts_with("//"), "an indented line is commented too: {lines:?}");
    ui.press(Key::Slash, Modifiers::COMMAND);
    assert_eq!(code(&ui), src, "the same command takes the mark off again");

    ui.app.run("script.set", json!({"text": "alpha\nbeta"}));
    ui.settle();
    focus_editor(&mut ui);
    ui.editor_select(1, 1);
    ui.press(Key::D, Modifiers::COMMAND | Modifiers::ALT);
    let text = code(&ui);
    let lines: Vec<&str> = text.split('\n').collect();
    assert_eq!(lines[0], lines[1], "the caret's line is copied under it: {text:?}");
    assert_eq!(lines.get(2).copied(), Some("beta"));
    let at = ui.editor_range().expect("the caret moved onto the copy");
    assert_eq!(at.0, at.1);
    let col = at.0 - lines[0].chars().count() - 1;
    assert_eq!(col, 1, "the caret keeps its column on the copy");
}

#[test]
fn escape_leaves_the_editor_and_the_next_tab_does_not_indent() {
    let (mut ui, _) = blank_editor();
    ui.app.run("script.set", json!({"text": "keep"}));
    ui.settle();
    focus_editor(&mut ui);
    assert_eq!(ui.focused_label().as_deref(), Some("Frame script"));
    ui.press(Key::Escape, Modifiers::NONE);
    ui.press(Key::Tab, Modifiers::NONE);
    assert_ne!(ui.focused_label().as_deref(), Some("Frame script"), "Tab after Escape is not still in the editor");
    assert_eq!(code(&ui), "keep", "that Tab did not indent the script");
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

/// The path text in an instance row: the name, then the path that would be inserted.
fn path_of(label: &str) -> &str {
    label.split_once(',').map(|(_, path)| path.trim()).unwrap_or(label)
}

fn has_root_segment(path: &str) -> bool {
    path.split('.').any(|part| part.trim() == "root" || part.trim() == "_root")
}

/// Rows of the Insert Instance Path tree. The script navigator uses the same role, so the
/// name is what tells them apart.
fn path_rows(ui: &Ui) -> Vec<(NodeId, String, Node)> {
    ui.items().into_iter().filter(|(_, label, _)| label.starts_with("ball_mc") || label.starts_with("wheel_mc")).collect()
}

fn click_insert(ui: &mut Ui) {
    let id = ui.nodes.iter().find(|(_, n)| n.role() == Role::Button && n.label() == Some("Insert Instance Path")).map(|(id, _)| *id).unwrap_or_else(|| panic!("no Insert Instance Path button: {:?}", ui.texts()));
    ui.act(id, Action::Click);
}

/// A movie clip `ball_mc` that holds `wheel_mc`, on an empty keyframe.
fn ball_and_wheel() -> Session {
    let mut s = Session::new(anicraft_engine::doc::Document::default());
    let wheel = s.execute("library.new_symbol", &json!({"name": "Wheel", "kind": "movie_clip", "edit": false})).unwrap()["symbol"].as_u64().unwrap();
    let ball = s.execute("library.new_symbol", &json!({"name": "Ball", "kind": "movie_clip", "edit": false})).unwrap()["symbol"].as_u64().unwrap();
    s.execute("symbol.edit", &json!({"symbol": ball})).unwrap();
    let el = s.execute("library.place", &json!({"symbol": wheel})).unwrap()["element"].as_u64().unwrap();
    s.execute("instance.set_name", &json!({"element": el, "name": "wheel_mc"})).unwrap();
    s.execute("symbol.exit", &json!({"all": true})).unwrap();
    let el = s.execute("library.place", &json!({"symbol": ball})).unwrap()["element"].as_u64().unwrap();
    s.execute("instance.set_name", &json!({"element": el, "name": "ball_mc"})).unwrap();
    s
}

#[test]
fn choosing_an_instance_inserts_its_path_at_the_caret_and_escape_returns_to_the_editor() {
    let mut ui = open_panel(ball_and_wheel());
    let layer = ui.app.s.timeline().layers[0].id.0;
    assert!(ui.held(layer, 0).is_none(), "the keyframe has no script yet");
    click_insert(&mut ui);
    let rows = path_rows(&ui);
    let ball = rows.iter().find(|(_, label, _)| label.starts_with("ball_mc")).expect("the outer instance");
    let wheel = rows.iter().find(|(_, label, _)| label.starts_with("wheel_mc")).expect("the instance inside it");
    assert!(wheel.2.level() > ball.2.level(), "nested under the outer instance: {:?}", rows.iter().map(|r| (r.1.clone(), r.2.level())).collect::<Vec<_>>());
    assert!(ui.focused_label().is_some_and(|l| l.starts_with("ball_mc")), "the list takes the keyboard: {:?}", ui.focused_label());
    // Escape closes the window and the editor has the keyboard again.
    ui.press(Key::Escape, Modifiers::NONE);
    assert!(!ui.has("Relative"), "the window is closed: {:?}", ui.texts());
    assert_eq!(ui.focused_label().as_deref(), Some("Frame script"));
    click_insert(&mut ui);
    ui.click("Absolute");
    let absolute = path_rows(&ui).into_iter().find(|(_, label, _)| label.starts_with("wheel_mc")).expect("the inner row").1;
    let absolute_path = path_of(&absolute);
    assert!(has_root_segment(absolute_path) && absolute_path.contains("ball_mc"), "{absolute}");
    ui.click("Relative");
    let relative = path_rows(&ui).into_iter().find(|(_, label, _)| label.starts_with("wheel_mc")).expect("the inner row").1;
    let relative_path = path_of(&relative);
    assert!(!has_root_segment(relative_path), "{relative}");
    let (outer_at, inner_at) = (relative_path.find("ball_mc"), relative_path.find("wheel_mc"));
    assert!(outer_at < inner_at, "the outer name comes first: {relative_path}");
    let wheel_id = path_rows(&ui).into_iter().find(|(_, label, _)| label.starts_with("wheel_mc")).expect("the inner row").0;
    ui.act(wheel_id, Action::Click);
    let text = ui.editor().unwrap_or_default();
    assert!(text.find("ball_mc") < text.find("wheel_mc") && !has_root_segment(&text), "{text}");
    assert!(matches!(ui.held(layer, 0), Some(FrameScript::Source(s)) if s.text.find("ball_mc") < s.text.find("wheel_mc")), "an empty keyframe gains the script: {:?}", ui.held(layer, 0));
    assert!(!ui.has("Relative"), "choosing a row closes the window");
    assert_eq!(ui.focused_label().as_deref(), Some("Frame script"), "the editor takes the keyboard");
    ui.app.run("edit.undo", json!({}));
    ui.settle();
    assert_eq!(ui.editor().unwrap_or_default(), "");
    assert!(ui.held(layer, 0).is_none(), "that insert was one undo step");
    // Down from the outer instance, then Enter, inserts the inner path.
    click_insert(&mut ui);
    assert!(ui.focused_label().is_some_and(|l| l.starts_with("ball_mc")), "{:?}", ui.focused_label());
    ui.press(Key::ArrowDown, Modifiers::NONE);
    assert!(ui.focused_label().is_some_and(|l| l.starts_with("wheel_mc")), "{:?}", ui.focused_label());
    ui.press(Key::Enter, Modifiers::NONE);
    let typed = ui.editor().unwrap_or_default();
    assert!(typed.find("ball_mc") < typed.find("wheel_mc") && !has_root_segment(&typed), "{typed}");
    assert_eq!(ui.focused_label().as_deref(), Some("Frame script"));
    assert!(!ui.has("Relative"));
}

#[test]
fn splicing_a_path_keeps_what_is_around_the_caret_and_counts_characters() {
    let (mid, caret) = crate::instance_path::splice("abécd", 1, 3, "XY");
    assert!(mid.starts_with("aXY") && mid.ends_with("cd"), "{mid}");
    assert_eq!(caret, mid.find('c').expect("the kept suffix"), "the caret sits just after the inserted text");
    let (rev, _) = crate::instance_path::splice("abécd", 3, 1, "XY");
    assert_eq!(rev, mid, "a selection either way covers the same span");
    let (inside, at) = crate::instance_path::splice("éé", 1, 1, "z");
    assert_eq!(inside.chars().nth(1), Some('z'));
    assert!(inside.starts_with('é') && inside.ends_with('é'));
    assert_eq!(at, 2, "one character, not the bytes of é");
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

// ----- pinned scripts (#720) ----------------------------------------------------------------

/// A movie with a script called `pinned();` on the top layer of the first scene, so a pinned
/// tab's text is easy to tell from every other script's.
fn two_scenes() -> (anicraft_engine::Session, u64, u64) {
    let mut s = movie();
    s.execute("scene.select", &json!({"scene": 0})).unwrap();
    let top = s.timeline().layers[0].id.0;
    script(&mut s, None, top, 0, "pinned();");
    let credits = s.doc.scenes[1].timeline.layers[0].id.0;
    (s, top, credits)
}

#[test]
fn pinning_keeps_the_script_in_front_while_the_selection_moves_and_unpins_cleanly() {
    let (s, top, credits) = two_scenes();
    let mut ui = open_panel(s);
    let layer_name = ui.app.s.timeline().layer(anicraft_engine::doc::LayerId(top)).unwrap().name.clone();
    let tab = format!("Scene 1 › {layer_name}:1");
    assert_eq!(ui.editor().as_deref(), Some("pinned();"));
    ui.click("Pin");
    assert_eq!(ui.app.s.script_pins.len(), 1, "one tab");
    assert!(ui.has(&tab), "the tab names where the script lives: {:?}", ui.texts());
    let tab_node = ui.nodes.values().find(|n| n.label() == Some(tab.as_str())).expect("the tab's node");
    assert_eq!(tab_node.role(), Role::Tab, "a tab reads as a tab");
    assert_eq!(tab_node.is_selected(), Some(true), "the tab in front says so");
    let pin_node = ui.nodes.values().find(|n| n.label() == Some("Pin")).expect("the pin button's node");
    assert_eq!(pin_node.role(), Role::Button);
    assert_eq!(pin_node.toggled(), Some(true.into()), "the pin button shows pressed while a pinned tab is in front");
    // Move to the scene's other script: the pinned tab stays on the first.
    ui.app.run("find.goto", json!({"scene": 1, "layer": credits, "frame": 4}));
    ui.settle();
    assert_eq!(ui.editor().as_deref(), Some("pinned();"), "the pinned script is still in front, whatever is selected: {:?}", ui.texts());
    // The leading tab follows the selection.
    ui.click("Following frame");
    assert_eq!(ui.editor().as_deref(), Some("stop();"), "the following view shows the credits script");
    // A pinned tab brings its script back, and moving there again does not duplicate it.
    ui.click(&tab);
    assert_eq!(ui.editor().as_deref(), Some("pinned();"));
    ui.app.run("find.goto", json!({"scene": 0, "layer": top, "frame": 0}));
    ui.settle();
    ui.click("Following frame");
    ui.click("Pin");
    assert_eq!(ui.app.s.script_pins.len(), 1, "pinning an already-pinned script switches to it: {:?}", ui.texts());
    // Unpin All closes the tabs and leaves the following view.
    ui.app.run("find.goto", json!({"scene": 1, "layer": credits, "frame": 4}));
    ui.settle();
    ui.click("Following frame");
    ui.click("Pin");
    assert_eq!(ui.app.s.script_pins.len(), 2);
    ui.click("Unpin All");
    assert!(ui.app.s.script_pins.is_empty() && ui.app.s.script_pin_active.is_none());
    assert!(ui.has("Following frame"));
    assert_eq!(ui.editor().as_deref(), Some("stop();"), "the following view is still there");
}

#[test]
fn pinned_tabs_say_which_scene_or_symbol_their_layer_and_frame_are_in() {
    let mut s = movie();
    s.execute("scene.select", &json!({"scene": 0})).unwrap();
    let top = s.timeline().layers[0].id.0;
    s.execute("layer.rename", &json!({"layer": top, "name": "Layer 1"})).unwrap();
    script(&mut s, None, top, 0, "stop();");
    // The second scene gets the same layer name and a script on its first frame too.
    let credits = s.doc.scenes[1].timeline.layers[0].id.0;
    s.execute("scene.select", &json!({"scene": 1})).unwrap();
    s.execute("layer.select", &json!({"layer": credits})).unwrap();
    s.execute("timeline.goto", &json!({"frame": 0})).unwrap();
    s.execute("timeline.insert_keyframe", &json!({})).unwrap();
    script(&mut s, None, credits, 0, "play();");
    s.execute("scene.select", &json!({"scene": 0})).unwrap();
    let mut ui = open_panel(s);
    ui.app.run("script.pin", json!({"scene": 0, "layer": top, "frame": 0}));
    ui.app.run("script.pin", json!({"scene": 1, "layer": credits, "frame": 0}));
    ui.settle();
    // The same layer name and frame in two scenes are told apart by the scene they are in.
    assert!(ui.has("Scene 1 › Layer 1:1"), "{:?}", ui.texts());
    assert!(ui.has("Credits › Layer 1:1"), "{:?}", ui.texts());
    // A symbol's script says the symbol, not the scene it was pinned from.
    let loose = ui
        .app
        .s
        .doc
        .library
        .iter()
        .find(|x| x.name == "Loose")
        .map(|x| (x.id.0, x.timeline.layers[0].id.0, x.timeline.layers[0].name.clone()))
        .expect("the unplaced symbol");
    ui.app.run("script.pin", json!({"symbol": loose.0, "layer": loose.1, "frame": 0}));
    ui.settle();
    assert!(ui.has(&format!("Loose › {}:1", loose.2)), "{:?}", ui.texts());
}

#[test]
fn editing_a_pinned_tab_writes_its_own_keyframe_not_the_playhead() {
    let (s, top, credits) = two_scenes();
    let mut ui = open_panel(s);
    ui.app.run("script.pin", json!({"scene": 0, "layer": top, "frame": 0}));
    // The selection moves to the other scene and its script, while the pin stays in front.
    ui.app.run("find.goto", json!({"scene": 1, "layer": credits, "frame": 4}));
    ui.settle();
    assert_eq!(ui.editor().as_deref(), Some("pinned();"), "the pinned script is the one shown");
    let editor = ui.nodes.iter().find(|(_, n)| n.label() == Some("Frame script")).map(|(id, _)| *id).expect("the editor");
    ui.act(editor, Action::Focus);
    ui.frame(vec![Event::Text("x".into())]);
    ui.settle();
    let text = |ui: &Ui, scene: usize, layer: u64, frame: u32| -> Option<String> {
        ui.app
            .s
            .doc
            .scenes
            .get(scene)?
            .timeline
            .layer(anicraft_engine::doc::LayerId(layer))?
            .keyframe_at(frame)?
            .script
            .as_ref()
            .and_then(FrameScript::source)
            .map(|s| s.text.clone())
    };
    assert!(text(&ui, 0, top, 0).is_some_and(|t| t.contains('x')), "the pinned scene's keyframe was edited: {:?}", text(&ui, 0, top, 0));
    assert_eq!(text(&ui, 1, credits, 4).as_deref(), Some("stop();"), "the frame under the playhead was not");
}

#[test]
fn each_view_keeps_its_own_caret_while_another_tab_is_in_front() {
    let (s, top, credits) = two_scenes();
    let mut ui = open_panel(s);
    ui.app.run("script.pin", json!({"scene": 0, "layer": top, "frame": 0}));
    ui.app.run("script.pin", json!({"scene": 1, "layer": credits, "frame": 4}));
    ui.settle();
    let first = "Scene 1 › ".to_string() + ui.app.s.doc.scenes[0].timeline.layer(anicraft_engine::doc::LayerId(top)).unwrap().name.as_str() + ":1";
    let second =
        "Credits › ".to_string() + ui.app.s.doc.scenes[1].timeline.layer(anicraft_engine::doc::LayerId(credits)).unwrap().name.as_str() + ":5";
    // Type in the second tab, leaving its caret after what was typed.
    let editor = ui.nodes.iter().find(|(_, n)| n.label() == Some("Frame script")).map(|(id, _)| *id).expect("the editor");
    ui.act(editor, Action::Focus);
    ui.frame(vec![Event::Text("abc".into())]);
    ui.settle();
    let typed = ui.caret_col().expect("a caret readout");
    assert!(typed > 1, "the caret moved after the typed text: {typed}");
    // The first tab has its own caret at the start; going back to the second restores it.
    ui.click(&first);
    assert_eq!(ui.editor().as_deref(), Some("pinned();"), "the first pinned script");
    let first_col = ui.caret_col().expect("a caret readout");
    assert!(first_col < typed, "the first tab kept its own caret at {first_col}, not {typed}");
    ui.click(&second);
    assert_eq!(ui.caret_col(), Some(typed), "the second tab's caret is where it was left");
}

#[test]
fn a_pinned_keyframe_that_becomes_an_action_list_says_so_and_can_be_unpinned() {
    let (s, top, _) = two_scenes();
    let mut ui = open_panel(s);
    ui.app.run("script.pin", json!({"scene": 0, "layer": top, "frame": 0}));
    ui.settle();
    ui.app.run("actions.set", json!({"scene": 0, "layer": top, "frame": 0, "actions": [{"op": "stop"}]}));
    ui.settle();
    assert!(ui.has("This keyframe runs an action list, not code."), "the pinned tab says what the keyframe holds now: {:?}", ui.texts());
    assert_eq!(ui.app.s.script_pins.len(), 1, "the tab stays, so it can be unpinned");
    assert!(ui.editor().is_none(), "no code editor for an action list");
    ui.click("Pin");
    assert!(ui.app.s.script_pins.is_empty() && ui.app.s.script_pin_active.is_none(), "the pressed Pin button unpins it");
}

#[test]
fn a_line_command_in_a_pinned_tab_changes_the_pinned_script_not_the_playheads() {
    let (s, top, credits) = two_scenes();
    let mut ui = open_panel(s);
    ui.app.run("script.pin", json!({"scene": 0, "layer": top, "frame": 0}));
    ui.app.run("find.goto", json!({"scene": 1, "layer": credits, "frame": 4}));
    ui.settle();
    assert_eq!(ui.editor().as_deref(), Some("pinned();"));
    let editor = ui.nodes.iter().find(|(_, n)| n.label() == Some("Frame script")).map(|(id, _)| *id).expect("the editor");
    ui.act(editor, Action::Focus);
    ui.settle();
    ui.press(Key::CloseBracket, Modifiers::COMMAND);
    ui.settle();
    let text = |ui: &Ui, scene: usize, layer: u64, frame: u32| ui.app.s.doc.scenes[scene].timeline.layer(anicraft_engine::doc::LayerId(layer)).and_then(|l| l.keyframe_at(frame)).and_then(|k| k.script.as_ref()).and_then(FrameScript::source).map(|s| s.text.clone());
    let pinned = text(&ui, 0, top, 0).expect("the pinned script");
    assert!(pinned.ends_with("pinned();") && pinned.len() > "pinned();".len(), "the pinned script was indented: {pinned:?}");
    assert_eq!(text(&ui, 1, credits, 4).as_deref(), Some("stop();"), "the script under the playhead was left alone");
}

#[test]
fn a_pin_whose_keyframe_is_cleared_says_so_and_never_shows_the_keyframe_before_it() {
    let (mut s, top, _) = two_scenes();
    // A second keyframe on the same layer, with its own script, is the one pinned.
    s.execute("timeline.insert_keyframe", &json!({"layer": top, "frame": 9})).unwrap();
    script(&mut s, None, top, 9, "later();");
    let mut ui = open_panel(s);
    ui.app.run("script.pin", json!({"scene": 0, "layer": top, "frame": 9}));
    ui.settle();
    assert_eq!(ui.editor().as_deref(), Some("later();"));
    ui.app.run("timeline.clear_keyframe", json!({"layer": top, "frame": 9}));
    ui.settle();
    // Frame 10 now belongs to the first keyframe, whose script is another one.
    assert!(ui.editor().is_none(), "the tab must not show (or edit) {:?}", ui.editor());
    assert!(ui.has("The keyframe this script was on is gone."), "{:?}", ui.texts());
}
