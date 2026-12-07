//! The Actions panel (Window › Actions, F9; ADR 0024): a tree of every keyframe that holds
//! something to run, and beside it the code of the keyframe shown. The right side is a short
//! location label, a toolbar row, the code filling the rest, and a line and column readout.
//! What it shows follows the timeline selection and the tree: there are no pickers, and the
//! script language is the document's (Properties › Document, Publish Settings).
//!
//! A keyframe keeps a **script** written in another language (an Animate document's
//! ActionScript; ADR 0013 tier 1) in a monospace editor with line numbers and colouring
//! (`script.set`, typing coalesced into one undo step). A keyframe with nothing on it shows the
//! same editor, empty: typing creates the script.
//!
//! The no-code ways to run something are in Properties, not here: a keyframe's **action list**
//! or frame-script **plug-in** entry is chosen and edited in Properties › Frame actions
//! (`frame_actions.rs`), and what a button, movie clip or input text instance does on events in
//! Properties › Events (`instance_events.rs`). The panel names such a keyframe and what it does,
//! read-only, where the code would be.

use crate::a11y::{Named, control};
use crate::app::App;
use crate::code_editor::CodeEditor;
use crate::icons::Icon;
use crate::theme::{FORM_LABEL_DOCK, T, Type, font, form_row, text, with_type};
use anicraft_engine::ScriptPin;
use anicraft_engine::doc::actions::{Action, FrameRef, FrameScript, KINDS, Language, Property, Seg, SourceScript, Target};
use anicraft_engine::doc::{Document, ElementKind, LayerId, LayerKind, SymbolId, SymbolKind, Timeline};
use serde_json::{Value, json};

/// What the panel remembers (view state, not saved).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// The keyframe whose action list is open while it holds no actions yet: an empty list is
    /// no list in the document, so the choice lives here until the first action is added.
    pub list_at: Option<KeyAt>,
    /// Whether the keyboard was in this panel last frame, so Cmd/Ctrl+F finds in the script
    /// here and in the whole document elsewhere (#728).
    pub focused: bool,
}

/// A keyframe: its timeline (a symbol's, or the scene's), layer and first frame.
pub type KeyAt = (Option<SymbolId>, LayerId, u32);

/// What a keyframe holds: the editor the panel shows for it, and what the tree says of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holds {
    Actions,
    Plugin,
    Script,
}

/// Opens the panel (it floats, or wherever it was docked: ADR 0075).
pub fn open(app: &mut App) {
    app.show_panel(crate::dock::Panel::Actions);
}

/// The panel's contents, wherever it is: the tree beside the editor, or above it in a narrow
/// panel (ADR 0087).
pub fn panel(app: &mut App, ui: &mut egui::Ui) {
    let height = ui.available_height();
    if ui.available_width() >= NAVIGATOR_BESIDE {
        // A scroll area around the panel would leave the code no height to fill, so each side
        // is given the panel's height and scrolls inside it.
        let room = if height.is_finite() { height.max(NAVIGATOR_H) } else { UNBOUNDED_H };
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(egui::vec2(NAVIGATOR_W, room), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.label(text(Type::Heading, tr!("Scripts")));
                crate::script_navigator::show(app, ui, room - 24.0);
            });
            ui.separator();
            let width = ui.available_width();
            ui.allocate_ui_with_layout(egui::vec2(width, room), egui::Layout::top_down(egui::Align::Min), |ui| editor_side(app, ui));
        });
    } else if height.is_finite() && height >= NAVIGATOR_H + NARROW_EDITOR_H {
        stacked(app, ui);
    } else {
        // Too short for both: the panel scrolls, and the code has a height of its own.
        egui::ScrollArea::vertical().id_salt("act_narrow").auto_shrink([false, false]).show(ui, |ui| stacked(app, ui));
    }
    // Who has the keyboard, for the next frame: Cmd/Ctrl+F in this panel finds in the script.
    app.actions.focused = ui.ctx().memory(|m| m.focused()).and_then(|id| ui.ctx().read_response(id)).is_some_and(|r| ui.max_rect().contains(r.rect.center()));
}

/// Panel width from which the script navigator sits beside the editor; narrower, above it.
const NAVIGATOR_BESIDE: f32 = 520.0;
/// The navigator's width beside the editor, and its height above it.
const NAVIGATOR_W: f32 = 210.0;
const NAVIGATOR_H: f32 = 150.0;
/// The room the editor side asks for under a navigator above it, before the panel scrolls.
const NARROW_EDITOR_H: f32 = 260.0;
/// The panel's height when it is given none.
const UNBOUNDED_H: f32 = 360.0;
/// Under the code: the line and column readout.
const STATUS_H: f32 = 22.0;

/// The narrow panel: the tree (which folds away), then the editor side.
fn stacked(app: &mut App, ui: &mut egui::Ui) {
    crate::theme::section(ui, "act_navigator", crate::theme::Section::Rule, tr!("Scripts"), None, |ui| crate::script_navigator::show(app, ui, NAVIGATOR_H));
    editor_side(app, ui);
}

/// Where a frame edit goes: the params naming the timeline, layer and keyframe.
pub(crate) struct FrameTarget {
    pub(crate) base: Value,
    pub(crate) script: Option<FrameScript>,
    pub(crate) timeline: Timeline,
    pub(crate) main: bool,
    /// Whether the keyframe's actions run (the main timeline or a movie clip, not a guide).
    pub(crate) runs: bool,
    pub(crate) at: KeyAt,
}

/// Whether the document uses scripts at all (a kept script, a linkage class or a document
/// class), so the class fields in Properties are worth showing.
pub fn scripted(doc: &Document) -> bool {
    doc.script_language != Language::default() || !doc.document_class.is_empty() || doc.library.iter().any(|s| s.linkage.is_some()) || doc.timelines().any(keeps_script)
}

/// Document-wide script language picker (`script.set_language`, #714). Always enabled so an
/// artist can set the document's language before typing a script on an empty keyframe.
pub fn language_picker(app: &mut App, ui: &mut egui::Ui, id: &str, name: &str) {
    let language = app.s.doc.script_language;
    let mut pick = None;
    egui::ComboBox::from_id_salt(id)
        .width(crate::theme::fit(ui, 180.0))
        .selected_text(crate::i18n::t(language.label()))
        .show_ui(ui, |ui| {
            for l in Language::ALL {
                if ui.selectable_label(l == language, crate::i18n::t(l.label())).clicked() && l != language {
                    pick = Some(l);
                }
            }
        })
        .response
        .set_name(name);
    if let Some(l) = pick {
        app.run("script.set_language", json!({"language": l.key()}));
    }
}

/// A class-name field (a symbol's linkage class, the document class). It edits a draft and
/// commits when focus leaves (Enter, Tab or a click elsewhere), since a half-typed name
/// ("com.") isn't a class name yet; a draft that isn't one shows in the error colour.
pub fn class_field(ui: &mut egui::Ui, field: &str, current: &str, name: &str, hint: &str) -> Option<String> {
    let id = ui.make_persistent_id(field);
    let mut draft: String = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| current.to_string());
    let ok = draft.trim().is_empty() || anicraft_engine::doc::actions::valid_class_name(draft.trim());
    let mut edit = egui::TextEdit::singleline(&mut draft).desired_width(crate::theme::fit(ui, 170.0)).font(font(Type::Path)).hint_text(tr!("none"));
    if !ok {
        edit = edit.text_color(T.error);
    }
    let r = ui.add(edit).named(name).on_hover_text(hint);
    if r.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, draft.clone()));
    }
    if r.lost_focus() {
        ui.data_mut(|d| d.remove::<String>(id));
        let v = draft.trim().to_string();
        if v != current {
            return Some(v);
        }
    }
    None
}

fn keeps_script(tl: &Timeline) -> bool {
    tl.layers.iter().any(|l| l.keyframes.iter().any(|k| is_kept(k)))
}

fn is_kept(k: &anicraft_engine::doc::Keyframe) -> bool {
    matches!(k.script, Some(FrameScript::Source(_)))
}

/// The right side: the tab strip, the location label and the code, or what the keyframe runs
/// instead when it holds an action list or a plug-in entry (changed in Properties).
fn editor_side(app: &mut App, ui: &mut egui::Ui) {
    // Where Enter in the tree and Alt+F9 move the keyboard: set again when the code is drawn.
    app.script_nav.editor = None;
    let doc = app.s.doc.clone();
    let active = active_pin(app);
    tab_strip(app, ui, &doc, active.as_ref());
    let (target, pinned) = match &active {
        Some(pin) => {
            ui.label(text(Type::Heading, pin_label(&doc, pin)));
            match pinned_target(&doc, pin) {
                Ok(t) => (Some(t), true),
                Err(reason) => {
                    ui.label(text(Type::Body, reason).color(T.error));
                    (None, true)
                }
            }
        }
        None => (frame_target(app, ui, &doc), false),
    };
    pin_row(app, ui, pinned, target.is_some());
    let Some(t) = target else {
        app.script_nav.caret = None;
        app.script_nav.target = None;
        app.script_nav.pending_caret = None;
        return;
    };
    let source = t.script.as_ref().and_then(FrameScript::source).cloned();
    if !t.runs {
        // Graphics, buttons and guides never run frame scripts; a kept one is still shown.
        ui.label(text(
            Type::Caption,
            tr!("Frames here don't run (graphic and button timelines, guide layers); the script is kept with the document."),
        ));
    }
    match holds(app, &t) {
        Holds::Script => script_view(app, ui, &t, source.as_ref(), pinned),
        kind => {
            app.script_nav.caret = None;
            app.script_nav.target = None;
            app.script_nav.pending_caret = None;
            not_code(ui, &t, kind);
        }
    }
}

/// The pinned script in front, if it is still one of the pins.
fn active_pin(app: &App) -> Option<ScriptPin> {
    let active = app.s.script_pin_active.as_ref()?;
    app.s.script_pins.iter().find(|p| p.same_place(active)).cloned()
}

/// Where a pinned script lives, for its tab and label: the scene or symbol, the layer and the
/// keyframe's frame, so two scripts at the same layer and frame of different timelines differ.
fn pin_label(doc: &Document, pin: &ScriptPin) -> String {
    let (owner, layer) = match pin.symbol {
        Some(id) => match doc.symbol(id) {
            Some(sym) => (sym.name.clone(), sym.timeline.layer(pin.layer).map(|l| l.name.clone())),
            None => (pin.owner_name.clone(), None),
        },
        None => match doc.scenes.get(pin.scene) {
            Some(sc) => (sc.name.clone(), sc.timeline.layer(pin.layer).map(|l| l.name.clone())),
            None => (pin.owner_name.clone(), None),
        },
    };
    let layer = layer.unwrap_or_else(|| pin.layer_name.clone());
    tr!("{owner} › {layer}:{frame}", owner = owner.as_str(), layer = layer.as_str(), frame = pin.frame + 1)
}

/// The tabs above the editor: the leading view that follows the selection, then each pinned
/// script in the order it was pinned. A pinned tab keeps its script however the selection moves.
fn tab_strip(app: &mut App, ui: &mut egui::Ui, doc: &Document, active: Option<&ScriptPin>) {
    ui.horizontal_wrapped(|ui| {
        let following = tr!("Following frame");
        let response = ui.selectable_label(active.is_none(), following);
        control(ui, &response, egui::Role::Tab, following, Some(active.is_none()));
        ui.ctx().accesskit_node_builder(response.id, |n| n.set_selected(active.is_none()));
        if response.clicked() {
            app.s.script_pin_active = None;
        }
        for pin in app.s.script_pins.clone() {
            let label = pin_label(doc, &pin);
            let on = active.is_some_and(|a| a.same_place(&pin));
            let tab = ui
                .push_id(("script_pin_tab", pin.scene, pin.symbol.map(|id| id.0), pin.layer.0, pin.frame), |ui| {
                    ui.selectable_label(on, label.clone())
                })
                .inner;
            control(ui, &tab, egui::Role::Tab, &label, Some(on));
            ui.ctx().accesskit_node_builder(tab.id, |n| n.set_selected(on));
            if tab.clicked() {
                app.s.script_pin_active = Some(pin.clone());
            }
            let close = tr!("Unpin “{label}”", label = label.as_str());
            let r = ui.small_button(tr!("Unpin")).named(&close);
            if r.clicked() {
                let had = pin.clone();
                if let Some(v) = app.run("script.unpin", pin.params()) {
                    let label = pin_label(&app.s.doc, &had);
                    if v["unpinned"].as_bool() == Some(true) {
                        app.status_ok(tr!("Unpinned {label}", label = label));
                    } else {
                        app.status_ok(tr!("That script isn't pinned"));
                    }
                }
            }
        }
    });
}

/// The pin button (pressed while a pinned tab is in front) and Unpin All while any script is
/// pinned. Pinning the current script opens a tab; pressing Pin on a pinned tab closes it.
fn pin_row(app: &mut App, ui: &mut egui::Ui, pinned: bool, can_pin: bool) {
    ui.horizontal(|ui| {
        let name = tr!("Pin");
        let hint =
            if pinned { tr!("Unpin this script and close its tab") } else { tr!("Pin this script so it stays open while the selection moves") };
        let response = ui.add_enabled_ui(pinned || can_pin, |ui| ui.selectable_label(pinned, name).on_hover_text(hint)).inner;
        control(ui, &response, egui::Role::Button, name, Some(pinned));
        ui.ctx().accesskit_node_builder(response.id, |n| n.set_toggled(pinned.into()));
        if response.clicked() {
            if pinned {
                let label = active_pin(app).map(|p| pin_label(&app.s.doc, &p));
                if let Some(v) = app.run("script.unpin", json!({}))
                    && let Some(label) = label.filter(|_| v["unpinned"].as_bool() == Some(true))
                {
                    app.status_ok(tr!("Unpinned {label}", label = label));
                }
            } else if let Some(v) = app.run("script.pin", json!({}))
                && let Some(pin) = app.s.script_pin_active.clone()
            {
                let label = pin_label(&app.s.doc, &pin);
                app.status_ok(if v["already_pinned"].as_bool() == Some(true) {
                    tr!("Showing pinned {label}", label = label)
                } else {
                    tr!("Pinned {label}", label = label)
                });
            }
        }
        if !app.s.script_pins.is_empty() {
            let name = tr!("Unpin All");
            if ui.small_button(name).named(name).on_hover_text(tr!("Close every pinned script's tab")).clicked()
                && let Some(v) = app.run("script.unpin_all", json!({}))
            {
                let n = v["unpinned"].as_u64().unwrap_or(0);
                let message: String =
                    if n == 0 { tr!("No scripts were pinned").to_string() } else { trn!("Unpinned {n} script", "Unpinned {n} scripts", n) };
                app.status_ok(message);
            }
        }
    });
}

/// A pinned script's keyframe as the panel shows it, or why it can't be shown any more (its
/// scene, symbol, layer or keyframe was deleted): a clear message, never a panic.
fn pinned_target(doc: &Document, pin: &ScriptPin) -> std::result::Result<FrameTarget, String> {
    let (tl, main, kind) = match pin.symbol {
        Some(id) => {
            let sym = doc.symbol(id).ok_or_else(|| tr!("The symbol this script was in is gone.").to_string())?;
            (&sym.timeline, false, Some(sym.kind))
        }
        None => {
            let scene = doc.scenes.get(pin.scene).ok_or_else(|| tr!("The scene this script was in is gone.").to_string())?;
            (&scene.timeline, true, None)
        }
    };
    let layer = tl.layer(pin.layer).ok_or_else(|| tr!("The layer this script was on is gone.").to_string())?;
    if layer.kind == LayerKind::Folder {
        return Err(tr!("This script was on a folder layer, which keeps no frames.").to_string());
    }
    // The pin is that keyframe, not whichever one covers its frame: once it is cleared the
    // frame belongs to the keyframe before it, whose script this tab must not show or edit.
    let k = layer.keyframe_at(pin.frame).filter(|k| k.start == pin.frame).ok_or_else(|| tr!("The keyframe this script was on is gone.").to_string())?;
    let in_clip = pin.symbol.is_none_or(|_| kind == Some(SymbolKind::MovieClip));
    let runs = in_clip && layer.kind != LayerKind::Guide;
    let mut base = json!({"layer": layer.id.0, "frame": k.start});
    match pin.symbol {
        Some(id) => base["symbol"] = json!(id.0),
        None => base["scene"] = json!(pin.scene),
    }
    Ok(FrameTarget { base, script: k.script.clone(), timeline: tl.clone(), main, runs, at: (pin.symbol, layer.id, k.start) })
}

/// What a keyframe holds, as the panel and Properties show it: an action list opened on it but
/// still empty counts as a list.
pub(crate) fn holds(app: &App, t: &FrameTarget) -> Holds {
    match &t.script {
        Some(FrameScript::Plugin(_)) => Holds::Plugin,
        Some(FrameScript::Source(_)) => Holds::Script,
        Some(FrameScript::Actions(list)) if !list.is_empty() => Holds::Actions,
        _ if app.actions.list_at == Some(t.at) => Holds::Actions,
        _ => Holds::Script,
    }
}

/// A keyframe that runs an action list or a plug-in entry: what it does, one line each, and
/// where to change it. Nothing here edits.
fn not_code(ui: &mut egui::Ui, t: &FrameTarget, kind: Holds) {
    let what = match kind {
        Holds::Plugin => tr!("This keyframe runs a plug-in entry, not code."),
        _ => tr!("This keyframe runs an action list, not code."),
    };
    ui.label(text(Type::Body, what));
    ui.add_space(4.0);
    match &t.script {
        Some(FrameScript::Actions(list)) if !list.is_empty() => {
            for (i, a) in list.iter().enumerate() {
                ui.label(text(Type::Body, format!("{}. {}", i + 1, crate::i18n::t_dyn(&a.describe()))));
            }
        }
        Some(s @ FrameScript::Plugin(_)) => {
            ui.label(text(Type::Body, crate::i18n::t_dyn(&s.describe()).into_owned()));
        }
        _ => {
            ui.label(text(Type::Caption, tr!("No actions yet.")));
        }
    }
    ui.add_space(4.0);
    ui.label(text(Type::Caption, tr!("Edit it, or write code here instead, in Properties › Frame actions.")));
}

/// The character index of a 1-based line and column in `text` (lines split at `\n`).
fn char_index(text: &str, line: u32, column: u32) -> usize {
    let mut index = 0;
    for (i, l) in text.split('\n').enumerate() {
        if i + 1 == line as usize {
            return index + (column.max(1) as usize - 1).min(l.chars().count());
        }
        index += l.chars().count() + 1;
    }
    index
}

/// Where the caret is, for the readout under the code: its 1-based line and column (in
/// characters) and the number of lines. `at` is a character index into `text`, as egui keeps it.
pub(crate) fn caret_position(text: &str, at: usize) -> (u32, u32, u32) {
    let (mut line, mut column) = (1u32, 1u32);
    for c in text.chars().take(at) {
        if c == '\n' {
            line += 1;
            column = 1;
        } else {
            column += 1;
        }
    }
    let total = text.split('\n').count().max(1) as u32;
    (line, column, total)
}

/// Under the editor: whether the script runs (ADR 0013 tiers 2 and 2.5), what in it is
/// ignored, and each problem that keeps it from running, where it is (`links`: names it takes
/// from other frames that its timeline doesn't have). Clicking a problem puts the cursor there.
fn script_status(ui: &mut egui::Ui, src: &SourceScript, links: &[anicraft_engine::doc::actions::as3::Problem], text_shown: &str, editor: egui::Id, why: &str) {
    let row = |ui: &mut egui::Ui, p: &anicraft_engine::doc::actions::as3::Problem, color: egui::Color32| {
        // The engine marks code with backticks (for the CLI and agents); here it reads plainly.
        let message = p.message.replace('`', "");
        let label = match p.pos() {
            Some(at) => tr!("Line {line}, column {column}: {message}", line = at.line, column = at.column, message = message.as_str()),
            None => message,
        };
        let r = ui.add(egui::Label::new(text(Type::Caption, label).color(color)).sense(egui::Sense::click()).wrap());
        if let Some(at) = p.pos()
            && r.on_hover_text(tr!("Show this line in the script")).clicked()
        {
            let i = char_index(text_shown, at.line, at.column);
            if let Some(mut st) = egui::text_edit::TextEditState::load(ui.ctx(), editor) {
                st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(i))));
                st.store(ui.ctx(), editor);
            }
            ui.ctx().memory_mut(|m| m.request_focus(editor));
        }
    };
    let problems = match src.compiled() {
        Ok(c) if links.is_empty() => {
            ui.horizontal_wrapped(|ui| {
                ui.label(text(Type::Body, tr!("Runs in Test Movie and the HTML canvas export")).color(T.ok)).on_hover_text(why);
                ui.label(text(Type::Data, trn!("{n} step", "{n} steps", c.steps)).color(T.text_dim));
            });
            for n in &c.notes {
                row(ui, n, T.text_dim);
            }
            return;
        }
        Ok(_) => links,
        Err(problems) => problems.as_slice(),
    };
    ui.label(text(Type::Body, trn!("Doesn't run: {n} problem", "Doesn't run: {n} problems", problems.len())).color(T.error)).on_hover_text(why);
    // A few rows tall, so the code stays in view however many there are.
    egui::ScrollArea::vertical().id_salt("act_script_problems").max_height(96.0).auto_shrink([false, true]).show(ui, |ui| {
        for p in problems {
            row(ui, p, T.error);
        }
    });
}

/// What it means for a script to run, as the status's hover text says it.
fn runs_when(src: &SourceScript) -> &'static str {
    if src.runs() {
        tr!("ActionScript 3.0 that controls the timeline runs in Test Movie and the HTML canvas export.")
    } else {
        tr!("A script runs only when all of it is in the ActionScript 3.0 subset AniCraft runs: timeline control (stop, play, go to a frame or label), mouse listeners, trace, and setting x, y, alpha, visible, rotation and scale on named instances. Until then it is kept as written and doesn't run.")
    }
}

/// The script text as the editor shows it: a file's CR LF is one line break.
pub(crate) fn shown_script(src: Option<&SourceScript>) -> String {
    src.map(|s| if s.text.contains('\r') { s.text.replace("\r\n", "\n") } else { s.text.clone() }).unwrap_or_default()
}

/// The script's text in the code editor, which takes the room under the status; under it, the
/// line and column of the caret. Typing edits the document live (`script.set`, one undo step
/// per burst of typing). A keyframe with no script shows it empty.
fn script_view(app: &mut App, ui: &mut egui::Ui, t: &FrameTarget, src: Option<&SourceScript>, pinned: bool) {
    // The text, with line endings shown as typed (a file's CR LF reads as one break).
    let shown = shown_script(src);
    let mut edited = shown.clone();
    app.script_nav.target = Some(t.base.clone());
    // Each view keeps its own editor id, so egui keeps its caret and scroll there while another
    // tab is in front; switching back puts the caret where it was left.
    let editor_id = if pinned {
        ui.make_persistent_id(("act_script_editor_pin", t.base.get("symbol").and_then(Value::as_u64), t.base.get("scene").and_then(Value::as_u64), t.at.1.0, t.at.2))
    } else {
        ui.make_persistent_id("act_script_editor")
    };
    app.script_nav.editor = Some(editor_id);
    // A path inserted last frame, or the window closing, puts the caret back here before the
    // editor reads its state.
    if let Some(caret) = app.path_place.caret.take() {
        let mut st = egui::text_edit::TextEditState::load(ui.ctx(), editor_id).unwrap_or_default();
        st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(caret))));
        st.store(ui.ctx(), editor_id);
    }
    if std::mem::take(&mut app.path_place.focus) {
        ui.ctx().memory_mut(|m| m.request_focus(editor_id));
    }
    if ui.button(crate::i18n::t_cmd("script.insert_instance_path", tr_noop!("Insert Instance Path"))).on_hover_text(tr!("Insert the path of a named instance at the caret")).clicked() {
        app.invoke("script.insert_instance_path");
    }
    // Names it takes from other frames of its timeline that aren't there (ADR 0052).
    let links = match src.map(|s| s.compiled()) {
        Some(Ok(c)) if t.runs => {
            let which = t.base.get("symbol").and_then(Value::as_u64).map_or(anicraft_engine::doc::player::TimelineRef::Root, |id| anicraft_engine::doc::player::TimelineRef::Symbol(SymbolId(id)));
            anicraft_engine::doc::player::link_problems(&app.s.doc, which, c)
        }
        _ => Vec::new(),
    };
    // The lines that hold a problem, marked in the gutter.
    let bad: std::collections::BTreeSet<u32> = match src.map(|s| s.compiled()) {
        Some(Err(p)) => p.iter().map(|p| p.line).collect(),
        _ => links.iter().map(|p| p.line).collect(),
    };
    // Whether it runs, and what keeps it from running, above the code.
    if let Some(s) = src {
        script_status(ui, s, &links, &shown, editor_id, runs_when(s));
    }
    // Find and replace in this script, above the code (#728). A replace has already run its
    // command and changed `edited` to match, so the code drawn below shows the document as it
    // now is and nothing is left to commit for it.
    let raw = src.map(|s| s.text.as_str()).unwrap_or("");
    let before_bar = edited.clone();
    crate::script_find_bar::show(app, ui, &t.base, editor_id, raw, &mut edited);
    let replaced = edited != before_bar;
    let (found, current) = app.script_bar.marks(&edited);
    let mut range = clamp_range(&edited, crate::code_editor::cursor_range(ui.ctx(), editor_id).unwrap_or((0, 0)));
    if let Some(pending) = app.script_nav.pending_caret.take() {
        range = clamp_range(&edited, pending);
        crate::code_editor::set_cursor(ui.ctx(), editor_id, range.0, range.1);
    }
    app.script_nav.caret = Some(range);
    let mut marks = load_marks(ui, editor_id, &edited);
    let mut committed = replaced;
    if let Some(press) = crate::code_editor::peek_press(ui, editor_id) {
        match crate::code_aids::aid(&edited, range.0, range.1, press, &marks) {
            Some(crate::code_aids::Aid::Type(edit)) => {
                crate::code_editor::consume_press(ui, press);
                // Whitespace alone is not a script (`script.set` clears it), so an aid that
                // would only insert that into an empty editor does nothing.
                if !(shown.trim().is_empty() && edit.text.trim().is_empty()) {
                    edited = edit.text;
                    range = clamp_range(&edited, (edit.anchor, edit.primary));
                    marks = edit.marks;
                    crate::code_editor::set_cursor(ui.ctx(), editor_id, range.0, range.1);
                }
            }
            Some(crate::code_aids::Aid::Command(id)) => {
                crate::code_editor::consume_press(ui, press);
                app.script_nav.caret = Some(range);
                let before = edited.clone();
                run_aid(app, id);
                edited = script_now(app);
                if let Some(pending) = app.script_nav.pending_caret.take() {
                    range = clamp_range(&edited, pending);
                    crate::code_editor::set_cursor(ui.ctx(), editor_id, range.0, range.1);
                }
                marks = anicraft_engine::script_aids::retarget_marks(&marks, &before, &edited);
                app.script_nav.caret = Some(range);
                committed = true;
            }
            None => {}
        }
    }
    let before_widget = edited.clone();
    // The code takes the height left, less the readout under it.
    let room = ui.available_height();
    let width = ui.available_width();
    let mut editor = |ui: &mut egui::Ui| CodeEditor::new(editor_id, &mut edited).name(tr!("Frame script")).hint(tr!("// Type or paste a frame script")).problems(&bad).marks(&found, current).rows(12).show(ui).changed();
    let _changed = if room.is_finite() { ui.allocate_ui(egui::vec2(width, (room - STATUS_H).max(0.0)), |ui| editor(ui)).inner } else { editor(ui) };
    if edited != before_widget {
        marks = anicraft_engine::script_aids::retarget_marks(&marks, &before_widget, &edited);
    }
    save_marks(ui, editor_id, &edited, &marks);
    // The caret, where egui keeps it for this editor.
    let at = crate::code_editor::cursor_range(ui.ctx(), editor_id).map_or(0, |(_, primary)| primary);
    if let Some(now) = crate::code_editor::cursor_range(ui.ctx(), editor_id) {
        app.script_nav.caret = Some(now);
    }
    let (line, column, total) = caret_position(&edited, at);
    ui.label(text(Type::Data, tr!("Line {line} of {total}, Col {col}", line = line, total = total, col = column)).color(T.text_dim));
    if !committed && edited != shown {
        let mut p = t.base.clone();
        p["text"] = json!(edited);
        run(app, true, tr_noop!("Edit script"), "script.set", p);
    }
}

fn clamp_range(text: &str, range: (usize, usize)) -> (usize, usize) {
    let n = text.chars().count();
    (range.0.min(n), range.1.min(n))
}

/// The script on the keyframe the panel is showing, as the editor spells line breaks.
fn script_now(app: &App) -> String {
    shown_script(shown_target(app, &app.s.doc).as_ref().and_then(|t| t.script.as_ref()).and_then(FrameScript::source))
}

/// The keyframe whose script the panel shows: the pinned one when a pinned tab is in front,
/// otherwise the timeline's. Everything that edits "the open script" from outside the editor
/// (line commands, Insert Instance Path) asks here, so it never lands in another script.
pub(crate) fn shown_target(app: &App, doc: &Document) -> Option<FrameTarget> {
    match active_pin(app) {
        Some(pin) => pinned_target(doc, &pin).ok(),
        None => keyframe(app, doc),
    }
}

#[derive(Clone)]
struct Closers {
    text: String,
    marks: Vec<anicraft_engine::script_aids::Mark>,
}

fn closers_id(editor: egui::Id) -> egui::Id {
    editor.with("script_closers")
}

/// Closers this editor inserted for this exact text. A different buffer (undo, another
/// keyframe) drops them, so a closer the person typed is never stepped over.
fn load_marks(ui: &egui::Ui, editor: egui::Id, text: &str) -> Vec<anicraft_engine::script_aids::Mark> {
    ui.data(|d| d.get_temp::<Closers>(closers_id(editor))).filter(|s| s.text == text).map(|s| s.marks).unwrap_or_default()
}

fn save_marks(ui: &egui::Ui, editor: egui::Id, text: &str, marks: &[anicraft_engine::script_aids::Mark]) {
    let chars: Vec<char> = text.chars().collect();
    let marks = marks.iter().copied().filter(|m| chars.get(m.at).copied() == Some(m.ch)).collect();
    ui.data_mut(|d| d.insert_temp(closers_id(editor), Closers { text: text.to_string(), marks }));
}

/// Whether `id` is one of the editor's line commands.
pub(crate) fn is_script_aid(id: &str) -> bool {
    matches!(id, "script.indent" | "script.outdent" | "script.toggle_comment" | "script.duplicate_line")
}

/// Runs a line command on the editor's selection. The open burst of typing is closed first,
/// so the command is its own undo step. The caret it returns is applied when the editor draws.
pub(crate) fn run_aid(app: &mut App, id: &'static str) {
    app.s.end_gesture();
    // Without a script on show there is no selection to act on: the command alone would take
    // the whole script of the timeline's frame, which is not what a shortcut pressed
    // elsewhere in the window means.
    let Some(mut p) = app.script_nav.target.clone().filter(|_| app.panel_visible(crate::dock::Panel::Actions)) else {
        app.status_err(tr!("Open a script in the Actions panel first: this changes the lines selected there."));
        return;
    };
    if let Some((anchor, primary)) = app.script_nav.caret {
        p["from"] = json!(anchor);
        p["to"] = json!(primary);
    }
    let Some(v) = app.run(id, p) else { return };
    let Some(anchor) = v.get("anchor").and_then(Value::as_u64) else { return };
    let Some(primary) = v.get("primary").and_then(Value::as_u64) else { return };
    let range = (usize::try_from(anchor).unwrap_or(usize::MAX), usize::try_from(primary).unwrap_or(usize::MAX));
    app.script_nav.pending_caret = Some(range);
    app.script_nav.caret = Some(range);
}

/// The keyframe the panel shows (the timeline being edited, its active layer and the keyframe
/// the playhead is in), under a short location label; or `None` when there is none, with the
/// reason shown in the code's place.
fn frame_target(app: &mut App, ui: &mut egui::Ui, doc: &Document) -> Option<FrameTarget> {
    let tl = app.s.timeline();
    let layer = tl.layer(app.s.layer)?;
    let frame = app.s.frame;
    let k = layer.keyframe_at(frame);
    // The location: layer and frame, with the scene (when the movie has several) or the symbol
    // when that isn't obvious.
    let at_frame = k.map_or(frame, |k| k.start) + 1;
    let owner = match app.s.editing_symbol() {
        Some(id) => doc.symbol(id).map(|s| s.name.clone()),
        None if doc.scenes.len() > 1 => doc.scenes.get(app.s.scene).map(|s| s.name.clone()),
        None => None,
    };
    let place = match owner {
        Some(o) => tr!("{owner} › {layer}:{frame}", owner = o.as_str(), layer = layer.name.as_str(), frame = at_frame),
        None => tr!("{layer}:{frame}", layer = layer.name.as_str(), frame = at_frame),
    };
    ui.label(text(Type::Heading, place));
    if layer.kind == LayerKind::Folder || (layer.kind == LayerKind::Guide && !k.is_some_and(is_kept)) {
        ui.label(text(Type::Caption, tr!("Folders and guide layers don't run actions. Pick another layer in the timeline.")));
        return None;
    }
    let Some(k) = k else {
        let key = app.keymap.primary("timeline.insert_blank_keyframe").map(crate::platform::shortcut_label).unwrap_or_default();
        ui.label(text(Type::Caption, tr!("Frame {frame} is empty on this layer. Add a blank keyframe ({key}) to give it actions.", frame = frame + 1, key = key)));
        return None;
    };
    if k.start != frame {
        let key = app.keymap.primary("timeline.insert_keyframe").map(crate::platform::shortcut_label).unwrap_or_default();
        ui.label(text(Type::Caption, tr!("These run when the playhead enters frame {keyframe} (the keyframe). For frame {frame}, add a keyframe there ({key}).", keyframe = k.start + 1, frame = frame + 1, key = key)));
    }
    keyframe(app, doc)
}

/// The keyframe under the playhead on the active layer of the timeline being edited, as the
/// params an edit of it takes; `None` on a folder, a guide with nothing kept, or an empty frame.
pub(crate) fn keyframe(app: &App, doc: &Document) -> Option<FrameTarget> {
    let tl = app.s.timeline();
    let layer = tl.layer(app.s.layer)?;
    let k = layer.keyframe_at(app.s.frame)?;
    if layer.kind == LayerKind::Folder || (layer.kind == LayerKind::Guide && !is_kept(k)) {
        return None;
    }
    let editing = app.s.editing_symbol();
    // A movie clip's frames and the main timeline's run; a button's or graphic's don't.
    let in_clip = editing.is_none_or(|id| doc.symbol(id).is_some_and(|s| s.kind == SymbolKind::MovieClip));
    let runs = in_clip && layer.kind != LayerKind::Guide;
    let mut base = json!({"layer": layer.id.0, "frame": k.start});
    if let Some(id) = editing {
        base["symbol"] = json!(id.0);
    }
    Some(FrameTarget { base, script: k.script.clone(), timeline: tl.clone(), main: editing.is_none(), runs, at: (editing, layer.id, k.start) })
}

/// Runs an edit: continuous ones (typing, dragging a number) coalesce into one undo step.
pub(crate) fn run(app: &mut App, live: bool, label: &str, id: &str, p: Value) {
    if live {
        app.s.begin_gesture(label);
    }
    app.run(id, p);
}

/// What the pickers offer, from the document.
pub(crate) struct Choices<'a> {
    doc: &'a Document,
    /// The timeline the actions are on, and whether it is a scene's main timeline.
    tl: &'a Timeline,
    main: bool,
    /// Instance paths reachable from it, with their kind.
    targets: Vec<(String, SymbolKind)>,
}

impl<'a> Choices<'a> {
    pub(crate) fn new(doc: &'a Document, tl: &'a Timeline, main: bool) -> Self {
        let mut targets = Vec::new();
        collect_targets(doc, tl, &mut targets);
        Choices { doc, tl, main, targets }
    }

    /// The timeline `t` names, as far as the document says (a name on any keyframe).
    fn timeline_of(&self, t: &Target) -> Option<(&'a Timeline, bool)> {
        let mut cur = (self.tl, self.main);
        for seg in t.segments().ok()? {
            cur = match seg {
                Seg::Root => (self.doc.timeline(0), true),
                Seg::Parent => return None,
                Seg::Child(name) => (named(self.doc, cur.0, name)?, false),
            };
        }
        Some(cur)
    }

    fn labels(&self, t: &Target) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let tls: Vec<&Timeline> = match self.timeline_of(t) {
            Some((tl, true)) => self.doc.scenes.iter().map(|s| &s.timeline).chain(std::iter::once(tl)).collect(),
            Some((tl, false)) => vec![tl],
            None => self.doc.timelines().collect(),
        };
        for tl in tls {
            for l in &tl.layers {
                for k in &l.keyframes {
                    if !k.label.is_empty() && !out.contains(&k.label) {
                        out.push(k.label.clone());
                    }
                }
            }
        }
        out
    }
}

/// The symbol timeline of the instance named `name` on `tl` (on any keyframe).
fn named<'a>(doc: &'a Document, tl: &Timeline, name: &str) -> Option<&'a Timeline> {
    tl.layers.iter().flat_map(|l| l.keyframes.iter()).flat_map(|k| k.elements.iter()).find_map(|e| match &e.kind {
        ElementKind::Symbol { symbol, .. } if e.name == name => doc.symbol(*symbol).map(|s| &s.timeline),
        _ => None,
    })
}

/// Named movie clip and button instances on `tl` and inside them, as dot paths. The same list
/// Insert Instance Path shows, flattened.
fn collect_targets(doc: &Document, tl: &Timeline, out: &mut Vec<(String, SymbolKind)>) {
    fn flat(nodes: &[anicraft_engine::NamedInstance], down: &mut Vec<String>, out: &mut Vec<(String, SymbolKind)>) {
        for n in nodes {
            down.push(n.name.clone());
            let names: Vec<&str> = down.iter().map(String::as_str).collect();
            out.push((anicraft_engine::doc::actions::instance_path(&[], &names, false), n.kind));
            flat(&n.children, down, out);
            down.pop();
        }
    }
    flat(&anicraft_engine::named_instances(doc, tl), &mut Vec::new(), out);
}

/// One edit of a list.
enum Change {
    Edit(bool),
    Remove,
    Up,
    Down,
}

/// The rows of an action list, and Add action. Returns the new list when it changed, and
/// whether the change is continuous (typing, dragging).
pub(crate) fn edit_list(ui: &mut egui::Ui, scope: &str, list: &[Action], cx: &Choices<'_>) -> Option<(Vec<Action>, bool)> {
    let mut v = list.to_vec();
    let mut out: Option<(usize, Change)> = None;
    for (i, a) in v.iter_mut().enumerate() {
        ui.push_id((scope, i), |ui| {
            if let Some(c) = action_row(ui, i, list.len(), a, cx) {
                out = Some((i, c));
            }
        });
    }
    let mut added = None;
    ui.add_space(4.0);
    ui.menu_button(tr!("Add action"), |ui| {
        for (op, label) in KINDS {
            if ui.button(crate::i18n::t(label)).clicked() {
                added = Action::new(op);
                ui.close();
            }
        }
    });
    if let Some(a) = added {
        v.push(a);
        return Some((v, false));
    }
    let (i, c) = out?;
    let live = match c {
        Change::Edit(live) => live,
        Change::Remove => {
            v.remove(i);
            false
        }
        Change::Up if i > 0 => {
            v.swap(i, i - 1);
            false
        }
        Change::Down if i + 1 < v.len() => {
            v.swap(i, i + 1);
            false
        }
        Change::Up | Change::Down => return None,
    };
    Some((v, live))
}

fn action_row(ui: &mut egui::Ui, i: usize, n: usize, a: &mut Action, cx: &Choices<'_>) -> Option<Change> {
    let mut change = None;
    ui.horizontal(|ui| {
        ui.label(text(Type::DataSmall, format!("{:>2}", i + 1)).color(T.text_faint));
        ui.label(text(Type::Body, crate::i18n::t(a.label())).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button(tr!("Remove")).on_hover_text(tr!("Remove this action")).clicked() {
                change = Some(Change::Remove);
            }
            if i + 1 < n && crate::timeline::icon_button(ui, tr!("Move down"), None, Icon::ChevronDown).clicked() {
                change = Some(Change::Down);
            }
            if i > 0 && crate::timeline::icon_button(ui, tr!("Move up"), None, Icon::ChevronUp).clicked() {
                change = Some(Change::Up);
            }
        });
    });
    let edited = ui.indent("fields", |ui| fields(ui, a, cx)).inner;
    change.or(edited.map(Change::Edit))
}

/// An action's settings. `Some(live)` when one changed.
fn fields(ui: &mut egui::Ui, a: &mut Action, cx: &Choices<'_>) -> Option<bool> {
    let mut changed: Option<bool> = None;
    let main_here = cx.main;
    if let Some(t) = a.target_mut() {
        form_row(ui, FORM_LABEL_DOCK, tr!("Target"), |ui| {
            let shown = t.to_string();
            egui::ComboBox::from_id_salt("target").width(crate::theme::fit(ui, 200.0)).selected_text(shown.clone()).show_ui(ui, |ui| {
                let mut opts: Vec<(String, String)> = vec![("".into(), "this".into())];
                if !main_here {
                    opts.push(("parent".into(), "parent".into()));
                    opts.push(("root".into(), tr!("{name} (main timeline)", name = "root")));
                }
                for (p, k) in &cx.targets {
                    opts.push((p.clone(), if *k == SymbolKind::Button { tr!("{path} · button", path = p) } else { tr!("{path} · movie clip", path = p) }));
                }
                if !opts.iter().any(|(p, _)| Target::new(p.clone()).to_string() == shown) {
                    opts.push((shown.clone(), shown.clone()));
                }
                for (p, label) in opts {
                    let on = Target::new(p.clone()).to_string() == shown;
                    if ui.selectable_label(on, label).clicked() && !on {
                        *t = Target::new(p);
                        changed = Some(false);
                    }
                }
            })
            .response
            .set_name(tr!("Target"));
        });
    }
    let target = a.target().cloned().unwrap_or_default();
    match a {
        Action::GotoAndPlay { frame, scene, .. } | Action::GotoAndStop { frame, scene, .. } => {
            let resolved = cx.timeline_of(&target);
            let labels = cx.labels(&target);
            form_row(ui, FORM_LABEL_DOCK, tr!("Go to"), |ui| {
                let is_label = matches!(frame, FrameRef::Label(_));
                if ui.selectable_label(!is_label, tr!("Frame")).clicked() && is_label {
                    *frame = FrameRef::Number(0);
                    changed = Some(false);
                }
                if ui.selectable_label(is_label, tr!("Label")).on_hover_text(tr!("Frame labels survive frames being added or moved")).clicked() && !is_label {
                    *frame = FrameRef::Label(labels.first().cloned().unwrap_or_else(|| "label".into()));
                    changed = Some(false);
                }
                match frame {
                    FrameRef::Number(n) => {
                        let max = resolved.map_or(anicraft_engine::MAX_FRAME, |(tl, _)| tl.frame_count());
                        let mut shown = *n + 1;
                        if with_type(ui, Type::Data, |ui| ui.add(egui::DragValue::new(&mut shown).range(1..=max.max(1)).speed(0.2))).named(tr!("Frame number")).changed() {
                            *n = shown.saturating_sub(1);
                            changed = Some(true);
                        }
                    }
                    FrameRef::Label(l) => {
                        egui::ComboBox::from_id_salt("label").width(crate::theme::fit(ui, 140.0)).selected_text(l.as_str()).show_ui(ui, |ui| {
                            if labels.is_empty() {
                                ui.label(text(Type::Caption, tr!("No frame labels yet: name a keyframe in Properties › Label")));
                            }
                            for x in &labels {
                                if ui.selectable_label(x == l, x.as_str()).clicked() && x != l {
                                    *l = x.clone();
                                    changed = Some(false);
                                }
                            }
                        })
                        .response
                        .set_name(tr!("Frame label"));
                    }
                }
            });
            if resolved.is_some_and(|(_, main)| main) && cx.doc.scenes.len() > 1 {
                form_row(ui, FORM_LABEL_DOCK, tr!("Scene"), |ui| {
                    let shown = scene.clone().unwrap_or_else(|| tr!("This scene").into());
                    egui::ComboBox::from_id_salt("scene").width(crate::theme::fit(ui, 160.0)).selected_text(shown).show_ui(ui, |ui| {
                        if ui.selectable_label(scene.is_none(), tr!("This scene")).clicked() && scene.is_some() {
                            *scene = None;
                            changed = Some(false);
                        }
                        for s in &cx.doc.scenes {
                            if ui.selectable_label(scene.as_deref() == Some(s.name.as_str()), s.name.as_str()).clicked() {
                                *scene = Some(s.name.clone());
                                changed = Some(false);
                            }
                        }
                    })
                    .response
                    .set_name(tr!("Scene"));
                });
            }
        }
        Action::Trace { message } => {
            form_row(ui, FORM_LABEL_DOCK, tr!("Message"), |ui| {
                if ui.add(egui::TextEdit::singleline(message).desired_width(crate::theme::fit(ui, 220.0)).hint_text(tr!("written to Output"))).named(tr!("Trace message")).changed() {
                    changed = Some(true);
                }
            });
        }
        Action::SetProperty { property, value, .. } => {
            form_row(ui, FORM_LABEL_DOCK, tr!("Property"), |ui| {
                egui::ComboBox::from_id_salt("prop").width(crate::theme::fit(ui, 110.0)).selected_text(crate::i18n::t(property.label())).show_ui(ui, |ui| {
                    for p in Property::ALL {
                        if ui.selectable_label(*property == p, crate::i18n::t(p.label())).clicked() && *property != p {
                            *property = p;
                            *value = match p {
                                Property::Alpha | Property::Visible | Property::ScaleX | Property::ScaleY => 1.0,
                                _ => 0.0,
                            };
                            changed = Some(false);
                        }
                    }
                })
                .response
                .set_name(tr!("Property"));
                match property {
                    Property::Visible => {
                        let mut on = *value != 0.0;
                        if crate::theme::checkbox(ui, &mut on, tr!("Shown")).changed() {
                            *value = if on { 1.0 } else { 0.0 };
                            changed = Some(false);
                        }
                    }
                    Property::Alpha => {
                        let mut pct = *value * 100.0;
                        if with_type(ui, Type::Data, |ui| ui.add(egui::DragValue::new(&mut pct).range(0.0..=100.0).suffix(" %").speed(0.5).max_decimals(0))).named(tr!("Alpha")).changed() {
                            *value = pct / 100.0;
                            changed = Some(true);
                        }
                    }
                    p => {
                        let (lo, hi) = p.range();
                        let suffix = match p {
                            Property::Rotation => "°",
                            Property::X | Property::Y => " px",
                            _ => " ×",
                        };
                        if with_type(ui, Type::Data, |ui| ui.add(egui::DragValue::new(value).range(lo..=hi).suffix(suffix).speed(0.5).max_decimals(2))).named(crate::i18n::t(p.label())).changed() {
                            changed = Some(true);
                        }
                    }
                }
            });
        }
        Action::Stop { .. } | Action::Play { .. } | Action::NextFrame { .. } | Action::PrevFrame { .. } | Action::NextScene | Action::PrevScene => {}
    }
    changed
}
