//! The Actions panel as a person meets it (#748): the tree and the code and nothing else; the
//! no-code choices on a keyframe and the events of an instance, which are in Properties.

use crate::actions_panel::Holds;
use crate::frame_actions::runs_choices;
use crate::script_navigator::{Row, rows};
use crate::script_navigator_tests::{Ui, movie, open_panel, script};
use anicraft_engine::Session;
use anicraft_engine::doc::actions::{ButtonEvent, FrameScript};
use anicraft_engine::doc::{ElementKind, sample};
use egui::accesskit::{Action, NodeId, Role};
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
