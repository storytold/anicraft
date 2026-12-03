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

use crate::a11y::Named;
use crate::app::App;
use crate::code_editor::CodeEditor;
use crate::icons::{self, Icon};
use crate::theme::{FORM_LABEL_DOCK, T, TARGET, Type, font, form_row, text, with_type};
use anicraft_engine::doc::actions::{Action, FrameRef, FrameScript, KINDS, Language, Property, Seg, SourceScript, Target};
use anicraft_engine::doc::{Document, ElementKind, LayerId, LayerKind, SymbolId, SymbolKind, Timeline};
use serde_json::{Value, json};

/// A text-editing action of the script editor, from its right-click menu or the Edit menu (#733).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAction {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    Delete,
    SelectAll,
}

impl TextAction {
    /// Shared by the editor's right-click menu and the Edit menu while it has the keyboard.
    pub const ALL: [TextAction; 7] = [TextAction::Undo, TextAction::Redo, TextAction::Cut, TextAction::Copy, TextAction::Paste, TextAction::Delete, TextAction::SelectAll];

    /// Its name in the interface language.
    pub fn label(self) -> &'static str {
        match self {
            TextAction::Undo => tr!("Undo"),
            TextAction::Redo => tr!("Redo"),
            TextAction::Cut => tr!("Cut"),
            TextAction::Copy => tr!("Copy"),
            TextAction::Paste => tr!("Paste"),
            TextAction::Delete => tr!("Delete"),
            TextAction::SelectAll => tr!("Select All"),
        }
    }

    /// The key it stands for, as the menu and tooltip show it.
    pub fn shortcut(self) -> &'static str {
        match self {
            TextAction::Undo => "Ctrl+Z",
            TextAction::Redo => "Ctrl+Y",
            TextAction::Cut => "Ctrl+X",
            TextAction::Copy => "Ctrl+C",
            TextAction::Paste => "Ctrl+V",
            TextAction::Delete => "Delete",
            TextAction::SelectAll => "Ctrl+A",
        }
    }
}

/// What the panel remembers (view state, not saved).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// The keyframe whose action list is open while it holds no actions yet: an empty list is
    /// no list in the document, so the choice lives here until the first action is added.
    pub list_at: Option<KeyAt>,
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
    let area = ui.max_rect();
    let layer = ui.layer_id();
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
    // Whether the keyboard is in this panel (#733), for the Edit and View menus. A menu it
    // opened is on another layer and takes the focus: it keeps the flag until it closes.
    let inside = ui.ctx().memory(|m| m.focused()).and_then(|id| ui.ctx().read_response(id)).is_some_and(|r| r.layer_id == layer && area.contains(r.rect.center()));
    if inside {
        app.script_focus = true;
    } else if !ui.ctx().any_popup_open() {
        app.script_focus = false;
    }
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

/// Where the editor side is: the location label above the code, a note when there is nothing to
/// edit there, and the keyframe it shows when there is one.
struct Located {
    place: String,
    note: Option<String>,
    target: Option<FrameTarget>,
}

/// The right side: the location label and toolbar, then the code, or what the keyframe runs
/// instead when it holds an action list or a plug-in entry (changed in Properties).
fn editor_side(app: &mut App, ui: &mut egui::Ui) {
    // Where Enter in the tree and Alt+F9 move the keyboard: set again when the code is drawn.
    app.script_nav.editor = None;
    let doc = app.s.doc.clone();
    let Some(place) = located(app, &doc) else { return };
    let source = place.target.as_ref().and_then(|t| t.script.as_ref()).and_then(FrameScript::source).cloned();
    let holds = place.target.as_ref().map(|t| holds(app, t));
    let shown = holds == Some(Holds::Script) && source.is_some();
    ui.horizontal_wrapped(|ui| {
        ui.label(text(Type::Heading, place.place));
        ui.add_space(6.0);
        toolbar(app, ui, shown);
    });
    if let Some(note) = place.note {
        ui.label(text(Type::Caption, note));
    }
    let Some(t) = place.target else {
        app.script_nav.edit = None;
        return;
    };
    if !t.runs {
        // Graphics, buttons and guides never run frame scripts; a kept one is still shown.
        ui.label(text(Type::Caption, tr!("Frames here don't run (graphic and button timelines, guide layers); the script is kept with the document.")));
    }
    match holds.unwrap_or(Holds::Script) {
        Holds::Script => script_view(app, ui, &t, source.as_ref()),
        kind => {
            app.script_nav.edit = None;
            not_code(ui, &t, kind);
        }
    }
}

/// The script editor's toolbar (#733): its buttons, left to right, behind the location label.
/// Each calls its registered command when the build has one, and says why it can't when it
/// hasn't (`Pin Script` and the rest light up as soon as the command is registered). With no
/// script shown they are all dimmed.
fn toolbar(app: &mut App, ui: &mut egui::Ui, shown: bool) {
    // The buttons are full-size targets with no gap between them, so six of them fit a narrow
    // dock (they wrap in a narrower one).
    ui.spacing_mut().item_spacing.x = 0.0;
    // Pin Script: the tab that stays while the timeline moves elsewhere.
    match command(&["script.pin"]) {
        Some(id) if shown => {
            let r = tool_button(ui, tr!("Pin Script"), tr!("Keep this script open in the panel while you work elsewhere"), true, Icon::PinScript);
            if r.clicked() {
                app.invoke(id);
            }
            r
        }
        Some(_) => tool_button(ui, tr!("Pin Script"), tr!("Show a script to pin it"), false, Icon::PinScript),
        None => tool_button(ui, tr!("Pin Script"), tr!("Pinning scripts isn't built in this version yet"), false, Icon::PinScript),
    };
    // Insert Instance Path.
    match command(&["script.insert_instance_path", "script.instance_path"]) {
        Some(id) if shown => {
            let r = tool_button(ui, tr!("Insert Instance Path"), tr!("Insert the path of a named instance on this timeline"), true, Icon::InstancePath);
            if r.clicked() {
                app.invoke(id);
            }
            r
        }
        Some(_) => tool_button(ui, tr!("Insert Instance Path"), tr!("Show a script to insert into it"), false, Icon::InstancePath),
        None => tool_button(ui, tr!("Insert Instance Path"), tr!("Inserting instance paths isn't built in this version yet"), false, Icon::InstancePath),
    };
    // Code Snippets.
    match command(&["snippets.list", "script.snippets"]) {
        Some(id) if shown => {
            let r = tool_button(ui, tr!("Code Snippets"), tr!("Open the snippets and insert one into the script"), true, Icon::Snippets);
            if r.clicked() {
                app.invoke(id);
            }
            r
        }
        Some(_) => tool_button(ui, tr!("Code Snippets"), tr!("Show a script to insert a snippet into"), false, Icon::Snippets),
        None => tool_button(ui, tr!("Code Snippets"), tr!("The snippets panel isn't built in this version yet"), false, Icon::Snippets),
    };
    // Format Code.
    match command(&["script.format"]) {
        Some(id) if shown => {
            let r = tool_button(ui, tr!("Format Code"), tr!("Format the whole script"), true, Icon::FormatCode);
            if r.clicked() {
                app.invoke(id);
            }
            r
        }
        Some(_) => tool_button(ui, tr!("Format Code"), tr!("Show a script to format it"), false, Icon::FormatCode),
        None => tool_button(ui, tr!("Format Code"), tr!("Formatting code isn't built in this version yet"), false, Icon::FormatCode),
    };
    // Find in Script: the script's own find when there is one, else the document's Find and
    // Replace, said plainly in the tooltip so it never passes for something it isn't.
    match command(&["script.find_in", "script.find"]) {
        Some(id) if shown => {
            let r = tool_button(ui, tr!("Find in Script"), tr!("Find in this script"), true, Icon::FindInScript);
            if r.clicked() {
                app.invoke(id);
            }
            r
        }
        Some(_) => tool_button(ui, tr!("Find in Script"), tr!("Show a script to search it"), false, Icon::FindInScript),
        None if shown && anicraft_engine::find_command("find.search").is_some() => {
            let r = tool_button(ui, tr!("Find in Script"), tr!("Find in the document; finding inside the script isn't built yet"), true, Icon::FindInScript);
            if r.clicked() {
                app.invoke("find.search");
            }
            r
        }
        None => tool_button(ui, tr!("Find in Script"), tr!("Finding inside the script isn't built in this version yet"), false, Icon::FindInScript),
    };
    // Scripting Help: AniCraft's own guide, never a page outside the app.
    let help = if shown { tr!("Open the guide to scripts and interactivity") } else { tr!("Show a script to ask about it") };
    if tool_button(ui, tr!("Scripting Help"), help, shown, Icon::ScriptHelp).clicked() {
        app.open_help("interactivity.md#the-actions-panel");
    }
}

/// The first of `ids` this build registers, as the command to run.
fn command(ids: &[&'static str]) -> Option<&'static str> {
    ids.iter().copied().find(|id| anicraft_engine::find_command(id).is_some())
}

/// One toolbar button: a full-size target around an icon, named for the screen reader and with
/// its explanation on hover. A dimmed one keeps its name and says it is unavailable.
fn tool_button(ui: &mut egui::Ui, name: impl Into<String>, tip: impl Into<String>, enabled: bool, icon: Icon) -> egui::Response {
    let name = name.into();
    let tip = tip.into();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(TARGET + 4.0, TARGET), if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    let hovered = enabled && resp.hovered();
    ui.painter().rect_filled(rect, T.rc(), if hovered { T.header } else { egui::Color32::TRANSPARENT });
    let colour = if !enabled {
        T.text_faint
    } else if hovered {
        T.icon_hot
    } else {
        T.icon
    };
    icons::paint(ui.painter(), egui::Rect::from_center_size(rect.center(), egui::vec2(16.0, 16.0)), icon, colour);
    crate::a11y::control(ui, &resp, egui::accesskit::Role::Button, &name, None);
    resp.on_hover_text(tip)
}

/// The location above the code: layer and frame, with the scene (when the movie has several)
/// or the symbol when that isn't obvious; and a note when this frame has no keyframe to edit.
fn located(app: &App, doc: &Document) -> Option<Located> {
    let tl = app.s.timeline();
    let layer = tl.layer(app.s.layer)?;
    let frame = app.s.frame;
    let k = layer.keyframe_at(frame);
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
    let note = if layer.kind == LayerKind::Folder || (layer.kind == LayerKind::Guide && !k.is_some_and(is_kept)) {
        Some(tr!("Folders and guide layers don't run actions. Pick another layer in the timeline.").to_string())
    } else if k.is_none() {
        let key = app.keymap.primary("timeline.insert_blank_keyframe").map(crate::platform::shortcut_label).unwrap_or_default();
        Some(tr!("Frame {frame} is empty on this layer. Add a blank keyframe ({key}) to give it actions.", frame = frame + 1, key = key))
    } else if k.is_some_and(|k| k.start != frame) {
        let key = app.keymap.primary("timeline.insert_keyframe").map(crate::platform::shortcut_label).unwrap_or_default();
        let keyframe = k.map_or(1, |k| k.start + 1);
        Some(tr!("These run when the playhead enters frame {keyframe} (the keyframe). For frame {frame}, add a keyframe there ({key}).", keyframe = keyframe, frame = frame + 1, key = key))
    } else {
        None
    };
    Some(Located { place, note, target: keyframe(app, doc) })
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

/// The script's text in the code editor, which takes the room under the status; under it, the
/// line and column of the caret. Typing edits the document live (`script.set`, one undo step
/// per burst of typing). A keyframe with no script shows it empty.
fn script_view(app: &mut App, ui: &mut egui::Ui, t: &FrameTarget, src: Option<&SourceScript>) {
    // The text, with line endings shown as typed (a file's CR LF reads as one break).
    let shown = src.map(|s| if s.text.contains('\r') { s.text.replace("\r\n", "\n") } else { s.text.clone() }).unwrap_or_default();
    let mut edited = shown.clone();
    let editor_id = ui.make_persistent_id("act_script_editor");
    app.script_nav.editor = Some(editor_id);
    // A text action from the editor's right-click menu or the Edit menu (#733), carried out
    // before the editor is drawn so it looks like the pointer or keyboard did it.
    if let Some(action) = app.script_nav.edit.take() {
        let mut state = egui::text_edit::TextEditState::load(ui.ctx(), editor_id).unwrap_or_default();
        let clipboard = crate::platform::clipboard_text();
        if let Some(copied) = text_action(action, &mut edited, &mut state, clipboard.as_deref()) {
            ui.ctx().copy_text(copied);
        }
        state.store(ui.ctx(), editor_id);
        ui.ctx().memory_mut(|m| m.request_focus(editor_id));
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
    // The code takes the height left, less the readout under it.
    let room = ui.available_height();
    let width = ui.available_width();
    let mut editor = |ui: &mut egui::Ui| {
        let r = CodeEditor::new(editor_id, &mut edited).name(tr!("Frame script")).hint(tr!("// Type or paste a frame script")).problems(&bad).rows(12).show(ui);
        r.context_menu(|ui| editor_menu(app, ui));
        r
    };
    if room.is_finite() {
        let _ = ui.allocate_ui(egui::vec2(width, (room - STATUS_H).max(0.0)), |ui| editor(ui));
    } else {
        let _ = editor(ui);
    }
    // The caret, where egui keeps it for this editor.
    let at = egui::text_edit::TextEditState::load(ui.ctx(), editor_id).and_then(|st| st.cursor.char_range()).map_or(0, |r| r.primary.index.into());
    let (line, column, total) = caret_position(&edited, at);
    ui.label(text(Type::Data, tr!("Line {line} of {total}, Col {col}", line = line, total = total, col = column)).color(T.text_dim));
    if edited != shown {
        let mut p = t.base.clone();
        p["text"] = json!(edited);
        run(app, true, tr_noop!("Edit script"), "script.set", p);
    }
}

/// The code editor's right-click menu (#733): the text-editing commands always, and the
/// commands that need the rest of the script-editor work disabled until it is in the build,
/// saying why on hover rather than disappearing.
fn editor_menu(app: &mut App, ui: &mut egui::Ui) {
    ui.set_min_width(220.0);
    for action in TextAction::ALL {
        if text_item(ui, action) {
            app.script_nav.edit = Some(action);
            ui.close();
        }
    }
    ui.separator();
    let extras: [(&str, &[&str]); 4] = [
        (tr_noop!("Comment / Uncomment"), &["script.toggle_comment", "script.comment", "script.uncomment"]),
        (tr_noop!("Format Code"), &["script.format"]),
        (tr_noop!("Toggle Fold"), &["script.toggle_fold", "script.fold"]),
        (tr_noop!("Fold All"), &["script.fold_all", "script.unfold_all"]),
    ];
    for (label, ids) in extras {
        match command(ids) {
            Some(id) => crate::menus::cmd_item(app, ui, id),
            None => {
                ui.add_enabled(false, egui::Button::new(crate::i18n::t(label))).on_disabled_hover_text(tr!("Not built in this version yet"));
            }
        }
    }
}

/// One text action as a menu button, with its key.
fn text_item(ui: &mut egui::Ui, action: TextAction) -> bool {
    ui.add(egui::Button::new(action.label()).shortcut_text(text(Type::Key, crate::platform::shortcut_label(action.shortcut())))).clicked()
}

/// Carries out `action` on `text` and its caret (`state`). Returns the text to put on the
/// clipboard, for Copy and Cut. `clipboard`: what Paste inserts.
pub(crate) fn text_action(action: TextAction, text: &mut String, state: &mut egui::text_edit::TextEditState, clipboard: Option<&str>) -> Option<String> {
    let count = text.chars().count();
    let range = state.cursor.char_range().unwrap_or_else(|| egui::text::CCursorRange::one(egui::text::CCursor::new(count)));
    let chars = range.as_sorted_char_range();
    let (start, end) = (chars.start.0.min(count), chars.end.0.min(count));
    let slice = |text: &str| text.chars().skip(start).take(end - start).collect::<String>();
    let set_caret = |state: &mut egui::text_edit::TextEditState, at: usize| state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(at))));
    match action {
        TextAction::SelectAll => {
            state.cursor.set_char_range(Some(egui::text::CCursorRange::select_all_str(text)));
            None
        }
        TextAction::Copy => {
            let selected = slice(text);
            (!selected.is_empty()).then_some(selected)
        }
        TextAction::Cut => {
            let selected = slice(text);
            if selected.is_empty() {
                return None;
            }
            remove_range(text, start, end);
            set_caret(state, start);
            Some(selected)
        }
        TextAction::Paste => {
            let paste = clipboard.unwrap_or("");
            splice(text, start, end, paste);
            set_caret(state, start + paste.chars().count());
            None
        }
        TextAction::Delete => {
            remove_range(text, start, end);
            set_caret(state, start);
            None
        }
        TextAction::Undo | TextAction::Redo => {
            let current = (range, text.clone());
            let mut undoer = state.undoer();
            let next = if action == TextAction::Undo { undoer.undo(&current) } else { undoer.redo(&current) }.cloned();
            state.set_undoer(undoer);
            if let Some((at, previous)) = next {
                *text = previous;
                state.cursor.set_char_range(Some(at));
            }
            None
        }
    }
}

/// Replaces characters `start..end` (in characters) with `with`.
fn splice(text: &mut String, start: usize, end: usize, with: &str) {
    let at = |n: usize| text.char_indices().nth(n).map_or(text.len(), |(b, _)| b);
    let (a, b) = (at(start), at(end));
    let mut out = String::with_capacity(text.len() + with.len());
    out.push_str(&text[..a]);
    out.push_str(with);
    out.push_str(&text[b..]);
    *text = out;
}

fn remove_range(text: &mut String, start: usize, end: usize) {
    splice(text, start, end, "");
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
        collect_targets(doc, tl, "", 0, &mut targets);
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

/// Named movie clip and button instances on `tl` and inside them, as dot paths.
fn collect_targets(doc: &Document, tl: &Timeline, prefix: &str, depth: usize, out: &mut Vec<(String, SymbolKind)>) {
    if depth > 3 || out.len() >= 200 {
        return;
    }
    for e in tl.layers.iter().flat_map(|l| l.keyframes.iter()).flat_map(|k| k.elements.iter()) {
        let ElementKind::Symbol { symbol, .. } = &e.kind else { continue };
        let Some(sym) = doc.symbol(*symbol) else { continue };
        if e.name.is_empty() || sym.kind == SymbolKind::Graphic {
            continue;
        }
        let path = if prefix.is_empty() { e.name.clone() } else { format!("{prefix}.{}", e.name) };
        if out.iter().any(|(p, _)| *p == path) {
            continue;
        }
        out.push((path.clone(), sym.kind));
        if sym.kind == SymbolKind::MovieClip {
            collect_targets(doc, &sym.timeline, &path, depth + 1, out);
        }
    }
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
