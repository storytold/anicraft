//! File › Import › Import to Stage for SVG drawings (#155, P-038): asks whether to resize the
//! stage to the SVG's dimensions before running `file.import` as one undo step. Calls that already
//! specify `match_stage` or placement coordinates go straight to the engine command.

use crate::app::App;
use crate::theme::{Type, text};
use egui::Key;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The Import SVG options window while it is open.
pub struct SvgImport {
    pub path: PathBuf,
    pub params: Value,
    pub match_stage: bool,
    focus: bool,
}

/// Returns the path when `id`/`params` is a stage import of an SVG that has not yet chosen
/// `match_stage` or placement coordinates.
pub fn is_bare_svg_import(id: &str, params: &Value) -> Option<PathBuf> {
    if id != "file.import"
        || params.get("match_stage").is_some()
        || params.get("x").is_some()
        || params.get("y").is_some()
        || params.get("cx").is_some()
        || params.get("cy").is_some()
    {
        return None;
    }
    let path = params.get("path").and_then(Value::as_str)?;
    Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")).then(|| PathBuf::from(path))
}

/// Opens the Import SVG dialog for `path`, preserving any other parameters from `params`.
pub fn open(app: &mut App, path: PathBuf, params: Value) {
    app.playing = false;
    app.svg_import = Some(SvgImport { path, params, match_stage: false, focus: true });
}

/// The parameters `file.import` receives for the dialog's current settings.
pub fn params(d: &SvgImport) -> Value {
    let mut out = d.params.clone();
    if let Some(obj) = out.as_object_mut() {
        obj.insert("match_stage".to_string(), json!(d.match_stage));
    } else {
        out = json!({"path": d.path.display().to_string(), "match_stage": d.match_stage});
    }
    out
}

/// Confirms the dialog and runs `file.import` as one undo step.
pub fn accept(app: &mut App) {
    let Some(d) = app.svg_import.take() else { return };
    let before = app.s.doc.stage;
    if app.perform_here("file.import", params(&d)).is_some() && d.match_stage {
        let after = app.s.doc.stage;
        if (after.width, after.height) != (before.width, before.height) {
            let prev = app.status.as_ref().map(|s| s.text.clone()).unwrap_or_default();
            app.status_ok(format!("{} {prev}", tr!("Stage resized to {w} × {h} px.", w = after.width, h = after.height)));
        }
    }
}

/// Closes the dialog without importing.
pub fn cancel(app: &mut App) {
    app.svg_import = None;
}

pub fn window(app: &mut App, ctx: &egui::Context) {
    let Some(d) = &mut app.svg_import else { return };
    let mut open = true;
    let (mut submit, mut cancel_now) = (false, false);
    let file_name = d.path.file_name().map_or_else(|| d.path.display().to_string(), |n| n.to_string_lossy().into_owned());
    crate::windows::new(ctx, tr!("Import SVG"))
        .id(egui::Id::unique("svg_import"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, -80.0])
        .show(ctx, |ui| {
            ui.set_min_width(340.0);
            ui.label(text(Type::Body, file_name));
            ui.add_space(4.0);
            let check = ui
                .checkbox(&mut d.match_stage, tr!("Match stage size to SVG"))
                .on_hover_text(tr!("Resize the stage to the SVG's dimensions (rounded up to whole pixels) and place the drawing at the top-left corner"));
            if d.focus {
                check.request_focus();
                d.focus = false;
            }
            ui.label(text(
                Type::Caption,
                tr!("When unchecked, the drawing is centred on the current stage. Resizing the stage is undone together with the import."),
            ));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let import_btn = ui.button(tr!("Import"));
                let cancel_btn = ui.button(tr!("Cancel"));
                if import_btn.clicked() || (!cancel_btn.has_focus() && !import_btn.has_focus() && ui.input(|i| i.key_pressed(Key::Enter))) {
                    submit = true;
                }
                if cancel_btn.clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                    cancel_now = true;
                }
            });
        });
    if submit {
        accept(app);
    } else if cancel_now || !open {
        cancel(app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(not(target_arch = "wasm32"))]
    use egui::{Event, Modifiers, Pos2, Rect, Role, vec2};

    #[cfg(not(target_arch = "wasm32"))]
    fn temp_svg(tag: &str, w: &str, h: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("anicraft-svg-import-{}-{tag}.svg", std::process::id()));
        let svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}"><rect x="0" y="0" width="40" height="40" fill="#e8833a"/></svg>"##);
        std::fs::write(&path, svg).expect("write temp svg");
        path
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn click_control(ctx: &egui::Context, app: &mut App, label: &str) {
        let mut nodes = std::collections::HashMap::new();
        let mut step = |app: &mut App, events: Vec<Event>| {
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))), events, ..Default::default() }, |ui| window(app, ui.ctx()));
            out.textures_delta.clear();
            if let Some(tree) = out.platform_output.accesskit_update {
                for (id, node) in tree.nodes {
                    nodes.insert(id, node);
                }
            }
        };
        step(app, Vec::new());
        step(app, Vec::new());
        drop(step);
        let node = nodes
            .values()
            .find(|n| matches!(n.role(), Role::Button | Role::CheckBox) && n.label() == Some(label))
            .unwrap_or_else(|| {
                let seen: Vec<_> = nodes.values().filter_map(|n| Some((n.role(), n.label()?.to_string()))).collect();
                panic!("no control labelled {label:?}; saw {seen:?}");
            });
        let b = node.bounds().expect("control bounds");
        let pos = Pos2::new(((b.x0 + b.x1) * 0.5) as f32, ((b.y0 + b.y1) * 0.5) as f32);
        let send = |app: &mut App, events: Vec<Event>| {
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))), events, ..Default::default() }, |ui| window(app, ui.ctx()));
            out.textures_delta.clear();
        };
        send(app, vec![Event::PointerMoved(pos)]);
        send(app, vec![Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
        send(app, vec![Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]);
    }

    #[test]
    fn bare_svg_import_opens_dialog_while_explicit_params_pass_through() {
        assert!(is_bare_svg_import("file.import", &json!({"path": "art.svg"})).is_some());
        assert!(is_bare_svg_import("file.import", &json!({"path": "ART.SVG"})).is_some());
        assert!(is_bare_svg_import("file.import", &json!({"path": "art.svg", "match_stage": false})).is_none());
        assert!(is_bare_svg_import("file.import", &json!({"path": "art.svg", "x": 10})).is_none());
        assert!(is_bare_svg_import("file.import", &json!({"path": "art.svg", "cx": 10, "cy": 20})).is_none());
        assert!(is_bare_svg_import("file.import", &json!({"path": "photo.png"})).is_none());
        assert!(is_bare_svg_import("file.import_to_library", &json!({"path": "art.svg"})).is_none());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn import_svg_match_stage_resizes_stage_and_undoes_in_one_step() {
        let path = temp_svg("match", "320", "180.5");
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_context(&ctx, anicraft_engine::Session::default(), Some(PathBuf::from("unused.png")));
        let before = app.s.doc.clone();

        assert!(app.perform_here("file.import", json!({"path": path.display().to_string()})).is_none());
        assert!(app.svg_import.is_some(), "dialog opens for bare SVG import");

        click_control(&ctx, &mut app, "Match stage size to SVG");
        click_control(&ctx, &mut app, "Import");
        assert!(app.svg_import.is_none(), "dialog closes on import");
        assert_eq!((app.s.doc.stage.width, app.s.doc.stage.height), (320, 181));
        assert!(app.status.as_ref().is_some_and(|s| s.text.contains("320 × 181")), "status mentions new stage size");

        app.s.undo().expect("undo");
        assert_eq!(app.s.doc, before, "one undo restores original stage and removes imported layer");
        let _ = std::fs::remove_file(&path);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn import_svg_unchecked_keeps_stage_size_and_cancel_imports_nothing() {
        let path = temp_svg("keep", "240", "120");
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_context(&ctx, anicraft_engine::Session::default(), Some(PathBuf::from("unused.png")));
        let before = app.s.doc.clone();

        app.perform_here("file.import", json!({"path": path.display().to_string()}));
        assert!(app.svg_import.is_some());
        click_control(&ctx, &mut app, "Cancel");
        assert!(app.svg_import.is_none());
        assert_eq!(app.s.doc, before, "cancel changes nothing");

        app.perform_here("file.import", json!({"path": path.display().to_string()}));
        click_control(&ctx, &mut app, "Import");
        assert!(app.svg_import.is_none());
        assert_eq!(app.s.doc.stage, before.stage, "default unchecked leaves stage size unchanged");
        assert_eq!(app.s.timeline().layers.len(), before.scenes[0].timeline.layers.len() + 1);
        let _ = std::fs::remove_file(&path);
    }
}
