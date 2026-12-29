//! Shape hint markers on the stage (ADR 0023). The hints of the active layer's shape tween
//! show on the first frame of its first keyframe (where they sit on the start shape) and of
//! its last keyframe (where they sit on the end shape). A marker is a lettered dot: rose
//! while it isn't on an edge, amber once placed on the first keyframe, mint once placed on
//! the last. Drag one with the Selection tools to place it (it snaps to the nearest edge,
//! live); right-click it to remove it.

use crate::app::{App, Drag, Tool};
use crate::theme::{font, Type, T};
use anicraft_engine::doc::{hint_letter, placed_on, HintSide};
use anicraft_engine::geom::Vec2;
use egui::{Align2, Painter, Pos2, Stroke};
use serde_json::json;

/// Marker radius in screen points (a 16-point dot; the grab area is a little larger).
pub const RADIUS: f32 = 8.0;
const GRAB: f32 = RADIUS + 3.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marker {
    pub index: usize,
    pub side: HintSide,
    /// Stage position.
    pub at: Vec2,
    /// On an edge of the keyframe it is shown on.
    pub placed: bool,
}

/// The markers the stage shows now (none mid-tween, on hidden layers or without hints).
pub fn markers(app: &App) -> Vec<Marker> {
    let frame = app.s.frame;
    let Some(layer) = app.s.active_layer().filter(|l| l.visible) else { return Vec::new() };
    let Some((i, side)) = layer.hint_tween_at(frame) else { return Vec::new() };
    let (Some(first), Some(shown)) = (layer.keyframes.get(i), layer.hint_keyframe(i, side)) else { return Vec::new() };
    if shown.start != frame {
        return Vec::new();
    }
    first
        .hints
        .iter()
        .enumerate()
        .map(|(index, h)| {
            let at = h.at(side);
            Marker { index, side, at, placed: placed_on(&shown.elements, at).is_some() }
        })
        .collect()
}

/// The marker under screen point `p` (the one drawn on top when they overlap).
pub fn hit(markers: &[Marker], p: Pos2, to_screen: impl Fn(Vec2) -> Pos2) -> Option<Marker> {
    markers.iter().rev().find(|m| to_screen(m.at).distance(p) <= GRAB).copied()
}

pub fn draw(painter: &Painter, markers: &[Marker], to_screen: impl Fn(Vec2) -> Pos2, hot: Option<usize>) {
    for m in markers {
        let c = to_screen(m.at);
        let fill = match (m.placed, m.side) {
            (false, _) => T.hint_unplaced,
            (true, HintSide::Start) => T.hint_start,
            (true, HintSide::End) => T.hint_end,
        };
        let r = if hot == Some(m.index) { RADIUS + 1.5 } else { RADIUS };
        painter.circle(c, r, fill, Stroke::new(1.0, T.ink));
        painter.text(c, Align2::CENTER_CENTER, hint_letter(m.index), font(Type::Data), T.ink);
    }
}

/// The right-click menu over a marker; false when the click wasn't on one.
pub fn menu(app: &mut App, ui: &mut egui::Ui) -> bool {
    let Some(i) = app.hint_menu else { return false };
    if ui.button(tr!("Remove Hint {letter}", letter = hint_letter(i))).clicked() {
        if app.run("tween.remove_hint", json!({"hint": i})).is_some() {
            app.status_ok(tr!("Removed shape hint {letter}. {undo} to undo.", letter = hint_letter(i), undo = app.undo_key()));
        }
        ui.close();
    }
    crate::menus::cmd_item(app, ui, "tween.clear_hints");
    ui.separator();
    crate::menus::cmd_item(app, ui, "tween.add_hint");
    true
}

/// Add Shape Hint, with a pointer to what to do next.
pub fn add(app: &mut App) {
    // Mid-gesture (dragging out a shape, a pen path in progress): the shortcut isn't for this.
    if app.drag != Drag::None || app.pen.is_some() || crate::lasso::placing(app) {
        app.status_err(tr!("Can't add a shape hint while drawing or dragging."));
        return;
    }
    if let Some(v) = app.run("tween.add_hint", json!({})) {
        // Hint markers only show (and can be dragged) with the selection-type tools.
        if !matches!(app.tool, Tool::Select | Tool::Transform | Tool::Subselect) {
            app.tool = Tool::Select;
        }
        let letter = v["hint"].as_str().unwrap_or("a").to_string();
        app.status_ok(tr!(
            "Added shape hint {letter}: drag it onto an edge here, then onto the matching edge on the tween's last keyframe.",
            letter = letter
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dummy app context
    fn empty_app() -> App {
        let ctx = egui::Context::default();
        App::with_context(&ctx, anicraft_engine::Session::default(), Some(std::path::PathBuf::from("unused.png")))
    }

    /// Populated app context for testing shape hints.
    /// A rectangle on frame 0 shape-tweening to a circle on frame 10, frame 0 active.
    fn app_in_shape_tween() -> App {
        let mut app = empty_app();
        assert!(app.run("draw.rect", json!({"x": 0, "y": 0, "w": 100, "h": 50})).is_some());
        assert!(app.run("timeline.insert_blank_keyframe", json!({"frame": 10})).is_some());
        app.s.set_frame(10);
        assert!(app.run("draw.ellipse", json!({"x": 200, "y": 0, "w": 100, "h": 100})).is_some());
        assert!(app.run("timeline.create_shape_tween", json!({"frame": 0})).is_some());
        app.s.set_frame(0);
        app
    }

    /// Test helper to return the number of hints active, or 0 if None.
    fn hint_count(app: &mut App) -> usize {
        app.run("tween.hints", json!({}))
            .and_then(|v|
                // If it exists, return the length of the array; otherwise None.
                v["hints"].as_array().map(Vec::len))
            .unwrap_or(0)
    }

    #[test]
    fn adding_a_hint_switches_all_drawing_tools_to_select() {
        let mut app = app_in_shape_tween();
        let drawing_tools = [
            Tool::Lasso,
            Tool::Warp,
            Tool::GradientTransform,
            Tool::Width,
            Tool::Bone,
            Tool::Bind,
            Tool::Pen,
            Tool::Text,
            Tool::Pencil,
            Tool::Brush,
            Tool::PaintBrush,
            Tool::Eraser,
            Tool::Rect,
            Tool::Oval,
            Tool::RectPrimitive,
            Tool::OvalPrimitive,
            Tool::Star,
            Tool::Line,
            Tool::PaintBucket,
            Tool::InkBottle,
            Tool::Eyedropper,
            Tool::Camera,
            Tool::Hand,
            Tool::Zoom,
        ];
        for tool in drawing_tools {
            app.tool = tool;
            add(&mut app);
            assert_eq!(app.tool, Tool::Select, "Failed to switch from drawing tool {tool:?} to Select when a hint is added");
        }
        assert_eq!(hint_count(&mut app), drawing_tools.len(), "There should be one hint added for each drawing tool");
    }

    #[test]
    fn adding_a_hint_keeps_the_selection_tools() {
        let mut app = app_in_shape_tween();
        for kept in [Tool::Select, Tool::Subselect, Tool::Transform] {
            app.tool = kept;
            add(&mut app);
            assert_eq!(app.tool, kept, "Adding a hint should preserve selection-type tools, but {kept:?} became {tool:?}", tool = app.tool);
        }
        assert_eq!(hint_count(&mut app), 3, "There should be 3 hints added, one for each iteration of the loop");
    }

    #[test]
    fn a_rejected_hint_leaves_the_tool_alone() {
        let mut app = empty_app();
        app.tool = Tool::Rect;
        add(&mut app); // No shape tween, so the command refuses.
        assert_eq!(app.tool, Tool::Rect, "Adding a hint when there is no shape tween should leave the tool unchanged");
        assert!(app.status.as_ref().is_some_and(|s| s.error), "There should be an error status when adding a hint with no shape tween");
    }

    #[test]
    fn a_hint_is_not_added_while_dragging_and_the_tool_stays() {
        let mut app = app_in_shape_tween();
        app.tool = Tool::Rect;
        app.drag = Drag::Shape { start: egui::pos2(0.0, 0.0), cur: egui::pos2(5.0, 5.0) };
        add(&mut app);
        assert_eq!(app.tool, Tool::Rect, "Tool should remain while a drag is in progress");
        assert_eq!(hint_count(&mut app), 0, "No hint should be added while a drag is in progress");
        assert!(app.status.as_ref().is_some_and(|s| s.error), "There should be an error status when adding a hint while a drag is in progress");
    }

    #[test]
    fn a_hint_is_not_added_with_a_pen_path_in_progress_and_the_tool_stays() {
        let mut app = app_in_shape_tween();
        app.tool = Tool::Pen;
        app.pen = Some(crate::pathtools::PenPath::default());
        add(&mut app);
        assert_eq!(app.tool, Tool::Pen, "Tool should remain Pen while a pen path is in progress");
        assert_eq!(hint_count(&mut app), 0, "No hint should be added while a pen path is in progress");
        assert!(app.status.as_ref().is_some_and(|s| s.error), "There should be an error status when adding a hintwhile a pen path is in progress");
    }

    #[test]
    fn a_hint_is_not_added_while_placing_a_lasso_polygon_and_the_tool_stays() {
        let mut app = app_in_shape_tween();
        app.tool = Tool::Lasso;
        app.lasso_mode = crate::lasso::Mode::Polygon;
        // One corner placed: the polygon is now being placed.
        let xf = crate::pathtools::Xf { origin: egui::Pos2::ZERO, zoom: 1.0 };
        crate::lasso::click(&mut app, anicraft_engine::geom::Vec2::new(10.0, 10.0), xf, false, false);
        add(&mut app);
        assert_eq!(app.tool, Tool::Lasso, "Tool should remain Lasso while a lasso polygon is being placed");
        assert_eq!(hint_count(&mut app), 0, "No hint should be added while a lasso polygon is being placed");
        assert!(
            app.status.as_ref().is_some_and(|s| s.error),
            "There should be an error status when adding a hint while a lasso polygon is being placed"
        );
    }
}
