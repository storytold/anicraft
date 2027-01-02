//! Timeline context menus (#1031). The timeline resolves the click and keeps
//! any range containing it before asking for these menus.
use super::{Menu, Tween, action, active_tween, command, submenu, toggle, tween_slot};
use crate::app::App;
use crate::interface::EditorUi as _;
use crate::{menus, timeline};
use anicraft_engine::doc::{Layer, LayerKind};
use serde_json::json;

#[derive(Clone, Copy, Debug, PartialEq)]
enum FrameAction {
    SelectAll,
    Actions,
    Envelope,
    Ease,
    Editor,
    Split(bool),
    Join(Option<u32>),
}

fn frame_menu(app: &App) -> Menu<FrameAction> {
    use FrameAction::*;
    let tween = active_tween(app);
    let motion = tween == Some(Tween::Motion);
    let sound = app.s.active_layer().and_then(|layer| layer.keyframe_at(app.s.frame)).is_some_and(|k| k.sound.is_some());
    // A selected range can contain a tween away from the playhead (#985).
    let other_tween = tween.is_none() && app.frame_sel.is_some_and(|sel| sel.has_tweens(&app.s.timeline().layers));
    let mut menu = Menu::default();
    menu.group([
        tween_slot(tween, Tween::Classic),
        tween_slot(tween, Tween::Motion),
        tween_slot(tween, Tween::Shape).when(!motion),
        command("timeline.remove_tween").when(other_tween),
        command("timeline.convert_to_frame_by_frame"),
    ]);
    menu.group([command("timeline.insert_frame"), command("timeline.remove_frame")]);
    menu.group([command("timeline.insert_keyframe"), command("timeline.insert_blank_keyframe"), command("timeline.clear_keyframe")]);
    menu.group([command("timeline.cut_frames"), command("timeline.copy_frames"), command("timeline.paste_frames"), action(SelectAll)]);
    menu.group([command("timeline.reverse_frames"), command(crate::stagger_ui::COMMAND)]);
    menu.group([command("sound.split").when(sound), action(Envelope).when(sound)]);
    if motion {
        let (split, join) = timeline::motion_cuts(app);
        menu.group([action(Editor), action(Split(split)), action(Join(join))]);
    } else if tween.is_some() {
        menu.group([action(Ease), command("ease.copy"), command("ease.paste")]);
    }
    menu.group([action(Actions).when(!motion)]);
    menu
}

pub(crate) fn frames(app: &mut App, ui: &mut egui::Ui) {
    use FrameAction::*;
    frame_menu(app).show_with(app, ui, |app, ui, item| {
        let (label, key, enabled) = match item {
            SelectAll => (tr!("Select All Frames"), app.keymap.primary("view.select_all_frames"), true),
            Actions => (tr!("Actions"), app.keymap.primary("view.actions"), true),
            Envelope => (tr!("Edit Envelope…"), None, true),
            Ease => (tr!("Edit Ease…"), None, true),
            Editor => (tr!("Motion Editor"), None, true),
            Split(can_split) => (tr!("Split Motion"), None, can_split),
            Join(to) => (tr!("Join Motion"), None, to.is_some()),
        };
        if ui.add_enabled_ui(enabled, |ui| menus::ui_item(ui, label, key.unwrap_or(""), None)).inner {
            match item {
                SelectAll => app.select_all_frames(),
                Actions => {
                    app.actions.symbol = None;
                    crate::actions_panel::open(app, crate::actions_panel::Tab::Frame);
                }
                Envelope => crate::envelope::open(app),
                Ease => crate::ease_editor::open_here(app),
                Editor => app.show_panel(crate::dock::Panel::MotionEditor),
                Split(_) => timeline::split_motion(app),
                Join(to) => timeline::join_motion(app, to),
            }
        }
    });
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum LayerAction {
    Opacity(u32),
    Height(u8),
    Parent,
    Guide,
    Guided,
    Mask,
    Masked,
    Properties,
    Preview,
    RemoveCamera,
}

fn layer_menu(layer: &Layer, masked: bool, guided: bool) -> Menu<LayerAction> {
    use LayerAction::*;
    let folder = layer.kind == LayerKind::Folder;
    let camera = layer.kind == LayerKind::Camera;
    let mut menu = Menu::default();
    if camera {
        menu.group([action(Preview), action(RemoveCamera)]);
    } else {
        menu.group([command("layer.new"), command("layer.delete")]);
        menu.group([command("modify.layers_to_symbol")]);
        if !folder {
            menu.group([
                toggle(Guide), toggle(Guided),
                command("layer.add_motion_guide").when(layer.kind == LayerKind::Normal && !masked && !guided),
            ]);
            menu.group([toggle(Mask), toggle(Masked)]);
        }
        menu.group([command("layer.new_folder")]);
        menu.group([
            action(Parent).when(layer.can_follow()),
            submenu(tr_noop!("Opacity"), [100, 75, 50, 25, 0].map(|percent| toggle(Opacity(percent)))),
            submenu(tr_noop!("Layer Height"), (1..=anicraft_engine::doc::MAX_LAYER_HEIGHT).map(|rows| toggle(Height(rows)))),
        ]);
    }
    menu.group([action(Properties)]);
    menu
}

pub(crate) fn layer(app: &mut App, ui: &mut egui::Ui, layer: &Layer, index: usize, masked: bool, guided: bool) {
    use LayerAction::*;
    layer_menu(layer, masked, guided).show_with(app, ui, |app, ui, item| {
        let id = layer.id.0;
        match item {
            Opacity(percent) => {
                let current = (layer.shown_opacity() * 100.0).round() as u32;
                if menus::check_item(ui, &format!("{percent} %"), current == percent, true) {
                    app.run("layer.set_opacity", json!({"layer": id, "opacity": percent}));
                }
            }
            Height(rows) => {
                let percent = u32::from(rows) * 100;
                if menus::check_item(ui, &format!("{percent} %"), layer.height() == rows, true) {
                    app.run("layer.set_height", json!({"layer": id, "height": percent}));
                }
            }
            Parent => {
                ui.submenu(tr!("Parent"), |ui| crate::parenting::menu(app, ui, layer.id));
            }
            Guide => {
                let on = layer.kind == LayerKind::Guide;
                let enabled = (on || layer.kind == LayerKind::Normal) && !masked && !guided;
                if menus::check_item(ui, tr!("Guide"), on, enabled) {
                    let ty = if on { "normal" } else { "guide" };
                    app.run("layer.set_type", json!({"layer": id, "type": ty}));
                }
            }
            Guided | Masked => {
                let tl = app.s.timeline();
                let (label, on, parent, kind) = if item == Guided {
                    (tr!("Guided"), guided, tl.guide_above(index).is_some(), "guided")
                } else {
                    (tr!("Masked"), masked, tl.mask_above(index).is_some(), "masked")
                };
                if menus::check_item(ui, label, on, on || (layer.kind == LayerKind::Normal && parent)) {
                    let ty = if on { "normal" } else { kind };
                    app.run("layer.set_type", json!({"layer": id, "type": ty}));
                }
            }
            Mask => {
                if menus::check_item(ui, tr!("Mask"), layer.kind == LayerKind::Mask, true) {
                    app.request("layer.toggle_mask", json!({"layer": id}));
                }
            }
            Properties => {
                if ui.action(tr!("Properties…")).clicked() {
                    crate::layer_props::open(app, Some(layer.id));
                    ui.close();
                }
            }
            Preview => {
                if ui.action(tr!("Preview Through Camera")).clicked() {
                    app.toggle_camera_preview();
                    ui.close();
                }
            }
            RemoveCamera => {
                if ui.action(tr!("Remove Camera")).clicked() {
                    app.request("camera.remove", json!({}));
                    ui.close();
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context_menu::Row;
    use anicraft_engine::doc::LayerId;

    #[test]
    fn paste_ease_stays_visible_on_a_tween_and_enables_after_copy() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_context(&ctx, anicraft_engine::Session::default(), Some("unused.png".into()));
        app.run("timeline.insert_keyframe", json!({"frame": 10})).unwrap();
        app.run("timeline.create_tween", json!({"frame": 0})).unwrap();
        app.s.set_frame(0);
        let disabled = |app: &mut App| {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let anchor = ui.button("Frame");
                egui::Popup::menu(&anchor).open(true).show(|ui| frames(app, ui));
            });
            out.textures_delta.clear();
            let tree = out.platform_output.accesskit_update.unwrap();
            tree.nodes.iter().find(|(_, n)| n.label() == Some("Paste Ease")).map(|(_, n)| n.is_disabled())
        };
        disabled(&mut app); // Let the popup measure its rows.
        assert_eq!(disabled(&mut app), Some(true));
        app.run("ease.copy", json!({})).unwrap();
        assert_eq!(disabled(&mut app), Some(false));
    }

    #[test]
    fn folders_and_cameras_do_not_offer_artwork_layer_actions() {
        let mut layer = Layer::new(LayerId(1), "Layer");
        let rows = |layer: &Layer| layer_menu(layer, false, false).groups.into_iter().flatten().collect::<Vec<_>>();
        let art = rows(&layer);
        let add_guide = Row::Command("layer.add_motion_guide");
        assert!(art.contains(&add_guide));
        for (masked, guided) in [(true, false), (false, true)] {
            let attached = layer_menu(&layer, masked, guided);
            assert!(!attached.groups.iter().flatten().any(|row| row == &add_guide));
        }
        layer.kind = LayerKind::Folder;
        let folder = rows(&layer);
        layer.kind = LayerKind::Camera;
        let camera = rows(&layer);
        for item in [LayerAction::Guide, LayerAction::Mask] {
            assert!(art.contains(&Row::Toggle(item)));
            assert!(!folder.contains(&Row::Toggle(item)));
            assert!(!camera.contains(&Row::Toggle(item)));
        }
        assert!(!folder.contains(&add_guide));
        assert!(folder.contains(&Row::Command("layer.delete")));
        assert!(!camera.contains(&Row::Command("layer.delete")));
        assert!(camera.contains(&Row::Action(LayerAction::RemoveCamera)));
    }
}
