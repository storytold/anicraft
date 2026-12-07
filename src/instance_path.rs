//! Insert Instance Path: a small window that lists the named instances a frame script can
//! reach, and writes the chosen path at the caret (`script.set`, one undo step).

use crate::a11y::Named;
use crate::app::App;
use crate::theme::{T, Type, color, font, text};
use anicraft_engine::NamedInstance;

/// Where the caret goes once a path has been written, applied on the next editor frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Place {
    /// Character index in the script as the editor shows it (line endings as one break).
    pub caret: Option<usize>,
    /// The editor takes the keyboard.
    pub focus: bool,
}

/// The window's choice, while it is open.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Picker {
    absolute: bool,
    cursor: usize,
    /// Ask for the keyboard on the current row once, then leave Tab free.
    focus: bool,
}

/// One named instance in the list, outer instances before the ones inside them.
struct Row {
    name: String,
    /// The path the current Relative / Absolute choice would insert.
    shown: String,
    depth: usize,
    /// It has named instances inside it, and those rows are listed under it.
    branch: bool,
}

/// Opens the window for the keyframe the Actions panel is showing. A frame with no keyframe,
/// or one that holds an action list or a plug-in entry, is left as it is and the reason is
/// said in the status bar.
pub fn open(app: &mut App) {
    if let Err(why) = script_target(app) {
        app.status_err(why);
        return;
    }
    app.path_picker = Some(Picker { absolute: false, cursor: 0, focus: true });
}

/// Escape closes the window from anywhere and puts the keyboard back in the editor. Called
/// before the panels, so a focused script does not take the key first.
pub fn consume_escape(app: &mut App, ctx: &egui::Context) {
    if app.path_picker.is_some() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        app.path_picker = None;
        app.path_place.focus = true;
    }
}

/// The window, when it is open.
pub fn window(app: &mut App, ctx: &egui::Context) {
    if app.path_picker.is_none() {
        return;
    }
    if let Err(why) = script_target(app) {
        app.path_picker = None;
        app.status_err(why);
        return;
    }
    let mut open = true;
    let mut chosen: Option<String> = None;
    crate::windows::new(ctx, tr!("Insert Instance Path"))
        .id(egui::Id::unique("insert_instance_path"))
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_width(340.0)
        .show(ctx, |ui| {
            chosen = contents(app, ui);
        });
    if let Some(path) = chosen {
        commit(app, ctx, &path);
        return;
    }
    if !open {
        app.path_picker = None;
        app.path_place.focus = true;
    }
}

/// The keyframe the panel would edit, or why a path cannot be inserted there.
fn script_target(app: &App) -> Result<crate::actions_panel::FrameTarget, &'static str> {
    let Some(t) = crate::actions_panel::shown_target(app, &app.s.doc) else {
        return Err(tr!("There is no keyframe here to insert a path into."));
    };
    if crate::actions_panel::holds(app, &t) != crate::actions_panel::Holds::Script {
        return Err(tr!("This keyframe doesn't hold a script. In Properties, set it to code, then insert a path."));
    }
    Ok(t)
}

/// Writes `insert` over the editor's selection (or at the caret) and closes the window.
fn commit(app: &mut App, ctx: &egui::Context, insert: &str) {
    let ready = match script_target(app) {
        Ok(t) => t,
        Err(why) => {
            app.status_err(why);
            return;
        }
    };
    let shown = crate::actions_panel::shown_script(ready.script.as_ref().and_then(anicraft_engine::doc::actions::FrameScript::source));
    let (start, end) = selection(app, ctx);
    let (text, caret) = splice(&shown, start, end, insert);
    let mut params = ready.base.clone();
    params["text"] = serde_json::json!(text);
    // Typing coalesces into one gesture. The insert is its own step, after that burst.
    app.s.end_gesture();
    if app.run("script.set", params).is_some() {
        app.path_place.caret = Some(caret);
        app.path_place.focus = true;
        app.path_picker = None;
        app.status_ok(tr!("Inserted the instance path"));
    }
}

/// The editor's selection as character indexes, or the start when it has not been drawn yet.
fn selection(app: &App, ctx: &egui::Context) -> (usize, usize) {
    let Some(id) = app.script_nav.editor else { return (0, 0) };
    egui::text_edit::TextEditState::load(ctx, id)
        .and_then(|st| st.cursor.char_range())
        .map_or((0, 0), |r| (r.primary.index.into(), r.secondary.index.into()))
}

/// `text` with the characters `start..end` replaced by `insert`. Indexes count characters.
/// The caret is the index just after the inserted text. A reversed range covers the same span.
pub(crate) fn splice(text: &str, start: usize, end: usize, insert: &str) -> (String, usize) {
    let mut chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    let a = start.min(end).min(n);
    let b = start.max(end).min(n);
    let ins: Vec<char> = insert.chars().collect();
    let caret = a + ins.len();
    chars.splice(a..b, ins);
    (chars.into_iter().collect(), caret)
}

fn contents(app: &mut App, ui: &mut egui::Ui) -> Option<String> {
    let mut absolute = app.path_picker.as_ref().is_some_and(|p| p.absolute);
    let focus = app.path_picker.as_mut().is_some_and(|p| std::mem::take(&mut p.focus));
    let (rel, abs) = ui
        .horizontal(|ui| {
            let rel = ui.add(egui::RadioButton::new(!absolute, tr!("Relative"))).named(tr!("Relative"));
            let abs = ui.add(egui::RadioButton::new(absolute, tr!("Absolute"))).named(tr!("Absolute"));
            (rel, abs)
        })
        .inner;
    if rel.clicked() {
        absolute = false;
    }
    if abs.clicked() {
        absolute = true;
    }
    if let Some(p) = app.path_picker.as_mut() {
        p.absolute = absolute;
    }
    let rows = list_rows(app, absolute);
    let mut cursor = app.path_picker.as_ref().map(|p| p.cursor).unwrap_or(0);
    if !rows.is_empty() {
        cursor = cursor.min(rows.len() - 1);
    }
    if let Some(p) = app.path_picker.as_mut() {
        p.cursor = cursor;
    }
    if rows.is_empty() {
        ui.label(text(Type::Caption, tr!("This timeline has no named instances.")));
        if focus {
            rel.request_focus();
        }
        return None;
    }
    let (chosen, move_to) = show_rows(ui, &rows, cursor, focus);
    if chosen.is_none()
        && let Some(i) = move_to
        && let Some(p) = app.path_picker.as_mut()
    {
        p.cursor = i;
        p.focus = true;
    }
    chosen
}

/// Named movie clips and buttons under the timeline being edited, in document order.
fn list_rows(app: &App, absolute: bool) -> Vec<Row> {
    let nodes = anicraft_engine::named_instances(&app.s.doc, app.s.timeline());
    let from_owned = anicraft_engine::editing_path(&app.s).unwrap_or_default();
    let from: Vec<&str> = from_owned.iter().map(String::as_str).collect();
    let mut down = Vec::new();
    let mut out = Vec::new();
    walk(&nodes, &from, &mut down, 0, absolute, &mut out);
    out
}

fn walk(nodes: &[NamedInstance], from: &[&str], down: &mut Vec<String>, depth: usize, absolute: bool, out: &mut Vec<Row>) {
    for n in nodes {
        down.push(n.name.clone());
        let names: Vec<&str> = down.iter().map(String::as_str).collect();
        let shown = anicraft_engine::doc::actions::instance_path(from, &names, absolute);
        out.push(Row { name: n.name.clone(), shown, depth, branch: !n.children.is_empty() });
        walk(&n.children, from, down, depth + 1, absolute, out);
        down.pop();
    }
}

/// What the list did this frame: a path to insert, or a row the arrows moved to.
fn show_rows(ui: &mut egui::Ui, rows: &[Row], cursor: usize, focus: bool) -> (Option<String>, Option<usize>) {
    let mut chosen = None;
    let mut move_to = None;
    let ctx = ui.ctx().clone();
    let tree_id = ui.make_persistent_id("instance_paths");
    ui.scope_builder(egui::UiBuilder::new().id_salt("instance_path_tree").sense(egui::Sense::hover()), |ui| {
        ctx.accesskit_node_builder(ui.unique_id(), |n| {
            n.set_role(egui::accesskit::Role::Tree);
            n.set_label(tr!("Named instances"));
        });
        egui::ScrollArea::vertical().id_salt("instance_path_rows").max_height(8.0 * crate::theme::TARGET).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, row) in rows.iter().enumerate() {
                let id = tree_id.with(i);
                // One Tab stop. The arrows move between rows.
                let sense = if i == cursor { egui::Sense::click() } else { egui::Sense::click() - egui::Sense::FOCUSABLE };
                let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), crate::theme::TARGET), egui::Sense::hover());
                let resp = ui.interact(rect, id, sense);
                if i == cursor || resp.hovered() {
                    ui.painter().rect_filled(rect, T.rc(), if i == cursor { T.accent_dim } else { T.hover });
                }
                if resp.has_focus() {
                    ui.painter().rect_stroke(rect.shrink(1.0), T.rc(), egui::Stroke::new(2.0, T.accent), egui::StrokeKind::Inside);
                }
                let label = tr!("{name}, {path}", name = row.name.as_str(), path = row.shown.as_str());
                paint_row(ui, rect, row, &label);
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::TreeItem, true, &label));
                ctx.accesskit_node_builder(id, |n| {
                    n.set_level(row.depth + 1);
                    if row.branch {
                        n.set_expanded(true);
                    }
                    n.set_position_in_set(i + 1);
                    n.set_size_of_set(rows.len());
                });
                if focus && i == cursor {
                    resp.request_focus();
                }
                if resp.clicked() {
                    chosen = Some(row.shown.clone());
                }
                if resp.has_focus() {
                    ctx.memory_mut(|m| {
                        m.set_focus_lock_filter(id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() })
                    });
                    let pressed = |k: egui::Key| ctx.input_mut(|inp| inp.consume_key(egui::Modifiers::NONE, k));
                    if pressed(egui::Key::ArrowDown) || pressed(egui::Key::ArrowRight) {
                        if i + 1 < rows.len() {
                            move_to = Some(i + 1);
                        }
                    } else if pressed(egui::Key::ArrowUp) || pressed(egui::Key::ArrowLeft) {
                        move_to = i.checked_sub(1);
                    } else if pressed(egui::Key::Enter) {
                        chosen = Some(row.shown.clone());
                    }
                }
            }
        });
    });
    (chosen, move_to)
}

/// The instance name, then the path that would be inserted. The accessible name is the same
/// text, so it starts with the name that is drawn first.
fn paint_row(ui: &egui::Ui, rect: egui::Rect, row: &Row, label: &str) {
    let body = egui::TextFormat { font_id: font(Type::Body), color: color(Type::Body), ..Default::default() };
    let path = egui::TextFormat { font_id: font(Type::Path), color: color(Type::Path), ..Default::default() };
    let mut job = egui::text::LayoutJob::default();
    match label.rfind(row.shown.as_str()) {
        Some(at) => {
            job.append(label.get(..at).unwrap_or(""), 0.0, body);
            job.append(label.get(at..).unwrap_or(label), 0.0, path);
        }
        None => job.append(label, 0.0, body),
    }
    let indent = 8.0 + row.depth.min(8) as f32 * 14.0;
    job.wrap.max_width = f32::INFINITY;
    let galley = ui.painter().layout_job(job);
    let at = egui::pos2(rect.left() + indent, rect.center().y - galley.rect.height() / 2.0);
    ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())).galley(at, galley, color(Type::Body));
}
