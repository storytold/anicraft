//! What a keyframe runs when it isn't code, in Properties › Frame actions (#748: it was the
//! Actions panel's "Without code" toolbar, and the panel is now the script tree and the code).
//! A "Runs" picker chooses code, an **action list** (targets, frames and labels come from the
//! document's instance names, timelines and scenes, so nothing needs typing but a trace message)
//! or a frame-script **plug-in** entry, offered only when one is installed or the keyframe
//! already holds one. Every change is one `actions.set`, so it undoes in one step and the CLI and
//! MCP server can do all of it.

use crate::a11y::Named;
use crate::actions_panel::{Choices, FrameTarget, Holds, edit_list, holds, keyframe, run};
use crate::app::App;
use crate::theme::{FORM_LABEL_DOCK, Section, T, Type, form_row, text, with_type};
use anicraft_engine::doc::actions::FrameScript;
use anicraft_engine::plugins::Kind;
use serde_json::{Value, json};

/// The Frame actions section of Properties, for the keyframe under the playhead, when its
/// timeline runs frame actions (or it keeps a list or plug-in entry from before).
pub fn section(app: &mut App, ui: &mut egui::Ui) {
    let doc = app.s.doc.clone();
    let Some(t) = keyframe(app, &doc) else { return };
    let kind = holds(app, &t);
    if !t.runs && kind == Holds::Script {
        return;
    }
    crate::theme::section(ui, "prop_frame_actions", Section::Rule, tr!("Frame actions"), None, |ui| {
        let plugins = !frame_scripts(app).is_empty();
        let mut to = None;
        form_row(ui, FORM_LABEL_DOCK, tr!("Runs"), |ui| {
            let shown = runs_choices(plugins, kind).into_iter().find(|c| c.0 == kind).map_or("", |c| c.1);
            egui::ComboBox::from_id_salt("prop_runs")
                .width(crate::theme::fit(ui, 180.0))
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    for (k, label, hint) in runs_choices(plugins, kind) {
                        if ui.selectable_label(kind == k, label).on_hover_text(hint).clicked() {
                            if kind != k {
                                to = Some(k);
                            }
                            // Closed here too, so a screen reader's or keyboard's pick closes it.
                            ui.close();
                        }
                    }
                })
                .response
                .set_name(tr!("Runs"));
        });
        if let Some(to) = to {
            switch_kind(app, &t, kind, to);
            return;
        }
        match (kind, &t.script) {
            (Holds::Plugin, Some(FrameScript::Plugin(ps))) => plugin_rows(app, ui, &t.base, &ps.id, &ps.entry),
            (Holds::Actions, _) => {
                let list = t.script.as_ref().map(|s| s.actions().to_vec()).unwrap_or_default();
                let cx = Choices::new(&doc, &t.timeline, t.main);
                if list.is_empty() {
                    ui.label(text(Type::Caption, tr!("No actions yet. Add one: Stop on a frame holds the movie there; a button's Click can then go on.")));
                }
                if let Some((new, live)) = edit_list(ui, "frame", &list, &cx) {
                    let mut p = t.base.clone();
                    p["actions"] = serde_json::to_value(&new).unwrap_or(Value::Null);
                    run(app, live, tr_noop!("Edit actions"), "actions.set", p);
                }
            }
            _ => {
                let key = app.keymap.primary("view.actions").map(crate::platform::shortcut_label).unwrap_or_default();
                ui.label(text(Type::Caption, tr!("Its code is written in the Actions panel ({key}).", key = key)));
            }
        }
    });
}

/// What "Runs" offers: code and an action list always; a plug-in entry when a frame-script
/// plug-in is installed, or when the keyframe holds one already (so it stays shown).
pub(crate) fn runs_choices(plugins: bool, now: Holds) -> Vec<(Holds, &'static str, &'static str)> {
    let mut v = vec![(Holds::Script, tr!("Code"), tr!("A script, written in the Actions panel")), (Holds::Actions, tr!("Action list"), tr!("A list of actions, in order"))];
    if plugins || now == Holds::Plugin {
        v.push((Holds::Plugin, tr!("Plug-in entry"), tr!("An entry point of a frame-script plug-in (WebAssembly)")));
    }
    v
}

/// Changes what the keyframe holds. What it held goes (one undo step, with a hint).
fn switch_kind(app: &mut App, t: &FrameTarget, from: Holds, to: Holds) {
    app.actions.list_at = None;
    let had = match &t.script {
        Some(FrameScript::Actions(a)) => !a.is_empty(),
        Some(_) => true,
        None => false,
    };
    match to {
        Holds::Actions => {
            // The list opens empty; the first action added keeps it.
            if had {
                set_frame(app, &t.base, json!({"actions": []}));
            }
            app.actions.list_at = Some(t.at);
        }
        Holds::Plugin => {
            if let Some((id, entry)) = frame_scripts(app).first().map(|(id, _, e)| (id.clone(), e.first().cloned().unwrap_or_else(|| "main".into()))) {
                set_frame(app, &t.base, json!({"plugin": id, "entry": entry}));
                app.status_ok(tr!("Frame script set — {undo} to undo", undo = app.undo_key()));
            } else {
                app.status_err(tr!("No frame-script plug-ins are installed (Commands › Install Plug-in…)"));
                if from == Holds::Actions {
                    app.actions.list_at = Some(t.at);
                }
            }
            return;
        }
        Holds::Script => {
            // The Actions panel shows the empty keyframe; the first line typed keeps the script.
            if had {
                set_frame(app, &t.base, json!({"actions": []}));
            }
        }
    }
    if had {
        let removed = match from {
            Holds::Actions => tr!("Removed the actions — {undo} to undo", undo = app.undo_key()),
            Holds::Plugin => tr!("Removed the plug-in frame script — {undo} to undo", undo = app.undo_key()),
            Holds::Script => tr!("Removed the script — {undo} to undo", undo = app.undo_key()),
        };
        app.status_ok(removed);
    }
}

/// Installed frame-script plug-ins: `(id, name, entries)`.
fn frame_scripts(app: &App) -> Vec<(String, String, Vec<String>)> {
    app.s.plugins.list().filter(|p| p.manifest().kind == Kind::FrameScript).map(|p| (p.id().to_string(), p.manifest().name.clone(), p.manifest().entries.clone())).collect()
}

fn plugin_rows(app: &mut App, ui: &mut egui::Ui, base: &Value, id: &str, entry: &str) {
    let all = frame_scripts(app);
    let installed = all.iter().find(|(p, _, _)| p == id);
    let shown = installed.map_or_else(|| id.to_string(), |(_, n, _)| n.clone());
    let mut pick: Option<(String, String)> = None;
    form_row(ui, FORM_LABEL_DOCK, tr!("Plug-in"), |ui| {
        egui::ComboBox::from_id_salt("act_plugin").width(crate::theme::fit(ui, 220.0)).selected_text(shown).show_ui(ui, |ui| {
            for (pid, name, entries) in &all {
                if ui.selectable_label(pid == id, name.as_str()).on_hover_text(pid.as_str()).clicked() {
                    pick = Some((pid.clone(), entries.first().cloned().unwrap_or_else(|| "main".into())));
                }
            }
        })
        .response
        .set_name(tr!("Plug-in"));
    });
    let entries = installed.map(|(_, _, e)| e.clone()).unwrap_or_default();
    form_row(ui, FORM_LABEL_DOCK, tr!("Entry"), |ui| {
        with_type(ui, Type::Data, |ui| {
            egui::ComboBox::from_id_salt("act_entry").width(crate::theme::fit(ui, 160.0)).selected_text(entry).show_ui(ui, |ui| {
                for e in &entries {
                    if ui.selectable_label(e == entry, e.as_str()).clicked() {
                        pick = Some((id.to_string(), e.clone()));
                    }
                }
            })
            .response
            .set_name(tr!("Entry point"));
        });
    });
    if installed.is_none() {
        ui.label(text(Type::Caption, tr!("“{id}” isn't installed here: Test Movie says so and plays on.", id = id)).color(T.error));
    }
    ui.label(text(Type::Caption, tr!("The plug-in runs each time the playhead enters this keyframe, reads where the movie is, and sends actions back. It can't change the document.")));
    if let Some((pid, e)) = pick {
        set_frame(app, base, json!({"plugin": pid, "entry": e}));
    }
}

fn set_frame(app: &mut App, base: &Value, extra: Value) {
    let mut p = base.clone();
    if let (Some(o), Some(e)) = (p.as_object_mut(), extra.as_object()) {
        o.extend(e.clone());
    }
    app.run("actions.set", p);
}

