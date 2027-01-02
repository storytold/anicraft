//! Stage layout follows the behaviour notes in #1031. Hit testing, selection
//! changes and specialized point and multi-frame menus precede this step.
use super::{Menu, Tween, action, active_tween, command, group, restricted, submenu, toggle, tween_slot};
use crate::app::App;
use anicraft_engine::doc::{ElementKind, Paint};

#[derive(Default)]
struct Context {
    total: usize,
    raw: usize,
    objects: usize,
    symbols: usize,
    groups: usize,
    bitmaps: usize,
    text: usize,
    exit_to_document: bool,
    tween: Option<Tween>,
}

impl Context {
    fn gather(app: &App) -> Self {
        let s = &app.s;
        let mut facts = Self { total: s.selection.len(), exit_to_document: !s.editing.is_empty(), ..Self::default() };
        for (layer, element) in s.selected_elements() {
            if layer == s.layer && anicraft_engine::editing::opens(&element) {
                facts.exit_to_document = false;
            }
            match &element.kind {
                ElementKind::Shape(shape) if matches!(shape.fill, Some(Paint::Bitmap { repeat: false, .. })) => facts.bitmaps += 1,
                ElementKind::Shape(shape) if shape.merge => facts.raw += 1,
                ElementKind::Shape(_) => facts.objects += 1,
                ElementKind::Group { .. } => facts.groups += 1,
                ElementKind::Symbol { .. } => facts.symbols += 1,
                ElementKind::Text(_) => facts.text += 1,
                ElementKind::Camera => {}
            }
        }
        facts.tween = active_tween(app);
        facts
    }
}

#[derive(Debug, PartialEq)]
enum StageAction {
    FreeTransform,
    AlignToStage,
}

pub(crate) fn show(app: &mut App, ui: &mut egui::Ui) {
    if app.s.selection.is_empty() {
        background().show(app, ui);
        return;
    }
    // Stage tweens target the active layer at the playhead. Keep the Timeline
    // range out of command labels, availability and dispatch while this menu runs.
    let restored_stagger = app.restored_stagger;
    let frame_selection = app.frame_sel.take();
    artwork(&Context::gather(app)).show_with(app, ui, |app, ui, item| {
        match item {
            StageAction::FreeTransform => {
                let tool = crate::app::Tool::Transform;
                let key = app.keymap.primary(crate::keymap::tool_id(tool)).unwrap_or("");
                if crate::menus::ui_item(ui, crate::i18n::t(tool.label()), key, None) {
                    app.keyboard_tool(ui.ctx(), tool);
                }
            }
            StageAction::AlignToStage => {
                let key = app.keymap.primary("view.align_to_stage").unwrap_or("");
                if crate::menus::ui_item(ui, tr!("Align to Stage"), key, Some(app.align_to_stage)) {
                    app.toggle_align_to_stage();
                }
            }
        }
    });
    // A history edit can retire a range recovered by Stagger Undo while it
    // is set aside. Leave any new selection made by the command intact.
    if app.frame_sel.is_none() && app.restored_stagger == restored_stagger {
        app.frame_sel = frame_selection;
    }
}

fn background() -> Menu {
    let mut menu = Menu::default();
    menu.group([
        restricted("edit.cut", false), restricted("edit.copy", false),
        command("edit.paste"), command("edit.paste_in_place"),
    ]);
    menu.group([command("edit.select_all"), restricted("edit.deselect", false)]);
    menu.group([
        command("view.rulers"),
        submenu(tr_noop!("Grid"), [command("view.grid_show"), command("view.grid_set")]),
        submenu(tr_noop!("Guides"), [
            group([command("view.guides_show"), command("view.guides_lock")]),
            group([command("view.guides_set"), command("view.guides_clear")]),
        ]),
        submenu(tr_noop!("Snapping"), [
            command("view.grid_snap"), command("view.guides_snap"), command("view.snap_pixels"), command("draw.snap_to_objects"),
        ]),
    ]);
    menu.group([command("doc.set_stage")]);
    menu
}

fn artwork(c: &Context) -> Menu<StageAction> {
    let mut menu = Menu::default();
    let supports_shape_and_classic = c.bitmaps + c.text < c.total;
    let shapes = c.raw + c.objects > 0;
    menu.group([
        tween_slot(c.tween, Tween::Classic).when(supports_shape_and_classic || c.tween == Some(Tween::Classic)),
        tween_slot(c.tween, Tween::Motion),
        tween_slot(c.tween, Tween::Shape).when(supports_shape_and_classic || c.tween == Some(Tween::Shape)),
    ]);
    menu.group([
        command("edit.cut"), command("edit.copy"), command("edit.paste"), command("edit.duplicate"), command("edit.delete"),
    ]);
    menu.group([command("edit.select_all"), command("edit.deselect")]);
    menu.group([
        submenu(tr_noop!("Transform"), [
            group([
                action(StageAction::FreeTransform),
                restricted("modify.distort", shapes),
                restricted("modify.envelope", shapes),
            ]),
            group([command("modify.rotate_cw"), command("modify.rotate_ccw")]),
            group([command("modify.flip_v"), command("modify.flip_h")]),
            group([command("modify.remove_transform")]),
        ]),
        submenu(tr_noop!("Arrange"), [
            command("arrange.bring_to_front"), command("arrange.bring_forward"),
            command("arrange.send_backward"), command("arrange.send_to_back"),
        ]),
        submenu(tr_noop!("Align"), [
            group([command("align.left"), command("align.hcenter"), command("align.right")]),
            group([command("align.top"), command("align.vcenter"), command("align.bottom")]),
            group([
                command("align.distribute_h"), command("align.distribute_v"), command("align.space_h"), command("align.space_v"),
                command("align.match_width"), command("align.match_height"), command("align.match_size"),
            ]),
            group([toggle(StageAction::AlignToStage)]),
        ]),
    ]);
    menu.group([
        command("modify.break_apart").when(c.raw < c.total),
        command("modify.break_apart_to_layers").when(c.symbols > 0 || c.objects > 0),
        command("modify.distribute_to_layers"),
        command("modify.distribute_to_keyframes"),
        command("modify.group"),
        command("modify.ungroup").when(c.groups > 0),
        submenu(tr_noop!("Combine Objects"), [
            command("modify.union"), command("modify.intersect"), command("modify.punch"), command("modify.crop"), command("modify.create_object"),
        ]).when(shapes),
    ]);
    menu.group([command("modify.trace_bitmap").when(c.bitmaps > 0)]);
    menu.group([
        command("symbol.edit").when(c.exit_to_document || (c.total == 1 && c.symbols + c.groups == 1)),
    ]);
    menu.group([command("modify.convert_to_symbol"), command("modify.convert_to_bitmap")]);
    menu
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context_menu::Row;

    #[test]
    fn menu_alignment_uses_the_same_target_as_the_panel() {
        use serde_json::json;
        let session = anicraft_engine::Session::new(anicraft_engine::doc::Document::default());
        let mut app = App::with_context(&egui::Context::default(), session, Some("unused.png".into()));
        for (x, y) in [(100, 100), (200, 200)] {
            app.run("draw.rect", json!({"x": x, "y": y, "w": 30, "h": 30, "fill": "#ff0000", "object": true})).unwrap();
        }
        app.run("edit.select_all", json!({})).unwrap();
        assert_eq!(app.s.selection.len(), 2);
        let left_edges = |app: &App| app.s.selected_elements().iter().map(|(_, e)| app.s.element_bounds(e.id).min.x).collect::<Vec<_>>();
        app.invoke("align.left");
        let selection = left_edges(&app);
        assert!((selection[0] - selection[1]).abs() < 1e-4);
        app.toggle_align_to_stage();
        app.invoke("align.left");
        let stage = left_edges(&app);
        assert!((stage[0] - stage[1]).abs() < 1e-4);
        assert!(stage[0] < selection[0]);
    }

    #[test]
    fn stage_removes_the_artwork_tween_despite_a_frame_selection_elsewhere() {
        use egui::{Event, Modifiers, PointerButton};
        use serde_json::json;
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_context(&ctx, anicraft_engine::Session::default(), Some("unused.png".into()));
        let plain = app.s.layer;
        app.run("layer.new", json!({})).unwrap();
        app.run("draw.rect", json!({"x": 10, "y": 10, "w": 30, "h": 30, "object": true})).unwrap();
        app.run("timeline.insert_keyframe", json!({"frame": 10})).unwrap();
        app.s.set_frame(0);
        app.run("timeline.create_tween", json!({})).unwrap();
        app.run("edit.select_all", json!({})).unwrap();
        app.frame_sel = Some(crate::timeline::FrameSel::cell(plain, 0));

        let pass = |app: &mut App, events| {
            let input = egui::RawInput { events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| show(app, ui));
            out.textures_delta.clear();
            out.platform_output.accesskit_update.unwrap()
        };
        let tree = pass(&mut app, vec![]);
        let (_, remove) = tree.nodes.iter().find(|(_, n)| n.label() == Some("Remove Classic Tween")).expect("artwork tween");
        let bounds = remove.bounds().unwrap();
        let pos = egui::pos2((bounds.x0 + bounds.x1) as f32, (bounds.y0 + bounds.y1) as f32) * 0.5 / ctx.pixels_per_point();
        let click = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        pass(&mut app, vec![Event::PointerMoved(pos)]);
        pass(&mut app, vec![click(true)]);
        pass(&mut app, vec![click(false)]);
        assert!(active_tween(&app).is_none());
        assert_eq!(app.frame_sel.unwrap().head, (plain, 0));
    }

    fn commands(c: &Context) -> Vec<&'static str> {
        artwork(c).groups.into_iter().flatten().filter_map(|row| match row {
            Row::Command(id) | Row::Disabled(id) => Some(id),
            Row::Submenu(..) | Row::Action(_) | Row::Toggle(_) => None,
        }).collect()
    }

    #[test]
    fn tiled_bitmap_fill_keeps_the_drawn_shape_menu() {
        use serde_json::json;
        let mut app = App::with_context(&egui::Context::default(), anicraft_engine::Session::default(), Some("unused.png".into()));
        let draw = |app: &mut App| {
            app.run("draw.rect", json!({"x": 10, "y": 10, "w": 20, "h": 20, "object": true, "fill": "#ff0000"})).unwrap();
            app.run("edit.select_all", json!({})).unwrap();
        };
        draw(&mut app);
        let bitmap = app.run("modify.convert_to_bitmap", json!({})).unwrap();
        assert!(commands(&Context::gather(&app)).contains(&"modify.trace_bitmap"));

        app.run("edit.delete", json!({})).unwrap();
        draw(&mut app);
        let solid = artwork(&Context::gather(&app));
        let fill = app.run("paint.set_fill", json!({"type": "bitmap", "bitmap": bitmap["bitmap"]})).unwrap();
        assert!(fill["changed"].as_u64().unwrap() > 0);
        assert_eq!(artwork(&Context::gather(&app)), solid);
    }

    #[test]
    fn mixing_raw_art_with_a_symbol_keeps_layer_actions_but_drops_single_instance_editing() {
        use serde_json::json;
        let session = anicraft_engine::Session::new(anicraft_engine::doc::Document::default());
        let mut app = App::with_context(&egui::Context::default(), session, Some("unused.png".into()));
        let rows = |app: &App| commands(&Context::gather(app));
        let draw = |app: &mut App, x| {
            app.run("draw.rect", json!({"x": x, "y": 30, "w": 20, "h": 20, "fill": "#ff0000", "object": false})).unwrap();
            app.run("edit.select_all", json!({})).unwrap();
        };
        draw(&mut app, 30);
        let raw = rows(&app);
        assert!(!raw.contains(&"modify.break_apart_to_layers"));
        assert!(!raw.contains(&"modify.break_apart"));
        app.run("modify.convert_to_symbol", json!({"name": "Tile"})).unwrap();
        assert!(rows(&app).contains(&"symbol.edit"));
        draw(&mut app, 90);
        let mixed = rows(&app);
        assert!(!mixed.contains(&"symbol.edit"));
        assert!(mixed.contains(&"modify.break_apart_to_layers"));
    }

    #[test]
    fn removing_a_tween_takes_the_matching_creation_slot() {
        let mut c = Context { total: 1, raw: 1, ..Context::default() };
        let ordinary = commands(&c);
        for (kind, create) in [
            (Tween::Classic, "timeline.create_tween"),
            (Tween::Motion, "timeline.create_motion_tween"),
            (Tween::Shape, "timeline.create_shape_tween"),
        ] {
            c.tween = Some(kind);
            let active = commands(&c);
            assert!(!active.contains(&create));
            let slot = ordinary.iter().position(|id| *id == create).expect("creation offered before tweening");
            assert_eq!(active.iter().position(|id| *id == "timeline.remove_tween"), Some(slot));
        }
    }
}
