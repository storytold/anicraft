//! Drawing with a swatch set to no colour (#1128): a tool whose whole result would be in that
//! colour draws nothing and says why, instead of using the colour the swatch held before.

use crate::app::{App, Tool};

/// Tools that only ever draw or paint a line, in the stroke colour: Properties shows no fill
/// for them (#252).
pub(crate) fn stroke_only(tool: Tool) -> bool {
    matches!(tool, Tool::InkBottle | Tool::PaintBrush | Tool::Pencil | Tool::Line)
}

/// Tools that only ever pour or paint the fill colour: Properties shows no stroke for them.
pub(crate) fn fill_only(tool: Tool) -> bool {
    matches!(tool, Tool::PaintBucket | Tool::Brush)
}

/// Whether the active tool has no colour to draw with, said in the status bar. With one, an
/// earlier refusal still in the status bar goes, unless it is about the Pen path in hand.
pub(crate) fn refuses(app: &mut App) -> bool {
    if let Some(why) = missing_colour(app) {
        app.status_err(why);
        return true;
    }
    if app.pen.is_none() {
        clear_refusal(app);
    }
    false
}

/// Whether the status bar says that a swatch without a colour kept something from being drawn.
pub(crate) fn refusal_shown(app: &App) -> bool {
    let refusals = [no_fill_text(), no_stroke_text(), pen_kept_text(false), pen_kept_text(true)];
    app.status.as_ref().is_some_and(|s| s.error && refusals.contains(&s.text.as_str()))
}

/// Takes an earlier refusal out of the status bar, and no other message.
pub(crate) fn clear_refusal(app: &mut App) {
    if refusal_shown(app) {
        app.status = None;
    }
}

fn missing_colour(app: &App) -> Option<&'static str> {
    let style = &app.s.style;
    if fill_only(app.tool) && !style.use_fill {
        return Some(no_fill_text());
    }
    ((stroke_only(app.tool) || draws_open_arc(app)) && !style.use_stroke).then(no_stroke_text)
}

/// Whether the active tool draws an oval primitive as an open arc, which is only its line.
fn draws_open_arc(app: &App) -> bool {
    app.primitives.primitive(app.tool, 100.0, 100.0).is_some_and(|p| p.open())
}

fn no_fill_text() -> &'static str {
    tr!("Nothing painted: the Fill swatch is set to No fill. Pick a colour in the Fill swatch, then paint again.")
}

pub(crate) fn no_stroke_text() -> &'static str {
    tr!("Nothing drawn: the Stroke swatch is set to No colour. Pick a colour in the Stroke swatch, then draw again.")
}

/// Whether a finished Pen path would show: an open path is only its line, a closed one may be
/// its fill alone.
pub(crate) fn pen_path_shows(app: &App, closed: bool) -> bool {
    app.s.style.use_stroke || (closed && app.s.style.use_fill)
}

/// What the Pen says when it keeps a path that would not show. Closing it helps only with a
/// fill to show.
pub(crate) fn pen_kept_text(has_fill: bool) -> &'static str {
    if has_fill {
        tr!("The path has no stroke colour, so it isn't finished yet. Pick a colour in the Stroke swatch or close the path; Backspace removes its points.")
    } else {
        tr!("The path has no colour to show in, so it isn't finished yet. Pick a colour in the Stroke swatch, or in the Fill swatch and close the path; Backspace removes its points.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anicraft_engine::geom::Vec2;
    use egui::{Event, Modifiers, PointerButton, Pos2, Rect, vec2};
    use serde_json::json;

    struct Stage {
        ctx: egui::Context,
        app: App,
        time: f64,
    }

    impl Stage {
        /// A stage with one filled shape in its middle, for the tools that work on one.
        fn new(tool: Tool, use_fill: bool, use_stroke: bool) -> Stage {
            let ctx = egui::Context::default();
            let session = anicraft_engine::Session::new(anicraft_engine::doc::Document::default());
            let mut app = App::with_context(&ctx, session, Some(std::path::PathBuf::from("unused.png")));
            let (w, h) = (app.s.doc.stage.width as f32, app.s.doc.stage.height as f32);
            app.run("draw.rect", serde_json::json!({"x": w / 2.0 - 100.0, "y": h / 2.0 - 100.0, "w": 200, "h": 200, "fill": "#112233", "stroke": null, "object": true})).expect("a shape");
            app.tool = tool;
            (app.s.style.use_fill, app.s.style.use_stroke) = (use_fill, use_stroke);
            let mut stage = Stage { ctx, app, time: 0.0 };
            for _ in 0..3 {
                stage.frame(Vec::new());
            }
            stage
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.time += 0.05;
            let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 940.0)));
            let input = egui::RawInput { screen_rect, time: Some(self.time), events, ..Default::default() };
            self.ctx.run_ui(input, |ui| self.app.frame(ui)).textures_delta.clear();
        }

        fn button(&mut self, pos: Pos2, pressed: bool) {
            self.frame(vec![Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
        }

        /// Presses in the middle of the stage and lets go `steps` moves further.
        fn stroke(&mut self, steps: usize) {
            let at = self.app.stage_cache.canvas.center();
            self.frame(vec![Event::PointerMoved(at)]);
            self.button(at, true);
            let mut end = at;
            for _ in 0..steps {
                end += vec2(12.0, 7.0);
                self.frame(vec![Event::PointerMoved(end)]);
            }
            self.button(end, false);
            self.frame(Vec::new());
        }

        fn refused(&self) -> bool {
            self.app.status.as_ref().is_some_and(|s| s.error)
        }
    }

    /// #1128: each tool that draws in one colour draws nothing while that swatch is set to no
    /// colour, says so, and draws again (the message gone) once the swatch has a colour.
    #[test]
    fn a_tool_draws_nothing_while_its_swatch_has_no_colour() {
        let tools = [
            (Tool::Line, 5, true),
            (Tool::Pencil, 5, true),
            (Tool::PaintBrush, 5, true),
            (Tool::InkBottle, 0, true),
            (Tool::Brush, 5, false),
            (Tool::Brush, 0, false),
            (Tool::PaintBucket, 0, false),
        ];
        for (tool, steps, by_stroke) in tools {
            for (use_fill, use_stroke) in [(true, true), (true, false), (false, true), (false, false)] {
                let mut stage = Stage::new(tool, use_fill, use_stroke);
                let revision = stage.app.s.revision;
                let on = if by_stroke { use_stroke } else { use_fill };
                stage.stroke(steps);
                let case = format!("{tool:?}, {steps} moves, fill {use_fill}, stroke {use_stroke}");
                assert_eq!(stage.app.s.revision != revision, on, "{case}: drew");
                assert_eq!(stage.refused(), !on, "{case}: said why");

                (stage.app.s.style.use_fill, stage.app.s.style.use_stroke) = (true, true);
                stage.stroke(steps);
                assert!(stage.app.s.revision != revision && !stage.refused(), "{case}: draws with a colour again");
            }
        }
    }

    /// A Pen path that would not show stays in hand, and is drawn once it can show.
    #[test]
    fn a_pen_path_with_no_colour_stays_until_it_can_show() {
        for (closed, use_fill, use_stroke) in [(false, true, false), (false, false, false), (true, false, false), (false, false, true), (true, true, false)] {
            let mut stage = Stage::new(Tool::Pen, use_fill, use_stroke);
            let app = &mut stage.app;
            let drawn = app.s.visible_elements().len();
            let knots = [(10.0, 10.0), (90.0, 20.0), (40.0, 80.0)].map(|(x, y)| [Vec2::new(x, y); 3]).to_vec();
            app.pen = Some(crate::pathtools::PenPath { knots, ..Default::default() });
            crate::pathtools::commit_pen(app, closed);
            let shows = use_stroke || (closed && use_fill);
            let case = format!("closed {closed}, fill {use_fill}, stroke {use_stroke}");
            assert_eq!(app.pen.is_none(), shows, "{case}: in hand");
            assert_eq!(app.s.visible_elements().len() > drawn, shows, "{case}: drawn");

            app.s.style.use_stroke = true;
            crate::pathtools::commit_pen(app, closed);
            assert!(app.pen.is_none() && app.s.visible_elements().len() > drawn, "{case}: drawn with a stroke colour");
            assert!(!refusal_shown(app), "{case}: the message is gone");
        }
    }

    /// Clicking the last point of a Pen path finishes it with a stroke colour; without one, the
    /// path stays in hand and the status bar goes on saying why.
    #[test]
    fn clicking_the_last_point_of_a_pen_path_says_why_it_stays() {
        for use_stroke in [true, false] {
            let mut stage = Stage::new(Tool::Pen, true, use_stroke);
            let start = stage.app.stage_cache.canvas.center();
            for at in [start, start + vec2(60.0, 20.0), start + vec2(60.0, 20.0)] {
                stage.time += 1.0;
                stage.frame(vec![Event::PointerMoved(at)]);
                stage.button(at, true);
                stage.button(at, false);
            }
            stage.frame(Vec::new());
            assert_eq!(stage.app.pen.is_none(), use_stroke, "stroke {use_stroke}: finished");
            assert_eq!(refusal_shown(&stage.app), !use_stroke, "stroke {use_stroke}: said why");
        }
    }

    /// An oval primitive drawn as an open arc is only its line; closed, it is drawn as any oval.
    #[test]
    fn an_open_arc_draws_only_with_a_stroke_colour() {
        for (closed, use_stroke) in [(false, false), (false, true), (true, false), (true, true)] {
            let mut stage = Stage::new(Tool::OvalPrimitive, true, use_stroke);
            let options = &mut stage.app.primitives;
            (options.start, options.end, options.closed) = (0.0, 90.0, closed);
            let revision = stage.app.s.revision;
            stage.stroke(5);
            assert_eq!(stage.app.s.revision != revision, closed || use_stroke, "closed {closed}, stroke {use_stroke}");
        }
    }

    /// Escape or another tool ends an open Pen path: drawn with a stroke colour, dropped without.
    #[test]
    fn leaving_the_pen_never_draws_in_a_colour_that_is_off() {
        for by_escape in [true, false] {
            for use_stroke in [true, false] {
                let mut stage = Stage::new(Tool::Pen, true, use_stroke);
                let drawn = stage.app.s.visible_elements().len();
                let knots = [(10.0, 10.0), (90.0, 20.0)].map(|(x, y)| [Vec2::new(x, y); 3]).to_vec();
                stage.app.pen = Some(crate::pathtools::PenPath { knots, ..Default::default() });
                if by_escape {
                    let (key, modifiers) = (egui::Key::Escape, Modifiers::NONE);
                    stage.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
                } else {
                    stage.app.tool = Tool::Select;
                    stage.frame(Vec::new());
                }
                let case = format!("by Escape {by_escape}, stroke {use_stroke}");
                assert!(stage.app.pen.is_none(), "{case}: no path left in hand");
                assert_eq!(stage.app.s.visible_elements().len() > drawn, use_stroke, "{case}: drawn");
                assert_eq!(stage.refused(), !use_stroke, "{case}: said why");
            }
        }
    }

    /// Ctrl+Tab with an open Pen path says that it was dropped; else it says the tab's name.
    #[test]
    fn another_document_says_that_a_pen_path_was_dropped() {
        let file = std::env::temp_dir().join(format!("anicraft-pen-dropped-{}.anicraft", std::process::id()));
        let file = file.to_str().expect("a path");
        let next_tab: fn(&mut App, &str) = |app, _| crate::tabs::step(app, true);
        let new_document: fn(&mut App, &str) = |app, _| drop(crate::tabs::open(app, "file.new", json!({})));
        let open_file: fn(&mut App, &str) = |app, path| drop(crate::tabs::open(app, "file.open", json!({"path": path})));
        for use_stroke in [true, false] {
            let mut stage = Stage::new(Tool::Pen, true, use_stroke);
            let app = &mut stage.app;
            crate::tabs::open(app, "file.new", json!({}));
            app.run("file.save_as", json!({"path": file, "confirm": true})).expect("saved");
            // The open that fails is last: its error stays in the status bar.
            for (change, path, fails) in [(next_tab, "", false), (new_document, "", false), (open_file, file, false), (open_file, "/no/such.anicraft", true)] {
                app.s.style.use_stroke = use_stroke;
                let knots = [(10.0, 10.0), (90.0, 20.0)].map(|(x, y)| [Vec2::new(x, y); 3]).to_vec();
                app.pen = Some(crate::pathtools::PenPath { knots, ..Default::default() });
                change(app, path);
                assert!(app.pen.is_none(), "another document was shown");
                assert_eq!(refusal_shown(app), !use_stroke && !fails, "stroke {use_stroke}, {path}: {:?}", app.status.as_ref().map(|s| &s.text));
                assert_eq!(app.status.as_ref().is_some_and(|s| s.error), !use_stroke || fails);
                change(app, path);
                assert!(app.status.is_some() && !refusal_shown(app), "with no path the change is said");
            }
        }
        std::fs::remove_file(file).expect("removed");
    }
}
