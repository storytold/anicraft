//! Window › Code Snippets (#732): a small floating library of ActionScript 3.0 snippets, built
//! in and the artist's own, grouped by language and topic.
//!
//! Double-click a snippet (or press Enter, or Insert) and its code goes into the frame script at
//! the caret of the Actions panel, as one undo step (`snippets.insert`). A snippet that acts on
//! an instance asks for the instance's name, offering the name of the one instance selected on
//! the stage. Add, Edit and Delete change the artist's own snippets (`snippets.save` and
//! `snippets.delete`); Import and Export move them as a JSON file. The panel reads the tree from
//! the session every frame, so a change by any command shows at once.
//!
//! The tree is a keyboard tree like the script navigator's: one Tab stop, Up and Down move,
//! Left and Right close and open groups, Enter inserts, and the toolbar is beside it. Everything
//! is named for a screen reader and the choice is announced on the status line.

use crate::a11y::{self, Named};
use crate::app::App;
use crate::theme::{T, TARGET, Type, color, font, text};
use anicraft_engine::snippets::{self, Entry, PLACEHOLDER};
use egui::{Id, Key, Modifiers, Role, Sense, Stroke, StrokeKind, WidgetInfo, pos2, vec2};
use serde_json::json;
use std::collections::HashSet;

/// The panel's view state (not kept in the document).
#[derive(Default)]
pub struct SnippetsView {
    pub open: bool,
    /// The groups (a language or a topic) that are closed.
    closed: HashSet<String>,
    /// The row the keyboard is on while the tree has focus.
    cursor: Option<String>,
    /// A row the keyboard is on its way to: scrolled into view first, then focused.
    pending: Option<String>,
    /// The row whose snippet Insert acts on.
    selected: Option<String>,
    /// A snippet asking for an instance name, and the name typed.
    asking: Option<Entry>,
    instance: String,
    /// A user snippet being added or edited.
    editor: Option<EditForm>,
    edit_focus: bool,
    /// A snippet of the user's whose deletion is being confirmed.
    confirm_delete: Option<String>,
}

/// The form for adding or changing a snippet of the user's.
struct EditForm {
    /// The snippet being replaced, when this is an edit.
    from: Option<String>,
    name: String,
    topic: String,
    description: String,
    code: String,
}

/// One visible row, top to bottom.
#[derive(Clone, Debug, PartialEq)]
enum Row {
    Group { key: String, depth: usize, name: String, count: usize, open: bool },
    Snippet { depth: usize, entry: Entry },
}

impl Row {
    fn key(&self) -> String {
        match self {
            Row::Group { key, .. } => key.clone(),
            Row::Snippet { entry, .. } => snippet_key(entry),
        }
    }

    fn depth(&self) -> usize {
        match self {
            Row::Group { depth, .. } | Row::Snippet { depth, .. } => *depth,
        }
    }
}

fn language_key(language: &str) -> String {
    format!("language:{language}")
}

fn topic_key(language: &str, topic: &str) -> String {
    format!("topic:{language}:{topic}")
}

fn snippet_key(entry: &Entry) -> String {
    format!("snippet:{}:{}", if entry.builtin { "builtin" } else { "user" }, entry.id)
}

/// Opens the panel.
pub fn open(app: &mut App) {
    app.snippets.open = true;
}

/// Opens or closes Window › Code Snippets.
pub fn toggle(app: &mut App) {
    app.snippets.open = !app.snippets.open;
}

/// Copies the session's snippets into the preferences when a command changed them, and saves
/// them (not in screenshot or test runs, which never write the user's preferences).
pub fn sync(app: &mut App) {
    if app.s.snippets == app.prefs.snippets {
        return;
    }
    app.prefs.snippets = app.s.snippets.clone();
    if app.shot.is_none()
        && let Err(e) = app.prefs.save()
    {
        app.status_err(tr!("Could not save preferences: {e}", e = e));
    }
}

/// The visible rows: each language, then its topics, a group's snippets only while it is open.
fn rows(app: &App) -> Vec<Row> {
    let tree = snippets::tree(&app.s.snippets);
    let mut out = Vec::new();
    for group in tree {
        if group.topics.is_empty() {
            continue;
        }
        let count: usize = group.topics.iter().map(|t| t.snippets.len()).sum();
        let key = language_key(&group.key);
        let open = !app.snippets.closed.contains(&key);
        let name = crate::i18n::t_dyn(group.name.as_str()).into_owned();
        out.push(Row::Group { key, depth: 0, name: group_name(&name, count), count, open });
        if !open {
            continue;
        }
        for topic in group.topics {
            let key = topic_key(&group.key, &topic.name);
            let open = !app.snippets.closed.contains(&key);
            let name = crate::i18n::t_dyn(topic.name.as_str()).into_owned();
            out.push(Row::Group { key, depth: 1, name: group_name(&name, topic.snippets.len()), count: topic.snippets.len(), open });
            if open {
                out.extend(topic.snippets.into_iter().map(|entry| Row::Snippet { depth: 2, entry }));
            }
        }
    }
    out
}

fn group_name(name: &str, count: usize) -> String {
    trn!("{name} · {n} snippet", "{name} · {n} snippets", count, name = name)
}

/// The row's snippet, when it is one.
fn row_entry(rows: &[Row], key: &str) -> Option<Entry> {
    rows.iter().find(|r| r.key() == key).and_then(|r| match r {
        Row::Snippet { entry, .. } => Some(entry.clone()),
        Row::Group { .. } => None,
    })
}

/// The snippets tree window.
pub fn show(app: &mut App, ctx: &egui::Context) {
    if !app.snippets.open {
        return;
    }
    sync(app);
    let mut open = true;
    let at = ctx.content_rect().right_top() + vec2(-370.0, 110.0);
    let shown = crate::windows::new(ctx, tr!("Code Snippets")).id(Id::unique("code_snippets")).open(&mut open).default_pos(at).default_width(330.0).default_height(560.0).resizable(true).collapsible(false).show(ctx, |ui| panel(app, ui));
    a11y::name_title_bar(&shown, tr!("Code Snippets"));
    app.snippets.open &= open;
    sync(app);
}

fn panel(app: &mut App, ui: &mut egui::Ui) {
    ui.label(text(Type::Caption, tr!("Insert a snippet into the frame script at the caret. Snippets that name an instance ask for its name.")));
    let list = rows(app);
    let selected = row_entry(&list, app.snippets.selected.as_deref().unwrap_or(""));
    toolbar(app, ui, selected.as_ref());

    // A snippet that needs an instance: its name, then Insert.
    if let Some(wanted) = app.snippets.asking.clone() {
        instance_prompt(app, ui, &wanted);
    }
    // Deleting a user snippet can't be undone: ask first.
    if let Some(name) = app.snippets.confirm_delete.clone() {
        ui.horizontal_wrapped(|ui| {
            ui.label(text(Type::Body, tr!("Delete “{name}”?", name = name.as_str())));
            if ui.button(tr!("Delete")).named(tr!("Delete the snippet")).clicked() {
                delete(app, &name);
            }
            if ui.button(tr!("Cancel")).named(tr!("Cancel and keep the snippet")).clicked() {
                app.snippets.confirm_delete = None;
            }
        });
    }
    if app.snippets.editor.is_some() {
        editor(app, ui);
    }

    let height = ui.available_height();
    let tree_h = if height.is_finite() { (height - 34.0).max(90.0) } else { 360.0 };
    tree(app, ui, &list, tree_h);

    ui.horizontal(|ui| {
        if ui.button(tr!("Import…")).on_hover_text(tr!("Adds the snippets in a snippet file to yours")).clicked() {
            app.invoke("snippets.import");
        }
        let any = !app.s.snippets.is_empty();
        if ui.add_enabled(any, egui::Button::new(tr!("Export…"))).on_hover_text(tr!("Writes your snippets to a snippet file, to use on another computer")).clicked() {
            app.invoke("snippets.export");
        }
        ui.label(text(Type::Caption, tr!("{n} of your own", n = app.s.snippets.user().len())).color(T.text_dim));
    });
}

fn toolbar(app: &mut App, ui: &mut egui::Ui, selected: Option<&Entry>) {
    ui.horizontal_wrapped(|ui| {
        let can_insert = selected.is_some();
        if ui.add_enabled(can_insert, egui::Button::new(tr!("Insert"))).named(tr!("Insert the snippet")).on_hover_text(tr!("Inserts the snippet at the caret of the frame script")).clicked()
            && let Some(entry) = selected
        {
            begin_insert(app, ui.ctx(), entry.clone());
        }
        if ui.button(tr!("Add Snippet…")).named(tr!("Add Snippet: one of your own")).clicked() {
            app.snippets.editor = Some(EditForm { from: None, name: String::new(), topic: snippets::DEFAULT_TOPIC.to_string(), description: String::new(), code: String::new() });
            app.snippets.edit_focus = true;
            app.snippets.confirm_delete = None;
        }
        let mine = selected.filter(|e| !e.builtin);
        if ui.add_enabled(mine.is_some(), egui::Button::new(tr!("Edit…"))).named(tr!("Edit this snippet")).clicked()
            && let Some(entry) = mine
        {
            app.snippets.editor = Some(EditForm { from: Some(entry.name.clone()), name: entry.name.clone(), topic: entry.topic.clone(), description: entry.description.clone(), code: entry.code.clone() });
            app.snippets.edit_focus = true;
            app.snippets.confirm_delete = None;
        }
        if ui.add_enabled(mine.is_some(), egui::Button::new(tr!("Delete…"))).named(tr!("Delete this snippet")).clicked()
            && let Some(entry) = mine
        {
            app.snippets.confirm_delete = Some(entry.name.clone());
            app.snippets.editor = None;
        }
    });
}

fn instance_prompt(app: &mut App, ui: &mut egui::Ui, wanted: &Entry) {
    ui.horizontal_wrapped(|ui| {
        let name = crate::i18n::t_dyn(wanted.name.as_str()).into_owned();
        ui.label(text(Type::Body, tr!("“{name}” needs an instance name.", name = name.as_str())));
        let field = ui.add(egui::TextEdit::singleline(&mut app.snippets.instance).desired_width(crate::theme::fit(ui, 140.0)).hint_text(tr!("instance name"))).named(tr!("Instance name"));
        if field.has_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            begin_insert(app, ui.ctx(), wanted.clone());
            return;
        }
        if ui.button(tr!("Insert")).named(tr!("Insert with this instance")).clicked() {
            begin_insert(app, ui.ctx(), wanted.clone());
        }
        if ui.button(tr!("Cancel")).named(tr!("Cancel inserting the snippet")).clicked() {
            app.snippets.asking = None;
            app.snippets.instance.clear();
        }
    });
}

fn editor(app: &mut App, ui: &mut egui::Ui) {
    let Some(form) = app.snippets.editor.as_mut() else { return };
    ui.separator();
    ui.label(text(Type::Heading, if form.from.is_some() { tr!("Edit snippet") } else { tr!("New snippet") }));
    let mut save = false;
    let mut cancel = false;
    ui.horizontal(|ui| {
        ui.label(text(Type::Label, tr!("Name")));
        let r = ui.add(egui::TextEdit::singleline(&mut form.name).desired_width(ui.available_width())).named(tr!("Snippet name"));
        if std::mem::take(&mut app.snippets.edit_focus) {
            r.request_focus();
        }
    });
    ui.horizontal(|ui| {
        ui.label(text(Type::Label, tr!("Topic")));
        ui.add(egui::TextEdit::singleline(&mut form.topic).desired_width(ui.available_width())).named(tr!("Snippet topic"));
    });
    ui.horizontal(|ui| {
        ui.label(text(Type::Label, tr!("Description")));
        ui.add(egui::TextEdit::singleline(&mut form.description).desired_width(ui.available_width())).named(tr!("Snippet description"));
    });
    ui.label(text(Type::Label, tr!("Code")));
    ui.add(egui::TextEdit::multiline(&mut form.code).desired_rows(6).desired_width(f32::INFINITY).font(font(Type::Path)).hint_text(tr!("// ActionScript 3.0"))).named(tr!("Snippet code"));
    let needs = form.code.contains(PLACEHOLDER);
    ui.label(text(Type::Caption, tr!("Write {placeholder} where an instance name goes.", placeholder = PLACEHOLDER)).color(if needs { T.text_dim } else { T.text_faint }));
    ui.horizontal(|ui| {
        let ready = !form.name.trim().is_empty() && !form.code.trim().is_empty();
        if ui.add_enabled(ready, egui::Button::new(tr!("Save"))).named(tr!("Save the snippet")).clicked() {
            save = true;
        }
        if ui.button(tr!("Cancel")).named(tr!("Cancel the snippet")).clicked() {
            cancel = true;
        }
    });
    if cancel {
        app.snippets.editor = None;
    }
    if save {
        let form = app.snippets.editor.take().unwrap_or(EditForm { from: None, name: String::new(), topic: snippets::DEFAULT_TOPIC.to_string(), description: String::new(), code: String::new() });
        let mut p = json!({"name": form.name, "code": form.code, "topic": form.topic, "description": form.description});
        if let Some(from) = form.from {
            p["from"] = json!(from);
        }
        let name = form.name.clone();
        if let Some(v) = app.run("snippets.save", p) {
            let saved = v["name"].as_str().unwrap_or(&name).to_string();
            app.snippets.selected = Some(format!("snippet:user:{saved}"));
            app.status_ok(tr!("Saved the snippet “{name}”.", name = saved.as_str()));
        }
    }
}

/// The tree of languages, topics and snippets.
fn tree(app: &mut App, ui: &mut egui::Ui, list: &[Row], height: f32) {
    let ctx = ui.ctx().clone();
    let tree_id = ui.make_persistent_id("snippets_tree");
    let id_of = |k: &str| tree_id.with(k);
    let focused = list.iter().position(|r| ctx.memory(|m| m.has_focus(id_of(&r.key()))));
    if focused.is_none() && app.snippets.pending.is_none() {
        app.snippets.cursor = None;
    }
    let selected = app.snippets.selected.clone();
    let stop = stop_of(list, app.snippets.cursor.as_deref(), selected.as_deref());
    let pending = app.snippets.pending.clone();
    let mut arrived = false;
    let mut act: Option<Action> = None;

    ui.scope_builder(egui::UiBuilder::new().id_salt("snippets_tree_area").sense(Sense::hover()), |ui| {
        ctx.accesskit_node_builder(ui.unique_id(), |n| {
            n.set_role(Role::Tree);
            n.set_label(tr!("Code snippets by language and topic"));
        });
        if list.is_empty() {
            ui.label(text(Type::Caption, tr!("No snippets yet.")));
            return;
        }
        egui::ScrollArea::vertical().id_salt("snippets_rows").max_height(height).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, row) in list.iter().enumerate() {
                let key = row.key();
                let id = id_of(&key);
                // One Tab stop in the tree; the arrows move between rows.
                let sense = if Some(i) == stop { Sense::click() } else { Sense::click() - Sense::FOCUSABLE };
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), TARGET), Sense::hover());
                let resp = ui.interact(rect, id, sense);
                let is_selected = selected.as_deref() == Some(key.as_str());
                let p = ui.painter();
                if is_selected || resp.hovered() {
                    p.rect_filled(rect, T.rc(), if is_selected { T.accent_dim } else { T.hover });
                }
                if is_selected {
                    crate::theme::accent_bar(p, egui::Rect::from_min_size(rect.left_top(), vec2(3.0, rect.height())));
                }
                let indent = 8.0 + row.depth().min(8) as f32 * 14.0;
                let mut job = egui::text::LayoutJob::default();
                let name = match row {
                    Row::Group { name, open, .. } => {
                        let chevron = egui::Rect::from_center_size(pos2(rect.left() + indent + 6.0, rect.center().y), vec2(12.0, 12.0));
                        crate::icons::paint(p, chevron, if *open { crate::icons::Icon::ChevronDown } else { crate::icons::Icon::ChevronRight }, T.icon);
                        job.append(name, 0.0, egui::TextFormat { font_id: font(Type::Body), color: color(Type::Body), ..Default::default() });
                        name.clone()
                    }
                    Row::Snippet { entry, .. } => {
                        let said = crate::i18n::t_dyn(entry.name.as_str()).into_owned();
                        job.append(&said, 0.0, egui::TextFormat { font_id: font(Type::Body), color: color(Type::Body), ..Default::default() });
                        said
                    }
                };
                let x = rect.left() + indent + if matches!(row, Row::Group { .. }) { 18.0 } else { 6.0 };
                job.wrap.max_width = f32::INFINITY;
                let galley = ui.painter().layout_job(job);
                let at = pos2(x, rect.center().y - galley.rect.height() / 2.0);
                ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())).galley(at, galley, color(Type::Body));
                let hint = match row {
                    Row::Group { .. } => None,
                    Row::Snippet { entry, .. } => Some(crate::i18n::t_dyn(entry.description.as_str()).into_owned()),
                };
                resp.widget_info(|| WidgetInfo::labeled(Role::TreeItem, true, &name));
                let (depth, open) = match row {
                    Row::Group { depth, open, .. } => (*depth, Some(*open)),
                    Row::Snippet { depth, .. } => (*depth, None),
                };
                ctx.accesskit_node_builder(id, |n| {
                    n.set_level(depth + 1);
                    n.set_selected(is_selected);
                    if let Some(o) = open {
                        n.set_expanded(o);
                    }
                    n.set_position_in_set(i + 1);
                    n.set_size_of_set(list.len());
                });
                if resp.has_focus() {
                    ui.painter().rect_stroke(rect.shrink(1.0), T.rc(), Stroke::new(2.0, T.accent), StrokeKind::Inside);
                }
                if resp.gained_focus() {
                    resp.scroll_to_me(None);
                }
                if pending.as_deref() == Some(key.as_str()) {
                    resp.scroll_to_me(None);
                    if ui.clip_rect().intersects(rect) {
                        ctx.memory_mut(|m| m.request_focus(id));
                        arrived = true;
                    }
                }
                let resp = match hint {
                    Some(hint) => resp.on_hover_text(hint),
                    None => resp,
                };
                let choose = || match row {
                    Row::Group { key, .. } => Action::Toggle(key.clone()),
                    Row::Snippet { entry, .. } => Action::Insert(entry.clone()),
                };
                if resp.clicked() {
                    act = Some(match row {
                        Row::Group { .. } => choose(),
                        Row::Snippet { entry, .. } => Action::Select(key.clone(), Some(entry.clone())),
                    });
                }
                if resp.double_clicked()
                    && let Row::Snippet { entry, .. } = row
                {
                    act = Some(Action::Insert(entry.clone()));
                }
                if resp.has_focus() {
                    ctx.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
                    let pressed = |k: Key| ctx.input_mut(|inp| inp.consume_key(Modifiers::NONE, k));
                    let target = |at: Option<usize>| at.and_then(|j| list.get(j)).map(|r| Action::Focus(r.key()));
                    if pressed(Key::ArrowDown) {
                        act = target((i + 1 < list.len()).then_some(i + 1));
                    } else if pressed(Key::ArrowUp) {
                        act = target(i.checked_sub(1));
                    } else if pressed(Key::ArrowRight) {
                        match row {
                            Row::Group { key, open: false, .. } => act = Some(Action::Toggle(key.clone())),
                            Row::Group { open: true, .. } => act = target((i + 1 < list.len()).then_some(i + 1)),
                            Row::Snippet { .. } => {}
                        }
                    } else if pressed(Key::ArrowLeft) {
                        match row {
                            Row::Group { key, open: true, .. } => act = Some(Action::Toggle(key.clone())),
                            _ => act = target(parent_of(list, i)),
                        }
                    } else if pressed(Key::Enter) || pressed(Key::Space) {
                        act = Some(choose());
                    }
                }
            }
        });
    });

    if arrived {
        app.snippets.pending = None;
    } else if pending.is_some() {
        ctx.request_repaint();
    }
    match act {
        Some(Action::Focus(key)) => {
            app.snippets.cursor = Some(key.clone());
            app.snippets.pending = Some(key.clone());
            if row_entry(list, &key).is_some() {
                app.snippets.selected = Some(key);
            }
        }
        Some(Action::Select(key, entry)) => {
            app.snippets.cursor = Some(key.clone());
            app.snippets.selected = Some(key);
            app.snippets.confirm_delete = None;
            if let Some(entry) = entry {
                app.snippets.asking = None;
                app.snippets.instance.clear();
                let name = crate::i18n::t_dyn(entry.name.as_str()).into_owned();
                app.status_ok(tr!("{name}: {description}", name = name.as_str(), description = crate::i18n::t_dyn(entry.description.as_str())));
            }
        }
        Some(Action::Toggle(key)) => {
            if !app.snippets.closed.remove(&key) {
                app.snippets.closed.insert(key.clone());
            }
            app.snippets.cursor = Some(key.clone());
            app.snippets.pending = Some(key);
        }
        Some(Action::Insert(entry)) => {
            app.snippets.selected = Some(snippet_key(&entry));
            begin_insert(app, ui.ctx(), entry);
        }
        None => {}
    }
}

/// What choosing a row does.
enum Action {
    Focus(String),
    Select(String, Option<Entry>),
    Toggle(String),
    Insert(Entry),
}

fn parent_of(rows: &[Row], at: usize) -> Option<usize> {
    let depth = rows.get(at)?.depth();
    (0..at).rev().find(|i| rows.get(*i).is_some_and(|r| r.depth() < depth))
}

/// The row that is the tree's one Tab stop: where the keyboard is, else the selected row, else
/// the first row.
fn stop_of(list: &[Row], cursor: Option<&str>, selected: Option<&str>) -> Option<usize> {
    let at = |k: Option<&str>| k.and_then(|k| list.iter().position(|r| r.key() == k));
    at(cursor).or_else(|| at(selected)).or_else(|| (!list.is_empty()).then_some(0))
}

/// The name of the one instance selected on the stage, when exactly one is named.
fn selected_instance(app: &App) -> Option<String> {
    let mut names: Vec<String> = app.s.selected_elements().into_iter().map(|(_, e)| e.name.clone()).filter(|n| !n.is_empty()).collect();
    names.dedup();
    (names.len() == 1).then(|| names.remove(0))
}

/// Inserts `entry` at the caret of the frame script, asking for an instance name first where
/// the snippet needs one.
fn begin_insert(app: &mut App, ctx: &egui::Context, entry: Entry) {
    if entry.needs_instance && app.snippets.instance.trim().is_empty()
        && let Some(name) = selected_instance(app)
    {
        app.snippets.instance = name;
    }
    if entry.needs_instance && app.snippets.instance.trim().is_empty() {
        app.snippets.asking = Some(entry.clone());
        let name = crate::i18n::t_dyn(entry.name.as_str()).into_owned();
        app.status_ok(tr!("“{name}” needs an instance name: type one, or select one named instance on the stage.", name = name.as_str()));
        return;
    }
    let Some(target) = crate::actions_panel::keyframe(app, &app.s.doc) else {
        app.status_err(tr!("Put the playhead on a keyframe with code first (F6 or F7 adds one)."));
        return;
    };
    let at = caret(app, ctx);
    let mut p = target.base.clone();
    p["snippet"] = json!(entry.id);
    p["at"] = json!(at);
    if entry.needs_instance {
        p["instance"] = json!(app.snippets.instance.trim());
    }
    let Some(v) = app.run("snippets.insert", p) else { return };
    app.snippets.asking = None;
    let name = crate::i18n::t_dyn(entry.name.as_str()).into_owned();
    if let (Some(editor), Some(at)) = (app.script_nav.editor, v["at"].as_u64())
        && let Some(mut st) = egui::text_edit::TextEditState::load(ctx, editor)
    {
        st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(usize::try_from(at).unwrap_or(usize::MAX)))));
        st.store(ctx, editor);
        ctx.memory_mut(|m| m.request_focus(editor));
    }
    app.status_ok(tr!("Inserted “{name}” into the script.", name = name.as_str()));
}

/// The caret's character index in the Actions panel's editor, or the end of the script when the
/// panel hasn't shown one.
fn caret(app: &App, ctx: &egui::Context) -> usize {
    app.script_nav
        .editor
        .and_then(|id| egui::text_edit::TextEditState::load(ctx, id))
        .and_then(|st| st.cursor.char_range())
        .map_or(usize::MAX, |r| r.primary.index.into())
}

fn delete(app: &mut App, name: &str) {
    app.snippets.confirm_delete = None;
    if let Some(v) = app.run("snippets.delete", json!({"name": name})) {
        app.snippets.selected = None;
        let gone = v["deleted"].as_str().unwrap_or(name);
        app.status_ok(tr!("Deleted the snippet “{name}”.", name = gone));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anicraft_engine::Session;
    use anicraft_engine::doc::sample;
    use anicraft_engine::snippets::SnippetLibrary;

    fn app_with(lib: SnippetLibrary) -> App {
        let ctx = egui::Context::default();
        let mut s = Session::new(sample::interactive());
        s.snippets = lib;
        App::with_context(&ctx, s, Some(std::path::PathBuf::from("unused.png")))
    }

    #[test]
    fn rows_show_languages_topics_and_snippets_and_fold() {
        let app = app_with(SnippetLibrary::default());
        let all = rows(&app);
        assert_eq!(all[0].depth(), 0, "a language first");
        assert!(matches!(&all[0], Row::Group { name, .. } if name.starts_with("ActionScript 3.0")));
        assert!(all.iter().any(|r| matches!(r, Row::Snippet { entry, .. } if entry.id == "stop")));
        let mut app = app;
        app.snippets.closed.insert(language_key("actionscript3"));
        assert_eq!(rows(&app).len(), 1, "a closed language hides its topics");
    }

    #[test]
    fn the_tree_tells_a_snippet_that_needs_an_instance_from_one_that_does_not() {
        let app = app_with(SnippetLibrary::default());
        let list = rows(&app);
        assert!(row_entry(&list, &snippet_key(&snippets::builtin("stop").unwrap())).is_some_and(|e| !e.needs_instance));
        assert!(row_entry(&list, &snippet_key(&snippets::builtin("toggle_visible").unwrap())).is_some_and(|e| e.needs_instance));
    }
}
