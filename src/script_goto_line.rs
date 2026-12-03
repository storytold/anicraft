//! Edit › Go to Line (#724): a small dialog that moves the caret to the start of a line in the
//! script editor. The command `script.goto_line` answers the same question headless: where a
//! line starts, how many lines the script has, and the clamped line.
//!
//! The field opens with the caret's line in it, selected, so a number replaces it. Return, OK
//! or the button moves the caret to column 1 of that line, scrolls it into view and puts the
//! keyboard back in the code; the status bar's live region says where the caret went. Escape
//! or Cancel closes the dialog and leaves the caret where it was.

use crate::a11y::Named;
use crate::app::App;
use crate::theme::{T, TARGET, Type, font, text};
use egui::Key;

/// What the dialog remembers (view state, not saved).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub open: bool,
    /// The field's text, a line number.
    pub line: String,
    /// Put the keyboard in the field and select its text on the next frame.
    pub focus: bool,
    /// The last OK did not name a line number.
    pub error: bool,
}

/// Edit › Go to Line: the dialog, with the caret's line ready to change.
pub fn open(app: &mut App) {
    // The dialog is about the code, so bring the panel that shows it forward.
    crate::actions_panel::open(app);
    // A previous dialog's pending focus return must not steal the field's keyboard.
    app.actions.focus_editor = 0;
    let line = app.actions.caret.map_or(1, |(line, _, _)| line);
    app.actions.goto = State { open: true, line: line.to_string(), focus: true, error: false };
}

fn close(app: &mut App, ctx: &egui::Context) {
    app.actions.goto.open = false;
    app.actions.focus_editor = 3;
    if let Some(editor) = app.script_nav.editor {
        ctx.memory_mut(|m| m.request_focus(editor));
    }
}

/// Puts the caret at column 1 of the line the field names. Out of range clamps the way
/// `script.goto_line` does, so a typo does not leave the code without a caret.
fn confirm(app: &mut App, ctx: &egui::Context) {
    let total = app.actions.caret.map_or(1, |(_, _, total)| total.max(1));
    let Ok(want) = app.actions.goto.line.trim().parse::<u64>() else {
        app.actions.goto.error = true;
        return;
    };
    let line = u32::try_from(want.clamp(1, u64::from(total))).unwrap_or(total);
    let index = crate::actions_panel::char_index(&app.actions.shown, line, 1);
    if let Some(editor) = app.script_nav.editor {
        if let Some(mut st) = egui::text_edit::TextEditState::load(ctx, editor) {
            st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(index))));
            st.store(ctx, editor);
        }
        ctx.memory_mut(|m| m.request_focus(editor));
    }
    app.actions.focus_editor = 3;
    app.actions.scroll_to = Some(line);
    // The readout under the editor and the announcement agree at once, before the next frame.
    app.actions.caret = Some((line, 1, total));
    app.status_ok(tr!("Line {line}, column {column}", line = line, column = 1));
    app.actions.goto.open = false;
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    if !app.actions.goto.open {
        return;
    }
    let total = app.actions.caret.map_or(1, |(_, _, total)| total.max(1));
    let (mut confirm_pressed, mut cancel_pressed) = (false, false);
    let shown = egui::Modal::new(egui::Id::unique("script_goto_line")).show(ctx, |ui| {
        // The modal's contents are its dialog node, named for screen readers.
        ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
            n.set_role(egui::accesskit::Role::Dialog);
            n.set_label(tr!("Go to Line"));
        });
        ui.set_width(crate::theme::fit(ui, 260.0));
        ui.label(text(Type::Title, tr!("Go to Line")));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(text(Type::Label, tr!("Line")));
            let r = ui
                .add(
                    egui::TextEdit::singleline(&mut app.actions.goto.line)
                        .desired_width(crate::theme::fit(ui, 80.0))
                        .font(font(Type::Data))
                        .hint_text(tr!("Line number")),
                )
                .named(tr!("Line number"));
            if app.actions.goto.focus {
                r.request_focus();
                if let Some(mut st) = egui::text_edit::TextEditState::load(ui.ctx(), r.id) {
                    st.cursor.set_char_range(Some(egui::text::CCursorRange::select_all_str(&app.actions.goto.line)));
                    st.store(ui.ctx(), r.id);
                }
                app.actions.goto.focus = false;
            }
            if r.changed() {
                app.actions.goto.error = false;
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                confirm_pressed = true;
            }
            ui.label(text(Type::Caption, tr!("of {total} lines", total = total)).color(T.text_dim));
        });
        if app.actions.goto.error {
            ui.label(text(Type::Caption, tr!("Type a line number.")).color(T.error));
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui
                .add(egui::Button::new(tr!("Cancel")).min_size(egui::vec2(80.0, TARGET)))
                .on_hover_text(tr!("Close without moving the caret (Esc)"))
                .clicked()
            {
                cancel_pressed = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(egui::Button::new(tr!("OK")).min_size(egui::vec2(80.0, TARGET))).on_hover_text(tr!("Move the caret to that line")).clicked()
                {
                    confirm_pressed = true;
                }
            });
        });
    });
    // Escape and a click on the dimmed backdrop close it too, leaving the caret alone.
    if shown.should_close() {
        cancel_pressed = true;
    }
    if confirm_pressed {
        confirm(app, ctx);
    } else if cancel_pressed {
        close(app, ctx);
    }
}
