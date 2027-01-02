//! Building context menus
//!
//! For the design rules see §1a of `docs/ui-guidelines.md`. Start in the menu
//! that owns the target. Stage background and artwork live in `stage.rs`,
//! frames and layers in `timeline.rs` (both in this directory). Library uses
//! `background_menu` and `row_menu` in `src/library.rs`.
//!
//! Let the caller resolve the click and selection first. If a new condition
//! needs more information, gather it alongside the other facts about the
//! target (for example in `stage::Context::gather`). Keep hit testing and
//! selection changes out of the menu definition.
//!
//! Add `command(id)` in display order. The shared menu code supplies the
//! translated label, shortcut, checked state, availability and dispatch.
//! Use `.when(condition)` to hide an item or a whole category. For example,
//! this excerpt from the Stage artwork menu uses the selected group count
//! and whether the selection includes shapes.
//!
//! ```rust
//! menu.group([
//!     command("modify.group"),
//!     command("modify.ungroup").when(c.groups > 0),
//!     submenu(tr_noop!("Combine Objects"), [
//!         command("modify.union"),
//!         command("modify.intersect"),
//!     ]).when(shapes),
//! ]);
//! ```
//!
//! Each `menu.group` adds a section. Inside it, nest `group([...])` for an
//! inline section or `submenu(tr_noop!("…"), [...])` for a popup. Empty
//! categories disappear with their dividers. Disabled rows still count.
//! Use `restricted(id, allowed)` only when the context imposes an additional
//! restriction, as with Cut on the empty Stage. It cannot enable a command
//! that the shared menu code disabled.
//!
//! For a view action or a command needing target-specific arguments, add
//! a typed `action` or `toggle` and handle it in `show_with`. Use `toggle`
//! for a checkable row so its popup reserves space even when unchecked.
//! Reuse existing handlers and dispatch document edits through the registry.
//!
//! Test a context where the result changes, such as a symbol alone versus
//! a symbol mixed with raw artwork. For custom rows check keyboard activation
//! and the accessible name and state in the open popup.
use crate::app::App;
use crate::interface::EditorUi as _;
use std::convert::Infallible;

pub(crate) mod stage;
pub(crate) mod timeline;

pub(crate) fn open(response: &egui::Response, rows: impl FnOnce(&mut egui::Ui)) {
    response.context_menu(|ui| crate::interface::context_rows(ui, false, rows));
}

#[derive(Debug, PartialEq)]
pub(crate) enum Row<A = Infallible> {
    Command(&'static str),
    Disabled(&'static str),
    Submenu(&'static str, Menu<A>),
    Action(A),
    Toggle(A),
}

pub(crate) enum Entry<A> {
    Hidden,
    Item(Row<A>),
    Category(Presentation, Vec<Entry<A>>),
}

pub(crate) enum Presentation {
    Inline,
    Popup(&'static str),
}

fn command<A>(id: &'static str) -> Entry<A> {
    Entry::Item(Row::Command(id))
}

/// A contextual restriction can only narrow the command's shared availability.
fn restricted<A>(id: &'static str, allowed: bool) -> Entry<A> {
    if allowed { command(id) } else { Entry::Item(Row::Disabled(id)) }
}

fn group<A>(entries: impl IntoIterator<Item = Entry<A>>) -> Entry<A> {
    Entry::Category(Presentation::Inline, entries.into_iter().collect())
}

fn submenu<A>(name: &'static str, entries: impl IntoIterator<Item = Entry<A>>) -> Entry<A> {
    Entry::Category(Presentation::Popup(name), entries.into_iter().collect())
}

pub(crate) fn action<A>(value: A) -> Entry<A> {
    Entry::Item(Row::Action(value))
}

fn toggle<A>(value: A) -> Entry<A> {
    Entry::Item(Row::Toggle(value))
}

impl<A> Entry<A> {
    pub(crate) fn when(self, condition: bool) -> Self {
        if condition { self } else { Self::Hidden }
    }
}

#[derive(Debug, PartialEq)]
pub(crate) struct Menu<A = Infallible> {
    groups: Vec<Vec<Row<A>>>,
}

impl<A> Default for Menu<A> {
    fn default() -> Self {
        Self { groups: Vec::new() }
    }
}

impl Menu {
    fn show(self, app: &mut App, ui: &mut egui::Ui) {
        self.show_with(app, ui, |_, _, never| match never {});
    }
}

impl<A> Menu<A> {
    /// Adjacent items share a section. A nonempty inline category starts
    /// and ends a section, while a popup takes one row in the current section.
    pub(crate) fn group(&mut self, entries: impl IntoIterator<Item = Entry<A>>) {
        let mut rows = Vec::new();
        for entry in entries {
            match entry {
                Entry::Hidden => {}
                Entry::Item(row) => rows.push(row),
                Entry::Category(presentation, children) => {
                    let mut nested = Self::default();
                    nested.group(children);
                    if nested.groups.is_empty() {
                        continue;
                    }
                    match presentation {
                        Presentation::Inline => {
                            if !rows.is_empty() {
                                self.groups.push(std::mem::take(&mut rows));
                            }
                            self.groups.extend(nested.groups);
                        }
                        Presentation::Popup(label) => rows.push(Row::Submenu(label, nested)),
                    }
                }
            }
        }
        if !rows.is_empty() {
            self.groups.push(rows);
        }
    }

    pub(crate) fn show_with(self, app: &mut App, ui: &mut egui::Ui, mut draw: impl FnMut(&mut App, &mut egui::Ui, A)) {
        self.render(app, ui, &mut draw);
    }

    fn render(self, app: &mut App, ui: &mut egui::Ui, draw: &mut impl FnMut(&mut App, &mut egui::Ui, A)) {
        let has_toggle = self.groups.iter().flatten().any(|row| match row {
            Row::Command(id) | Row::Disabled(id) => crate::menus::checked(app, id).is_some(),
            Row::Toggle(_) => true,
            Row::Submenu(..) | Row::Action(_) => false,
        });
        if has_toggle {
            crate::interface::reserve_context_mark(ui);
        }
        for (index, rows) in self.groups.into_iter().enumerate() {
            if index > 0 {
                ui.rule();
            }
            for row in rows {
                match row {
                    Row::Command(id) => crate::menus::cmd_item(app, ui, id),
                    Row::Disabled(id) => {
                        ui.add_enabled_ui(false, |ui| crate::menus::cmd_item(app, ui, id));
                    }
                    Row::Submenu(name, nested) => {
                        ui.submenu(crate::i18n::t(name), |ui| {
                            crate::interface::context_rows(ui, false, |ui| nested.render(app, ui, draw));
                        });
                    }
                    Row::Action(value) | Row::Toggle(value) => draw(app, ui, value),
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Tween {
    Classic,
    Motion,
    Shape,
}

fn active_tween(app: &App) -> Option<Tween> {
    use anicraft_engine::doc::TweenKind;
    let key = app.s.active_layer()?.keyframe_at(app.s.frame)?;
    if key.motion.is_some() {
        Some(Tween::Motion)
    } else {
        key.tween.as_ref().map(|t| match t.kind {
            TweenKind::Classic => Tween::Classic,
            TweenKind::Shape => Tween::Shape,
        })
    }
}

fn tween_slot<A>(active: Option<Tween>, slot: Tween) -> Entry<A> {
    command(if active == Some(slot) {
        "timeline.remove_tween"
    } else {
        match slot {
            Tween::Classic => "timeline.create_tween",
            Tween::Motion => "timeline.create_motion_tween",
            Tween::Shape => "timeline.create_shape_tween",
        }
    })
}

/// A frame range may cover several kinds of tween. Only specialize the label
/// when the command is acting on the key under the playhead.
pub(crate) fn removal_label(app: &App) -> Option<&'static str> {
    if app.frame_sel.is_some_and(|s| s.anchor != s.head || s.head != (app.s.layer, app.s.frame)) {
        return None;
    }
    Some(match active_tween(app)? {
        Tween::Classic => tr!("Remove Classic Tween"),
        Tween::Motion => tr!("Remove Motion Tween"),
        Tween::Shape => tr!("Remove Shape Tween"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_visible_toggles_at_this_level_indent_commands() {
        let ctx = egui::Context::default();
        let mut app = App::with_context(&ctx, anicraft_engine::Session::default(), Some("unused.png".into()));
        let mut time = 0.0;
        let mut inset = |visible: bool, on: bool| {
            app.s.aids.rulers = on;
            let mut left = 0.0;
            let mut shapes = Vec::new();
            for _ in 0..4 {
                time += 0.1;
                crate::interface::before_input(&ctx, 1.0);
                let mut out = ctx.run_ui(egui::RawInput { time: Some(time), ..Default::default() }, |ui| {
                    let anchor = ui.button("Stage");
                    egui::Popup::menu(&anchor).open(true).show(|ui| {
                        crate::interface::context_rows(ui, false, |ui| {
                            left = ui.cursor().left();
                            let mut menu = Menu::default();
                            menu.group([
                                command("edit.copy"),
                                command("view.rulers").when(visible),
                                submenu("Grid", [command("view.grid_show")]),
                            ]);
                            menu.show(&mut app, ui);
                        });
                    });
                });
                out.textures_delta.clear();
                shapes = out.shapes.into_iter().map(|s| s.shape).collect();
            }
            while let Some(shape) = shapes.pop() {
                match shape {
                    egui::Shape::Vec(inner) => shapes.extend(inner),
                    egui::Shape::Text(t) if t.galley.text() == "Copy" => return t.pos.x + t.galley.rect.min.x - left,
                    _ => {}
                }
            }
            panic!("missing Copy label");
        };
        let plain = inset(false, false);
        let off = inset(true, false);
        let on = inset(true, true);
        assert!(plain < off, "compact {plain}, with toggle {off}");
        assert!((off - on).abs() < 0.5);
        assert!((plain - inset(false, true)).abs() < 0.5);
    }

    #[test]
    fn nested_categories_drop_empty_sections_and_keep_unavailable_children() {
        let mut menu = Menu::<()>::default();
        menu.group([
            command("edit.copy"),
            group([command("edit.cut").when(false)]),
            submenu("Empty", [group([command("edit.paste").when(false)])]),
            submenu("Tools", [
                group([command("modify.rotate_cw")]),
                group([command("modify.rotate_ccw")]).when(false),
                group([submenu("More", [restricted("modify.envelope", false)])]),
            ]),
        ]);
        let [rows] = menu.groups.as_slice() else { panic!("empty categories left dividers") };
        let [Row::Command("edit.copy"), Row::Submenu(_, tools)] = rows.as_slice() else { panic!("unexpected rows") };
        let [turns, extra] = tools.groups.as_slice() else { panic!("missing section boundary") };
        assert!(matches!(turns.as_slice(), [Row::Command("modify.rotate_cw")]));
        let [Row::Submenu(_, more)] = extra.as_slice() else { panic!("disabled submenu was lost") };
        assert!(matches!(more.groups[0].as_slice(), [Row::Disabled("modify.envelope")]));
    }
}
