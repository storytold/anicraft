//! The Code Snippets panel as a person meets it (#732): the tree of languages and topics,
//! inserting at the caret (with the pointer or the keyboard), an instance name asked for, and
//! adding and deleting snippets of one's own.

use crate::script_navigator_tests::{Ui, movie, open_panel};
use egui::accesskit::{Action, NodeId, Role};
use egui::{Event, Key, Modifiers};
use serde_json::json;

fn open() -> Ui {
    let mut ui = open_panel(movie());
    ui.app.invoke("snippets.list");
    ui.settle();
    ui
}

fn node(ui: &Ui, label: &str) -> NodeId {
    ui.nodes
        .iter()
        .find(|(_, n)| n.label() == Some(label))
        .map(|(id, _)| *id)
        .unwrap_or_else(|| panic!("no node named {label:?}: {:?}", ui.nodes.values().filter_map(|n| n.label()).collect::<Vec<_>>()))
}

fn field(ui: &Ui, label: &str) -> NodeId {
    ui.nodes
        .iter()
        .find(|(_, n)| matches!(n.role(), Role::TextInput | Role::MultilineTextInput) && n.label() == Some(label))
        .map(|(id, _)| *id)
        .unwrap_or_else(|| panic!("no text field named {label:?}"))
}

fn type_into(ui: &mut Ui, label: &str, text: &str) {
    let id = field(ui, label);
    ui.act(id, Action::Focus);
    ui.frame(vec![Event::Text(text.into())]);
    ui.settle();
}

fn snippet_text(ui: &Ui) -> Option<String> {
    ui.editor()
}

/// Whether any text on screen (a label's name or a value) is `text`.
fn says(ui: &Ui, text: &str) -> bool {
    ui.nodes.values().any(|n| n.label() == Some(text) || n.value() == Some(text) || n.label().is_some_and(|l| l.contains(text)))
}

#[test]
fn the_window_shows_the_tree_and_inserts_with_enter_at_the_caret() {
    let mut ui = open();
    assert!(ui.nodes.values().any(|n| n.role() == Role::Tree && n.label() == Some("Code snippets by language and topic")), "the snippets tree has a node");
    let items = ui.items();
    let language = items.iter().find(|(_, l, _)| l.starts_with("ActionScript 3.0 · ")).expect("the language group");
    assert_eq!((language.2.level(), language.2.is_expanded()), (Some(1), Some(true)));
    let topic = items.iter().find(|(_, l, _)| l.starts_with("Timeline Navigation · ")).expect("a topic group");
    assert_eq!(topic.2.level(), Some(2));
    let snippet = items.iter().find(|(_, l, _)| l == "Stop at this frame").expect("a built-in snippet");
    assert_eq!(snippet.2.level(), Some(3));
    assert!(ui.nodes.values().any(|n| n.role() == Role::Button && n.label() == Some("Insert the snippet")));

    // A clean script on the keyframe the panel shows, then Enter on the focused row inserts at
    // the caret (the end).
    let top = ui.app.s.timeline().layers[0].id.0;
    ui.app.run("layer.select", json!({"layer": top}));
    ui.app.run("timeline.goto", json!({"frame": 0}));
    ui.app.run("script.set", json!({"layer": top, "frame": 0, "text": "play();"}));
    ui.settle();
    assert_eq!(snippet_text(&ui).as_deref(), Some("play();"));
    // Tab into the tree's one stop (the first language), then the arrows go to the snippet.
    ui.act(language.0, Action::Focus);
    assert_eq!(ui.focused_label().as_deref(), Some(language.1.as_str()), "{:?}", ui.focused_label());
    ui.press(Key::ArrowDown, Modifiers::NONE);
    ui.press(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(ui.focused_label().as_deref(), Some("Stop at this frame"), "{:?}", ui.focused_label());
    ui.press(Key::Enter, Modifiers::NONE);
    assert_eq!(snippet_text(&ui).as_deref(), Some("play();\nstop();"));
    // One undo step.
    ui.app.run("edit.undo", json!({}));
    ui.settle();
    assert_eq!(snippet_text(&ui).as_deref(), Some("play();"));

    // The pointer: click the row, then Insert.
    ui.act(node(&ui, "Stop at this frame"), Action::Click);
    assert!(ui.selected().iter().any(|l| l == "Stop at this frame"), "{:?}", ui.selected());
    ui.act(node(&ui, "Insert the snippet"), Action::Click);
    assert_eq!(snippet_text(&ui).as_deref(), Some("play();\nstop();"));
}

#[test]
fn a_snippet_that_names_an_instance_asks_for_one() {
    let mut ui = open();
    let top = ui.app.s.timeline().layers[0].id.0;
    ui.app.run("layer.select", json!({"layer": top}));
    ui.app.run("timeline.goto", json!({"frame": 0}));
    ui.app.run("script.set", json!({"layer": top, "frame": 0, "text": "play();"}));
    ui.settle();
    ui.act(node(&ui, "Toggle an instance's visibility"), Action::Click);
    ui.act(node(&ui, "Insert the snippet"), Action::Click);
    // The prompt: a field named for what it asks, and its own Insert.
    assert!(ui.nodes.values().any(|n| n.role() == Role::TextInput && n.label() == Some("Instance name")));
    assert!(ui.nodes.values().any(|n| n.label() == Some("Insert with this instance")));
    type_into(&mut ui, "Instance name", "hero");
    ui.act(node(&ui, "Insert with this instance"), Action::Click);
    let text = snippet_text(&ui).unwrap();
    assert!(text.contains("hero.visible = !hero.visible;") && text.contains("play();"), "{text}");
    assert!(!text.contains("{{instance}}"));
}

#[test]
fn a_snippet_of_your_own_is_added_listed_and_deleted() {
    let mut ui = open();
    ui.act(node(&ui, "Add Snippet: one of your own"), Action::Click);
    assert!(says(&ui, "New snippet"), "{:?}", ui.nodes.values().filter_map(|n| n.label().or(n.value())).collect::<Vec<_>>());
    type_into(&mut ui, "Snippet name", "My Trick");
    type_into(&mut ui, "Snippet code", "trace(\"mine\");");
    ui.act(node(&ui, "Save the snippet"), Action::Click);
    assert!(ui.app.s.snippets.find("My Trick").is_some());
    assert!(ui.items().iter().any(|(_, l, _)| l == "My Trick"), "{:?}", ui.items().iter().map(|r| r.1.clone()).collect::<Vec<_>>());

    // Delete asks first, then goes; the built-ins stay read-only in the toolbar.
    ui.act(node(&ui, "My Trick"), Action::Click);
    ui.act(node(&ui, "Delete this snippet"), Action::Click);
    assert!(says(&ui, "Delete “My Trick”?"));
    ui.act(node(&ui, "Delete the snippet"), Action::Click);
    assert!(ui.app.s.snippets.find("My Trick").is_none());
    assert!(!ui.items().iter().any(|(_, l, _)| l == "My Trick"));

    ui.act(node(&ui, "Stop at this frame"), Action::Click);
    for name in ["Edit this snippet", "Delete this snippet"] {
        let n = ui.nodes.get(&node(&ui, name)).expect(name);
        assert!(n.is_disabled(), "{name} is unavailable for a built-in");
    }
}

#[test]
fn the_window_opens_from_its_command_and_the_actions_panel_button() {
    let mut ui = open_panel(movie());
    assert!(!ui.app.snippets.open);
    ui.app.invoke("snippets.list");
    ui.settle();
    assert!(ui.app.snippets.open);
    assert!(ui.nodes.values().any(|n| n.role() == Role::Tree && n.label() == Some("Code snippets by language and topic")));
    // The Actions panel's button closes it again (it is a toggle).
    ui.act(node(&ui, "Open the Code Snippets panel"), Action::Click);
    assert!(!ui.app.snippets.open);
    ui.act(node(&ui, "Open the Code Snippets panel"), Action::Click);
    assert!(ui.app.snippets.open);
}
