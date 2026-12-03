//! The script navigator (#719): a tree beside the script editor in the Actions panel that lists
//! every keyframe holding something to run (a script, a no-code action list or a plug-in entry),
//! grouped by scene (in scene order) and then by symbol, so the scripts of a document are one
//! click away instead of three pickers deep.
//!
//! The tree is read from the document each frame, so rows appear, rename and go as scripts are
//! typed or cleared and as layers, labels and scenes change. Choosing a row is `find.goto`
//! (opens the scene, or the symbol, and picks the layer and frame), the same command a script
//! listing from the CLI or MCP uses (`script.list` names where each script is). The highlighted
//! row follows what the Actions panel shows, so it follows the timeline too.
//!
//! The rows are a tree for the keyboard: Tab enters it on one row, Up and Down move through the
//! visible rows, Left and Right close and open groups (or go to the parent or first child), Enter
//! or Space opens a group or shows a script and moves into the editor. Alt+F9 moves focus
//! between the tree and the editor either way, so neither traps it. (Home and End stay the
//! timeline's first-frame and last-frame keys, which an app shortcut takes before the tree.)

use crate::app::App;
use crate::icons::{self, Icon};
use crate::theme::{T, TARGET, Type, color, font, text};
use crate::actions_panel::Holds;
use anicraft_engine::doc::actions::FrameScript;
use anicraft_engine::doc::{Document, Keyframe, LayerId, SymbolId, Timeline};
use egui::{Id, Key, Modifiers, Role, Sense, Stroke, StrokeKind, WidgetInfo, pos2, vec2};
use serde_json::json;
use std::collections::HashSet;

/// The timeline a script is on: a scene's (by its place in the movie) or a symbol's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Owner {
    Scene(usize),
    Symbol(SymbolId),
}

/// A group row: one scene, the "Symbols" heading, or one symbol under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GroupKey {
    Scene(usize),
    Symbols,
    Symbol(SymbolId),
}

/// A keyframe that holds something to run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Script {
    /// A script, an action list or a plug-in entry.
    pub holds: Holds,
    pub owner: Owner,
    pub layer: LayerId,
    pub layer_name: String,
    /// The keyframe's first frame (0-based).
    pub frame: u32,
    pub label: String,
}

/// What names a row, across frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RowKey {
    Group(GroupKey),
    Script(Owner, LayerId, u32),
}

/// One visible row, top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Group { key: GroupKey, depth: usize, name: String, count: usize, open: bool },
    Script { depth: usize, script: Script },
}

impl Row {
    pub fn key(&self) -> RowKey {
        match self {
            Row::Group { key, .. } => RowKey::Group(*key),
            Row::Script { script, .. } => RowKey::Script(script.owner, script.layer, script.frame),
        }
    }

    fn depth(&self) -> usize {
        match self {
            Row::Group { depth, .. } | Row::Script { depth, .. } => *depth,
        }
    }
}

/// Which groups are closed, and where the keyboard is (view state, kept per document).
#[derive(Default)]
pub struct View {
    closed: HashSet<GroupKey>,
    /// The row the keyboard is on while the tree has focus (the one Tab stop is there).
    cursor: Option<RowKey>,
    /// A row the keyboard is on its way to: scrolled into view first, since a row outside the
    /// list's window can't take focus, then focused.
    pending: Option<RowKey>,
    /// The script row the panel showed last frame, to scroll to it when it moves.
    shown: Option<RowKey>,
    /// Alt+F9 was pressed with the keyboard in the tree: the app takes keys first, so it is
    /// seen there and acted on when the tree is drawn.
    hop: bool,
    /// The editor's id as the panel last drew it: where Enter and Alt+F9 move focus.
    pub editor: Option<Id>,
    /// The selection the editor last drew, `(anchor, primary)` in characters. Shortcuts and
    /// the Edit menu run before the editor is drawn, so they use this.
    pub caret: Option<(usize, usize)>,
    /// A selection a command asked for, applied the next time the editor is drawn.
    pub pending_caret: Option<(usize, usize)>,
}

/// What a keyframe holds that is worth a row: script text a person wrote, a list with an action
/// in it, or a plug-in entry. A keyframe with none of them has no row.
fn held(k: &Keyframe) -> Option<Holds> {
    match k.script.as_ref()? {
        FrameScript::Source(s) => (!s.text.trim().is_empty()).then_some(Holds::Script),
        FrameScript::Actions(list) => (!list.is_empty()).then_some(Holds::Actions),
        FrameScript::Plugin(_) => Some(Holds::Plugin),
    }
}

/// The scripts of one timeline: layers top of the stack first, then frames ascending.
fn scripts_of(tl: &Timeline, owner: Owner) -> Vec<Script> {
    let mut out = Vec::new();
    for l in &tl.layers {
        let mut frames: Vec<(u32, &str, Holds)> = l.keyframes.iter().filter_map(|k| Some((k.start, k.label.as_str(), held(k)?))).collect();
        frames.sort_by_key(|(f, ..)| *f);
        out.extend(frames.into_iter().map(|(frame, label, holds)| Script { holds, owner, layer: l.id, layer_name: l.name.clone(), frame, label: label.to_string() }));
    }
    out
}

/// Every keyframe of the document that holds something to run: each scene's in scene order, then each symbol's in the Library's
/// order, whether or not the symbol is placed on a stage. Groups with no script are left out.
pub fn groups(doc: &Document) -> Vec<(GroupKey, String, Vec<Script>)> {
    let mut out: Vec<(GroupKey, String, Vec<Script>)> = Vec::new();
    for (i, sc) in doc.scenes.iter().enumerate() {
        let list = scripts_of(&sc.timeline, Owner::Scene(i));
        if !list.is_empty() {
            out.push((GroupKey::Scene(i), sc.name.clone(), list));
        }
    }
    for sym in &doc.library {
        let list = scripts_of(&sym.timeline, Owner::Symbol(sym.id));
        if !list.is_empty() {
            out.push((GroupKey::Symbol(sym.id), sym.name.clone(), list));
        }
    }
    out
}

/// The visible rows: scenes with their scripts, then a "Symbols" group holding each symbol that
/// has any, a group's scripts only while it is open.
pub fn rows(doc: &Document, closed: &HashSet<GroupKey>) -> Vec<Row> {
    let mut out = Vec::new();
    let all = groups(doc);
    let symbols: usize = all.iter().filter(|(k, _, _)| matches!(k, GroupKey::Symbol(_))).map(|(_, _, s)| s.len()).sum();
    let mut put_symbols = true;
    for (key, name, list) in all {
        if matches!(key, GroupKey::Symbol(_)) {
            if put_symbols {
                put_symbols = false;
                let open = !closed.contains(&GroupKey::Symbols);
                out.push(Row::Group { key: GroupKey::Symbols, depth: 0, name: tr!("Symbols").to_string(), count: symbols, open });
            }
            if closed.contains(&GroupKey::Symbols) {
                continue;
            }
        }
        let (depth, open) = (usize::from(matches!(key, GroupKey::Symbol(_))), !closed.contains(&key));
        out.push(Row::Group { key, depth, name, count: list.len(), open });
        if open {
            out.extend(list.into_iter().map(|script| Row::Script { depth: depth + 1, script }));
        }
    }
    out
}

/// The group a row sits in, if any (the group row of the symbol, or the Symbols heading).
fn parent_of(rows: &[Row], at: usize) -> Option<usize> {
    let depth = rows.get(at)?.depth();
    (0..at).rev().find(|i| rows.get(*i).is_some_and(|r| r.depth() < depth))
}

/// The keyframe the Actions panel shows, as a script row would name it: the timeline being
/// edited, the active layer and the keyframe the playhead is in.
pub fn shown(app: &App) -> Option<RowKey> {
    let owner = match app.s.editing.as_slice() {
        [] => Owner::Scene(app.s.scene),
        [.., last] => Owner::Symbol(last.symbol()?),
    };
    let k = app.s.timeline().layer(app.s.layer)?.keyframe_at(app.s.frame)?;
    Some(RowKey::Script(owner, app.s.layer, k.start))
}

/// What a script row says: layer, frame and the label if there is one, then what the keyframe
/// holds when it is not code. Its name for assistive technology is the same text.
fn script_text(s: &Script) -> String {
    let at = if s.label.is_empty() {
        tr!("{layer} · frame {frame}", layer = s.layer_name.as_str(), frame = s.frame + 1)
    } else {
        tr!("{layer} · frame {frame} · “{label}”", layer = s.layer_name.as_str(), frame = s.frame + 1, label = s.label.as_str())
    };
    match s.holds {
        Holds::Script => at,
        Holds::Actions => tr!("{row} · action list", row = at.as_str()),
        Holds::Plugin => tr!("{row} · plug-in", row = at.as_str()),
    }
}

fn group_text(name: &str, count: usize) -> String {
    trn!("{name} · {n} script", "{name} · {n} scripts", count, name = name)
}

/// What a row does when chosen.
enum Act {
    Toggle(GroupKey),
    /// Show a row's keyframe; true when the keyboard asked, so the editor takes the focus.
    Show(Script, bool),
    Focus(RowKey),
}

/// Draws the tree in `ui`, `height` tall at most.
pub fn show(app: &mut App, ui: &mut egui::Ui, height: f32) {
    // A script row the panel moved to by other means (the timeline, a picker) opens the groups
    // above it, so the highlight is on screen.
    let here = shown(app);
    if here != app.script_nav.shown
        && let Some(RowKey::Script(owner, ..)) = here
    {
        let group = match owner {
            Owner::Scene(i) => GroupKey::Scene(i),
            Owner::Symbol(id) => GroupKey::Symbol(id),
        };
        app.script_nav.closed.remove(&group);
        if matches!(group, GroupKey::Symbol(_)) {
            app.script_nav.closed.remove(&GroupKey::Symbols);
        }
    }
    let list = rows(&app.s.doc, &app.script_nav.closed);
    let ctx = ui.ctx().clone();
    let tree_id = ui.make_persistent_id("script_nav");
    let id_of = |k: RowKey| tree_id.with(k);
    let focused = list.iter().position(|r| ctx.memory(|m| m.has_focus(id_of(r.key()))));
    if focused.is_none() && app.script_nav.pending.is_none() {
        app.script_nav.cursor = None;
    }
    // Alt+F9: between the tree and the editor, so the keyboard is never stuck in either.
    let hop = std::mem::take(&mut app.script_nav.hop);
    if hop || ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::F9)) {
        if focused.is_some() {
            if let Some(id) = app.script_nav.editor {
                ctx.memory_mut(|m| m.request_focus(id));
            }
        } else if let Some(at) = stop_of(&list, app.script_nav.cursor, here) {
            let key = list[at].key();
            app.script_nav.cursor = Some(key);
            app.script_nav.pending = Some(key);
        }
    }
    let stop = stop_of(&list, app.script_nav.cursor, here);
    let pending = app.script_nav.pending;
    let mut arrived = false;
    let mut act: Option<Act> = None;
    let scroll_to_shown = here != app.script_nav.shown;
    app.script_nav.shown = here;

    ui.scope_builder(egui::UiBuilder::new().id_salt("script_nav_tree").sense(Sense::hover()), |ui| {
        ctx.accesskit_node_builder(ui.unique_id(), |n| {
            n.set_role(egui::accesskit::Role::Tree);
            n.set_label(tr!("Scripts in this document"));
        });
        if list.is_empty() {
            ui.label(text(Type::Caption, tr!("Nothing to list yet. A keyframe with a script, an action list or a plug-in entry is listed here.")));
            return;
        }
        egui::ScrollArea::vertical().id_salt("script_nav_rows").max_height(height).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, row) in list.iter().enumerate() {
                let key = row.key();
                let id = id_of(key);
                // One Tab stop in the tree; the arrows move between rows.
                let sense = if Some(i) == stop { Sense::click() } else { Sense::click() - Sense::FOCUSABLE };
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), TARGET), Sense::hover());
                let resp = ui.interact(rect, id, sense);
                let current = Some(key) == here;
                let p = ui.painter();
                if current || resp.hovered() {
                    p.rect_filled(rect, T.rc(), if current { T.accent_dim } else { T.hover });
                }
                if current {
                    crate::theme::accent_bar(p, egui::Rect::from_min_size(rect.left_top(), vec2(3.0, rect.height())));
                }
                let indent = 8.0 + row.depth().min(8) as f32 * 14.0;
                let name = match row {
                    Row::Group { name, count, .. } => group_text(name, *count),
                    Row::Script { script, .. } => script_text(script),
                };
                if ui.is_rect_visible(rect) {
                    let clip = rect.intersect(ui.clip_rect());
                    let x = rect.left() + indent + if matches!(row, Row::Group { .. }) { 18.0 } else { 6.0 };
                    match row {
                        Row::Group { open, .. } => {
                            let chevron = egui::Rect::from_center_size(pos2(rect.left() + indent + 6.0, rect.center().y), vec2(12.0, 12.0));
                            icons::paint(p, chevron, if *open { Icon::ChevronDown } else { Icon::ChevronRight }, T.icon);
                            let galley = ui.painter().layout_no_wrap(name.clone(), font(Type::Body), color(Type::Body));
                            let at = pos2(x, rect.center().y - galley.rect.height() / 2.0);
                            ui.painter().with_clip_rect(clip).galley(at, galley, color(Type::Body));
                        }
                        Row::Script { script, .. } => {
                            // Reserve space for the frame suffix so long layer names never hide which frame a script lives on.
                            let (layer, rest) = if name.starts_with(script.layer_name.as_str()) { name.split_at(script.layer_name.len()) } else { (name.as_str(), "") };
                            let rest_galley = ui.painter().layout_no_wrap(rest.to_string(), font(Type::Label), color(Type::Label));
                            let pad_right = 6.0;
                            let avail = (rect.right() - pad_right - x).max(0.0);
                            let layer_galley = ui.painter().layout_no_wrap(layer.to_string(), font(Type::Body), color(Type::Body));
                            let total = layer_galley.rect.width() + rest_galley.rect.width();
                            if total <= avail || rest.is_empty() {
                                let at_layer = pos2(x, rect.center().y - layer_galley.rect.height() / 2.0);
                                let at_rest = pos2(x + layer_galley.rect.width(), rect.center().y - rest_galley.rect.height() / 2.0);
                                let painter = ui.painter().with_clip_rect(clip);
                                painter.galley(at_layer, layer_galley, color(Type::Body));
                                painter.galley(at_rest, rest_galley, color(Type::Label));
                            } else {
                                let rest_w = rest_galley.rect.width().min(avail);
                                let rest_x = (rect.right() - pad_right - rest_w).max(x);
                                let layer_clip = egui::Rect::from_min_max(rect.min, pos2(rest_x, rect.max.y)).intersect(clip);
                                let at_layer = pos2(x, rect.center().y - layer_galley.rect.height() / 2.0);
                                ui.painter().with_clip_rect(layer_clip).galley(at_layer, layer_galley, color(Type::Body));
                                let at_rest = pos2(rest_x, rect.center().y - rest_galley.rect.height() / 2.0);
                                ui.painter().with_clip_rect(clip).galley(at_rest, rest_galley, color(Type::Label));
                            }
                        }
                    }
                }
                let resp = resp.on_hover_text(&name);
                resp.widget_info(|| WidgetInfo::labeled(Role::TreeItem, true, &name));
                let (depth, open) = match row {
                    Row::Group { depth, open, .. } => (*depth, Some(*open)),
                    Row::Script { depth, .. } => (*depth, None),
                };
                ctx.accesskit_node_builder(id, |n| {
                    n.set_level(depth + 1);
                    n.set_selected(current);
                    if let Some(o) = open {
                        n.set_expanded(o);
                    }
                    n.set_position_in_set(i + 1);
                    n.set_size_of_set(list.len());
                });
                if resp.has_focus() {
                    ui.painter().rect_stroke(rect.shrink(1.0), T.rc(), Stroke::new(2.0, T.accent), StrokeKind::Inside);
                }
                if resp.gained_focus() || (current && scroll_to_shown) {
                    resp.scroll_to_me(None);
                }
                if pending == Some(key) {
                    // In the window of the list the row takes the focus; outside it, scroll first.
                    resp.scroll_to_me(None);
                    if ui.clip_rect().intersects(rect) {
                        ctx.memory_mut(|m| m.request_focus(id));
                        arrived = true;
                    }
                }
                let choose = |keyboard: bool| match row {
                    Row::Group { key, .. } => Act::Toggle(*key),
                    Row::Script { script, .. } => Act::Show(script.clone(), keyboard),
                };
                if resp.clicked() {
                    act = Some(choose(false));
                }
                if resp.has_focus() {
                    ctx.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
                    let pressed = |k: Key| ctx.input_mut(|inp| inp.consume_key(Modifiers::NONE, k));
                    let target = |at: Option<usize>| at.and_then(|j| list.get(j)).map(|r| Act::Focus(r.key()));
                    if pressed(Key::ArrowDown) {
                        act = target((i + 1 < list.len()).then_some(i + 1));
                    } else if pressed(Key::ArrowUp) {
                        act = target(i.checked_sub(1));
                    } else if pressed(Key::ArrowRight) {
                        match row {
                            Row::Group { key, open: false, .. } => act = Some(Act::Toggle(*key)),
                            Row::Group { open: true, .. } => act = target((i + 1 < list.len()).then_some(i + 1)),
                            Row::Script { .. } => {}
                        }
                    } else if pressed(Key::ArrowLeft) {
                        match row {
                            Row::Group { key, open: true, .. } => act = Some(Act::Toggle(*key)),
                            _ => act = target(parent_of(&list, i)),
                        }
                    } else if pressed(Key::Enter) || pressed(Key::Space) {
                        act = Some(choose(true));
                    }
                }
            }
        });
    });

    if arrived || pending.is_some_and(|p| !list.iter().any(|r| r.key() == p)) {
        app.script_nav.pending = None;
    } else if pending.is_some() {
        ctx.request_repaint();
    }
    match act {
        Some(Act::Focus(key)) => {
            app.script_nav.cursor = Some(key);
            app.script_nav.pending = Some(key);
        }
        Some(Act::Toggle(key)) => {
            if !app.script_nav.closed.remove(&key) {
                app.script_nav.closed.insert(key);
            }
            app.script_nav.cursor = Some(RowKey::Group(key));
            app.script_nav.pending = Some(RowKey::Group(key));
        }
        Some(Act::Show(script, keyboard)) => {
            let key = RowKey::Script(script.owner, script.layer, script.frame);
            app.script_nav.cursor = Some(key);
            go(app, &script);
            // From the keyboard the editor takes the focus, as the script is what was asked for.
            // (An action list or a plug-in entry has no code editor to move into.)
            match app.script_nav.editor.filter(|_| keyboard && script.holds == Holds::Script) {
                Some(editor) => ctx.memory_mut(|m| m.request_focus(editor)),
                None => app.script_nav.pending = Some(key),
            }
        }
        None => {}
    }
}

/// Before the app's own shortcuts, which would take Alt+F9 for F9 (the Actions panel): with the
/// keyboard in the tree the key is the hop to the editor.
pub fn consume_keys(app: &mut App, ctx: &egui::Context) {
    if app.script_nav.cursor.is_some() && ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::F9)) {
        app.script_nav.hop = true;
    }
}

/// The row that is the tree's one Tab stop: where the keyboard is, else the highlighted script,
/// else the first row.
fn stop_of(list: &[Row], cursor: Option<RowKey>, here: Option<RowKey>) -> Option<usize> {
    let at = |k: Option<RowKey>| k.and_then(|k| list.iter().position(|r| r.key() == k));
    at(cursor).or_else(|| at(here)).or_else(|| (!list.is_empty()).then_some(0))
}

/// Shows `script`: opens its scene or enters its symbol, moves the playhead, picks the layer
/// and selects the frame, and the panel shows what it holds (`find.goto`).
pub fn go(app: &mut App, script: &Script) {
    app.playing = false;
    let mut p = json!({"layer": script.layer.0, "frame": script.frame});
    match script.owner {
        Owner::Scene(i) => p["scene"] = json!(i),
        Owner::Symbol(id) => p["symbol"] = json!(id.0),
    }
    if app.run("find.goto", p).is_some() {
        app.frame_sel = Some(crate::timeline::FrameSel::cell(script.layer, script.frame));
        let row = tr!("{layer} · frame {frame}", layer = script.layer_name.as_str(), frame = script.frame + 1);
        app.status_ok(tr!("Showing the script on {row}", row = row));
    }
}
