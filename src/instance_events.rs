//! What a button, a movie clip or an input text field does on events, in Properties (it was the
//! Actions panel's Instance tab). One section, shown when exactly one such instance is selected;
//! each event is a list of actions edited with the same list editor a keyframe's action list
//! uses, and every change is an `actions.set` or `actions.clear` command, so it undoes in one
//! step and the CLI and MCP server can do all of it.

use crate::actions_panel::{Choices, edit_list, run};
use crate::app::App;
use crate::theme::{Section, Type, text};
use anicraft_engine::doc::actions::{Action, ButtonEvent, Target};
use anicraft_engine::doc::{Element, ElementKind, SymbolKind, TextKind};
use serde_json::json;
use std::sync::Arc;

/// What the section edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Of {
    /// A movie clip or button instance: its pointer events.
    Instance,
    /// An input text field: its change event (ADR 0107).
    Input,
}

/// What `sel` offers events on: exactly one button, movie clip or input text instance (a graphic
/// can't have events: set its symbol's Type).
fn of(app: &App, sel: &[Arc<Element>]) -> Option<Of> {
    let [e] = sel else { return None };
    match &e.kind {
        ElementKind::Symbol { symbol, .. } => app.s.doc.symbol(*symbol).is_some_and(|s| s.kind != SymbolKind::Graphic).then_some(Of::Instance),
        ElementKind::Text(t) => t.field.as_ref().is_some_and(|f| f.kind == TextKind::Input).then_some(Of::Input),
        _ => None,
    }
}

/// The Events section of Properties, for the one selected instance, if it has events.
pub fn section(app: &mut App, ui: &mut egui::Ui, sel: &[Arc<Element>]) {
    let Some(which) = of(app, sel) else { return };
    let e = (*sel[0]).clone();
    crate::theme::section(ui, "prop_events", Section::Rule, tr!("Events"), None, |ui| match which {
        Of::Instance => instance_events(app, ui, &e),
        Of::Input => input_events(app, ui, &e),
    });
}

fn instance_events(app: &mut App, ui: &mut egui::Ui, e: &Element) {
    let ElementKind::Symbol { events, .. } = &e.kind else { return };
    let doc = app.s.doc.clone();
    let tl = app.s.timeline().clone();
    let cx = Choices::new(&doc, &tl, true);
    if e.name.is_empty() {
        ui.label(text(Type::Caption, tr!("Name it to address it from actions (letters, digits and _). Its events work without a name.")));
    }
    ui.label(text(Type::Caption, tr!("Its actions run on the timeline it is on: “this” is the main timeline.")));
    for h in events {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(text(Type::Body, event_heading(h.event)).strong()).on_hover_text(crate::i18n::t(h.event.hint()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button(tr!("Remove event")).clicked() {
                    app.run("actions.clear", json!({"element": e.id.0, "event": h.event.key()}));
                    app.status_ok(event_removed(h.event, &app.undo_key()));
                }
            });
        });
        if let Some((new, live)) = edit_list(ui, h.event.key(), &h.actions, &cx) {
            run(app, live, tr_noop!("Edit event"), "actions.set", json!({"element": e.id.0, "event": h.event.key(), "actions": new}));
        }
    }
    let unused: Vec<ButtonEvent> = ButtonEvent::ALL.into_iter().filter(|ev| !events.iter().any(|h| h.event == *ev)).collect();
    if !unused.is_empty() {
        ui.add_space(6.0);
        ui.menu_button(tr!("Add event"), |ui| {
            for ev in unused {
                if ui.button(crate::i18n::t(ev.label())).on_hover_text(crate::i18n::t(ev.hint())).clicked() {
                    // A new event starts with the action people want most: go on playing.
                    let first = Action::Play { target: Target::this() };
                    app.run("actions.set", json!({"element": e.id.0, "event": ev.key(), "actions": [first]}));
                    ui.close();
                }
            }
        });
    }
}

/// An input text field's one event (ADR 0107): what it does each time the viewer changes its
/// text.
fn input_events(app: &mut App, ui: &mut egui::Ui, e: &Element) {
    let ElementKind::Text(t) = &e.kind else { return };
    let Some(f) = &t.field else { return };
    let doc = app.s.doc.clone();
    let tl = app.s.timeline().clone();
    let cx = Choices::new(&doc, &tl, true);
    ui.label(text(Type::Caption, tr!("Runs each time the viewer changes the field's text, on the timeline the field is on. Scripts hear the same event with addEventListener(Event.CHANGE, …).")));
    ui.add_space(6.0);
    if f.on_change.is_empty() {
        if ui.button(tr!("Add change event")).on_hover_text(tr!("Do something each time the viewer types in this field")).clicked() {
            let first = Action::Play { target: Target::this() };
            app.run("actions.set", json!({"element": e.id.0, "event": "change", "actions": [first]}));
        }
        return;
    }
    ui.horizontal(|ui| {
        ui.label(text(Type::Body, tr!("On change")).strong()).on_hover_text(tr!("The viewer changed the field's text"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button(tr!("Remove event")).clicked() {
                app.run("actions.clear", json!({"element": e.id.0, "event": "change"}));
                app.status_ok(tr!("Removed the change event — {undo} to undo", undo = app.undo_key()));
            }
        });
    });
    if let Some((new, live)) = edit_list(ui, "change", &f.on_change, &cx) {
        run(app, live, tr_noop!("Edit event"), "actions.set", json!({"element": e.id.0, "event": "change", "actions": new}));
    }
}

/// An event's heading ("On click"): one sentence per event.
fn event_heading(ev: ButtonEvent) -> &'static str {
    match ev {
        ButtonEvent::Click => tr!("On click"),
        ButtonEvent::Press => tr!("On press"),
        ButtonEvent::Release => tr!("On release"),
        ButtonEvent::Over => tr!("On pointer over"),
        ButtonEvent::Out => tr!("On pointer out"),
    }
}

/// The status message after an event is removed: one sentence per event.
fn event_removed(ev: ButtonEvent, undo: &str) -> String {
    match ev {
        ButtonEvent::Click => tr!("Removed the click event — {undo} to undo", undo = undo),
        ButtonEvent::Press => tr!("Removed the press event — {undo} to undo", undo = undo),
        ButtonEvent::Release => tr!("Removed the release event — {undo} to undo", undo = undo),
        ButtonEvent::Over => tr!("Removed the pointer over event — {undo} to undo", undo = undo),
        ButtonEvent::Out => tr!("Removed the pointer out event — {undo} to undo", undo = undo),
    }
}
