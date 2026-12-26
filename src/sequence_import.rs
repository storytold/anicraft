//! File › Import › Import Image Sequence (P-037): the pictures are read on another thread, with
//! progress and Cancel; the document changes once, at the end, through
//! `file.import_image_sequence` (one undo step).

use crate::a11y::Named;
use crate::app::App;
use crate::theme::{T, TARGET, Type, text};
use anicraft_engine::EngineError;
use anicraft_engine::cmds_sequence::{self, Prepared};
use anicraft_engine::publish::Control;
use egui::Key;
use serde_json::Value;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// The sequence being read.
pub struct SequenceImport {
    name: String,
    params: Value,
    control: Arc<Control>,
    done: Receiver<Result<Prepared, EngineError>>,
    /// The tab the import is for: a result arriving on another document is dropped.
    tab: u64,
}

/// Starts finding the run `params` names and reading its pictures, both on another thread: a slow
/// folder holds up neither the editor nor Cancel.
pub(crate) fn start(app: &mut App, params: Value) {
    if app.sequence_import.is_some() {
        return;
    }
    let req = match cmds_sequence::ask(&app.s, &params) {
        Ok(r) => r,
        Err(e) => {
            let why = crate::i18n::t_dyn(&e.to_string()).into_owned();
            app.status_err(why);
            return;
        }
    };
    app.playing = false;
    let name = req.name.clone();
    let control = Arc::new(Control::default());
    let (tx, rx) = channel();
    let job = control.clone();
    let started = std::thread::Builder::new().name("anicraft-sequence-import".into()).spawn(move || {
        let _ = tx.send(cmds_sequence::find(req, Some(&job)).and_then(|req| cmds_sequence::prepare(&req, Some(&job))));
    });
    if started.is_err() {
        app.status_err(tr!("The pictures could not be imported: this computer would not start another thread."));
        return;
    }
    app.sequence_import = Some(SequenceImport { name, params, control, done: rx, tab: app.tabs.active_id() });
}

/// Takes what the other thread finished. The document changes here, in one command.
fn poll(app: &mut App, ctx: &egui::Context) {
    let Some(d) = app.sequence_import.take() else { return };
    ctx.request_repaint_after(std::time::Duration::from_millis(50));
    let result = match d.done.try_recv() {
        Ok(r) => r,
        Err(TryRecvError::Empty) => {
            app.sequence_import = Some(d);
            return;
        }
        // i18n-exempt: an engine-style message, translated where it is shown
        Err(TryRecvError::Disconnected) => Err(EngineError::State("the pictures could not be read".into())),
    };
    // Cancel wins, also over pictures that were all read before it was pressed.
    let result = if d.control.cancelled() { Err(EngineError::Cancelled) } else { result };
    match result {
        // Another document is in front now: this one stays as it is.
        Ok(_) if app.tabs.active_id() != d.tab => app.status_err(tr!("The pictures were not imported: another document was opened while they were being read. Import them again.")),
        Ok(prepared) => {
            app.s.staged_sequence = Some(prepared);
            app.perform_here("file.import_image_sequence", d.params);
            app.s.staged_sequence = None;
        }
        Err(EngineError::Cancelled) => app.status_ok(tr!("Import cancelled. Nothing was changed.")),
        Err(e) => {
            let why = crate::i18n::t_dyn(&e.to_string()).into_owned();
            app.status_err(why);
        }
    }
}

/// Cancels the import: reading stops before the next picture, nothing changes.
pub fn cancel(app: &mut App) {
    if let Some(d) = &app.sequence_import {
        d.control.cancel();
    }
}

pub fn window(app: &mut App, ctx: &egui::Context) {
    poll(app, ctx);
    let Some(d) = &app.sequence_import else { return };
    let title = tr!("Importing Image Sequence");
    let (done, total) = d.control.progress();
    let frac = if total > 0 { (done as f32 / total as f32).clamp(0.0, 1.0) } else { 0.0 };
    let cancelling = d.control.cancelled();
    let mut close = false;
    let mut open = true;
    let shown = crate::windows::new(ctx, title).id(egui::Id::unique("sequence_import")).open(&mut open).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, -60.0]).show(ctx, |ui| {
        ui.set_min_width(420.0);
        ui.set_max_width(520.0);
        ui.label(text(Type::Body, d.name.as_str()).strong());
        ui.label(text(Type::Body, tr!("Reading the pictures. The document changes when it is done.")));
        ui.add(egui::ProgressBar::new(frac).desired_width(ui.available_width()).text(text(Type::DataSmall, format!("{done} / {total}")))).named(tr!("Pictures read"));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(!cancelling, egui::Button::new(tr!("Cancel")).min_size(egui::vec2(96.0, TARGET))).on_hover_text(tr!("Stop reading the pictures. The document stays as it is")).clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                close = true;
            }
            if cancelling {
                ui.label(text(Type::Caption, tr!("Stopping…")).color(T.text_dim));
            }
        });
    });
    crate::a11y::name_title_bar(&shown, title);
    if close || !open {
        cancel(app);
    }
}
