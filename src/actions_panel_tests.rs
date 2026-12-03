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

    fn node(&self, name: &str) -> &egui::accesskit::Node {
        let id = self.find(name).unwrap_or_else(|| panic!("nothing named {name:?} on screen: {:?}", self.texts()));
        &self.nodes[&id]
    }

    /// Where a named node is drawn.
    fn bounds(&self, name: &str) -> egui::Rect {
        let r = self.node(name).bounds().unwrap_or_else(|| panic!("{name:?} has no bounds"));
        egui::Rect::from_min_max(egui::pos2(r.x0 as f32, r.y0 as f32), egui::pos2(r.x1 as f32, r.y1 as f32))
    }

    /// The code editor's node.
    fn editor_node(&self) -> NodeId {
        self.nodes.iter().find(|(_, n)| n.role() == egui::accesskit::Role::MultilineTextInput && n.label() == Some("Frame script")).map(|(id, _)| *id).unwrap_or_else(|| panic!("no code editor: {:?}", self.texts()))
    }

    /// The menu item of a text action: its button is named with the label and its key.
    fn text_item(&self, action: crate::actions_panel::TextAction) -> Option<NodeId> {
        let name = format!("{} {}", action.label(), crate::platform::shortcut_label(action.shortcut()));
        self.nodes.iter().find(|(_, n)| n.role() == egui::accesskit::Role::Button && n.label() == Some(&name)).map(|(id, _)| *id)
    }

    /// A right-click on a node, as a person opens its context menu.
    fn secondary_click(&mut self, id: NodeId) {
        let r = self.nodes[&id].bounds().expect("the node is drawn");
        let at = egui::pos2(((r.x0 + r.x1) / 2.0) as f32, ((r.y0 + r.y1) / 2.0) as f32);
        self.frame(vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            self.frame(vec![Event::PointerButton { pos: at, button: egui::PointerButton::Secondary, pressed, modifiers: egui::Modifiers::NONE }]);
        }
        self.settle();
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

// ----- the script editor's toolbar and menus (#733) -----------------------------------------

/// The toolbar's buttons, in the order they are drawn.
const TOOLBAR: [&str; 6] = ["Pin Script", "Insert Instance Path", "Code Snippets", "Format Code", "Find in Script", "Scripting Help"];

#[test]
fn the_toolbar_sits_under_the_location_with_its_buttons_left_to_right() {
    let (ui, _) = on_a_script();
    assert!(ui.texts().iter().any(|t| t.starts_with("Scene 1 › ") && t.ends_with(":1")), "the location label is on the toolbar row: {:?}", ui.texts());
    let lefts: Vec<f32> = TOOLBAR.iter().map(|n| ui.bounds(n).left()).collect();
    assert!(lefts.windows(2).all(|w| w[0] < w[1]), "the buttons follow the visual order: {lefts:?}");
}

#[test]
fn the_toolbar_is_dimmed_when_there_is_no_script_to_act_on() {
    let (mut ui, top) = on_a_script();
    assert!(!ui.node("Find in Script").is_disabled(), "a script is shown");
    assert!(!ui.node("Scripting Help").is_disabled());
    // An empty keyframe shows the editor empty, but there is no script yet.
    ui.app.run("layer.select", json!({"layer": top}));
    ui.app.run("timeline.goto", json!({"frame": 10}));
    ui.app.run("timeline.insert_blank_keyframe", json!({}));
    ui.settle();
    for name in ["Find in Script", "Scripting Help", "Pin Script"] {
        assert!(ui.node(name).is_disabled(), "{name} is dimmed on an empty keyframe");
    }
    // An action list has no code at all.
    ui.app.run("timeline.goto", json!({"frame": 0}));
    runs(&mut ui, "Action list");
    for name in TOOLBAR {
        assert!(ui.node(name).is_disabled(), "{name} is dimmed on an action list");
    }
}

#[test]
fn scripting_help_opens_the_built_in_guide_at_the_interactivity_page() {
    let (mut ui, _) = on_a_script();
    ui.click("Scripting Help");
    assert_eq!(ui.app.help_opened.as_deref(), Some("interactivity.md#the-actions-panel"));
}

#[test]
fn the_editors_right_click_menu_offers_the_text_commands_and_select_all_replaces_the_script() {
    use crate::actions_panel::TextAction;
    let (mut ui, top) = on_a_script();
    ui.secondary_click(ui.editor_node());
    for action in [TextAction::SelectAll, TextAction::Undo, TextAction::Redo, TextAction::Cut, TextAction::Copy, TextAction::Paste, TextAction::Delete] {
        let id = ui.text_item(action).unwrap_or_else(|| panic!("the right-click menu offers {action:?}: {:?}", ui.texts()));
        assert!(ui.nodes[&id].label().is_some_and(|l| l.starts_with(action.label())), "its name starts with what is drawn: {:?}", ui.nodes[&id].label());
    }
    for name in ["Comment / Uncomment", "Format Code", "Toggle Fold", "Fold All"] {
        assert!(ui.has(name), "a command that needs more of the editor is shown, disabled: {name}");
    }
    // Select All, then typing replaces the whole script: the menu acts on the code, not the
    // document's selection.
    let select_all = ui.text_item(TextAction::SelectAll).expect("Select All");
    ui.act(select_all, Action::Click);
    ui.settle();
    ui.frame(vec![Event::Text("play();".into())]);
    ui.settle();
    assert_eq!(ui.editor().as_deref(), Some("play();"));
    assert!(matches!(ui.held(top, 0), Some(FrameScript::Source(s)) if s.text == "play();"), "{:?}", ui.held(top, 0));
}

#[test]
fn a_frame_context_menu_in_the_timeline_opens_the_actions_panel() {
    let (mut ui, _) = on_a_script();
    ui.app.show_panel(crate::dock::Panel::Timeline);
    ui.settle();
    let (cells, x0, cell_w, scroll) = ui.ctx.data(|d| d.get_temp::<(egui::Rect, f32, f32, f32)>(egui::Id::unique("tl_geometry"))).expect("the timeline drew");
    let at = egui::pos2(x0 + (0.0 - scroll) * cell_w + cell_w * 0.5, cells.center().y);
    ui.frame(vec![Event::PointerMoved(at)]);
    for pressed in [true, false] {
        ui.frame(vec![Event::PointerButton { pos: at, button: egui::PointerButton::Secondary, pressed, modifiers: egui::Modifiers::NONE }]);
    }
    ui.settle();
    let item = ui
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("Actions") && n.role() == egui::accesskit::Role::Button && n.keyboard_shortcut() == Some("F9"))
        .map(|(id, _)| *id)
        .unwrap_or_else(|| panic!("no Actions item in the frame menu: {:?}", ui.texts()));
    // Closed first, so the item has to open it.
    ui.app.toggle_panel(crate::dock::Panel::Actions);
    ui.settle();
    assert!(!ui.app.panel_visible(crate::dock::Panel::Actions));
    ui.act(item, Action::Click);
    assert!(ui.app.panel_visible(crate::dock::Panel::Actions), "the frame menu opens the Actions panel");
}

#[test]
fn f9_toggles_the_actions_panel() {
    let mut ui = open_panel(movie());
    assert!(ui.app.panel_visible(crate::dock::Panel::Actions));
    ui.press(Key::F9, Modifiers::NONE);
    assert!(!ui.app.panel_visible(crate::dock::Panel::Actions), "F9 closes it");
    ui.press(Key::F9, Modifiers::NONE);
    assert!(ui.app.panel_visible(crate::dock::Panel::Actions), "and opens it again");
}

#[test]
fn the_edit_and_view_menus_are_the_editors_while_it_has_the_keyboard() {
    let (mut ui, _) = on_a_script();
    ui.act(ui.editor_node(), Action::Focus);
    ui.settle();
    assert!(ui.app.script_focus, "the editor's keyboard is the Actions panel's (focus {:?}, region {:?})", ui.ctx.memory(|m| m.focused()), crate::a11y::focused_region(&ui.ctx));
    let stage = ui.nodes.iter().find(|(_, n)| n.role() == egui::accesskit::Role::Canvas && n.label().is_some_and(|l| l.starts_with("Stage"))).map(|(id, _)| *id).expect("the stage");
    ui.act(stage, Action::Focus);
    ui.settle();
    assert!(!ui.app.script_focus, "the stage's menus come back when the keyboard leaves the editor");
}

#[test]
fn text_actions_work_on_characters_not_bytes() {
    use crate::actions_panel::{TextAction, text_action};
    let mut state = egui::text_edit::TextEditState::default();
    let mut text = "héllo".to_string();
    assert_eq!(text_action(TextAction::SelectAll, &mut text, &mut state, None), None);
    assert_eq!(text_action(TextAction::Copy, &mut text, &mut state, None).as_deref(), Some("héllo"));
    text_action(TextAction::Delete, &mut text, &mut state, None);
    assert_eq!(text, "");
    text_action(TextAction::Paste, &mut text, &mut state, Some("stop();"));
    assert_eq!(text, "stop();", "paste lands where the selection was");
    // Cut takes the selection and hands it back for the clipboard.
    state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(4))));
    assert_eq!(text_action(TextAction::Cut, &mut text, &mut state, None).as_deref(), Some("stop"));
    assert_eq!(text, "();");
    assert_eq!(state.cursor.char_range().map(|r| r.primary.index.0), Some(0), "the caret is where the cut began");
}
