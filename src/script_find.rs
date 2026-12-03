//! Edit › Find in Scripts: search and replace across every kept frame script in the document.
//! The window calls `script.find` and `script.replace_all`. Choosing a result goes to that
//! keyframe (`find.goto`) and opens the Actions panel on it.

use crate::a11y::{self, Named};
use crate::app::App;
use crate::theme::{self, T, TARGET, Type, color, font, text};
use anicraft_engine::doc::{Document, LayerId, SymbolId};
use egui::{Align2, Role, Sense, pos2, vec2};
use serde_json::{Value, json};

/// One match, as `script.find` returned it. `frame` is the keyframe's first frame, from 0.
#[derive(Clone, Debug)]
struct Hit {
    scene: Option<u64>,
    symbol: Option<u64>,
    layer: u64,
    frame: u32,
    line: u32,
    line_text: String,
}

/// The window's fields and the last Find All.
#[derive(Default)]
pub struct State {
    pub open: bool,
    /// Put the keyboard in the Find field on the next frame.
    pub focus: bool,
    pub text: String,
    pub replacement: String,
    pub match_case: bool,
    pub whole_word: bool,
    searched: bool,
    matches: Vec<Hit>,
}

fn params(state: &State) -> Value {
    json!({"text": state.text, "replacement": state.replacement, "match_case": state.match_case, "whole_word": state.whole_word})
}

fn hits_of(v: &Value) -> Vec<Hit> {
    let Some(list) = v.get("matches").and_then(Value::as_array) else { return Vec::new() };
    list.iter()
        .filter_map(|m| {
            Some(Hit {
                scene: m.get("scene").and_then(Value::as_u64),
                symbol: m.get("symbol").and_then(Value::as_u64),
                layer: m.get("layer")?.as_u64()?,
                frame: u32::try_from(m.get("frame")?.as_u64()?).ok()?,
                line: u32::try_from(m.get("line")?.as_u64()?).ok()?,
                line_text: m.get("line_text")?.as_str()?.to_string(),
            })
        })
        .collect()
}

/// Edit › Find in Scripts. Headless, `script.find` searches; here the menu opens the window.
pub fn open(app: &mut App) {
    app.script_find.open = true;
    app.script_find.focus = true;
}

fn search(app: &mut App) {
    let p = params(&app.script_find);
    app.script_find.searched = true;
    if let Some(v) = app.run("script.find", p) {
        app.script_find.matches = hits_of(&v);
        let n = app.script_find.matches.len();
        app.status_ok(trn!("{n} match in scripts", "{n} matches in scripts", n));
    } else {
        app.script_find.matches.clear();
    }
}

fn replace_all(app: &mut App) {
    let p = params(&app.script_find);
    app.request("script.replace_all", p.clone());
    // A large replace waits on the confirmation. Otherwise list what still matches, without
    // replacing the status line the replace just set (`run` only writes it on an error).
    if app.confirm.is_none() {
        app.script_find.searched = true;
        if let Some(v) = app.run("script.find", p) {
            app.script_find.matches = hits_of(&v);
        }
    }
}

fn place(doc: &Document, h: &Hit) -> String {
    if let Some(i) = h.scene.and_then(|n| usize::try_from(n).ok()) {
        return doc.scenes.get(i).map(|s| s.name.clone()).unwrap_or_default();
    }
    h.symbol.and_then(|id| doc.symbol(SymbolId(id)).map(|s| s.name.clone())).unwrap_or_default()
}

fn layer_name(doc: &Document, h: &Hit) -> String {
    let tl = if let Some(i) = h.scene.and_then(|n| usize::try_from(n).ok()) {
        doc.scenes.get(i).map(|s| &s.timeline)
    } else {
        h.symbol.and_then(|id| doc.symbol(SymbolId(id)).map(|s| &s.timeline))
    };
    tl.and_then(|t| t.layer(LayerId(h.layer))).map(|l| l.name.clone()).unwrap_or_default()
}

fn row_name(doc: &Document, h: &Hit) -> String {
    tr!("{place} › {layer}, frame {frame}, line {line}: {line_text}", place = place(doc, h), layer = layer_name(doc, h), frame = u64::from(h.frame) + 1, line = h.line, line_text = h.line_text.as_str())
}

fn visit(app: &mut App, h: &Hit) {
    app.playing = false;
    let mut p = json!({"layer": h.layer, "frame": h.frame});
    if let Some(scene) = h.scene {
        p["scene"] = json!(scene);
    }
    if let Some(symbol) = h.symbol {
        p["symbol"] = json!(symbol);
    }
    if app.run("find.goto", p).is_some() {
        crate::actions_panel::open(app);
    }
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    if !app.script_find.open {
        return;
    }
    let mut open = app.script_find.open;
    let at = ctx.content_rect().right_top() + vec2(-460.0, 80.0);
    let shown = crate::windows::new(ctx, tr!("Find in Scripts")).id(egui::Id::unique("script_find")).open(&mut open).default_pos(at).default_width(440.0).resizable(true).collapsible(false).show(ctx, |ui| panel(app, ui));
    a11y::name_title_bar(&shown, tr!("Find in Scripts"));
    app.script_find.open = open;
}

fn panel(app: &mut App, ui: &mut egui::Ui) {
    let label_w = 92.0;
    let w = (ui.available_width() - label_w - 8.0).max(120.0);
    let mut find_all = false;
    ui.horizontal(|ui| {
        ui.add_sized(vec2(label_w, TARGET), egui::Label::new(text(Type::Label, tr!("Find"))));
        let r = ui.add(egui::TextEdit::singleline(&mut app.script_find.text).desired_width(w)).named(tr!("Find"));
        if app.script_find.focus {
            r.request_focus();
            app.script_find.focus = false;
        }
        find_all = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    });
    ui.horizontal(|ui| {
        ui.add_sized(vec2(label_w, TARGET), egui::Label::new(text(Type::Label, tr!("Replace"))));
        ui.add(egui::TextEdit::singleline(&mut app.script_find.replacement).desired_width(w)).named(tr!("Replace"));
    });
    ui.horizontal(|ui| {
        theme::checkbox(ui, &mut app.script_find.match_case, tr!("Match case"));
        theme::checkbox(ui, &mut app.script_find.whole_word, tr!("Whole word"));
    });
    ui.add_space(4.0);
    let ready = !app.script_find.text.is_empty();
    let mut replace = false;
    ui.horizontal(|ui| {
        if ui.add_enabled(ready, egui::Button::new(tr!("Find All"))).clicked() {
            find_all = true;
        }
        if ui.add_enabled(ready, egui::Button::new(tr!("Replace All"))).clicked() {
            replace = true;
        }
    });
    // The fields are done borrowing `app`: a click can run the command and fill the list.
    if replace {
        replace_all(app);
    } else if find_all && ready {
        search(app);
    }
    ui.add_space(4.0);
    if app.script_find.matches.is_empty() {
        let msg = if !ready {
            tr!("Type what to find in scripts.")
        } else if app.script_find.searched {
            tr!("Nothing found in scripts")
        } else {
            tr!("Find All lists every match.")
        };
        ui.label(text(Type::Caption, msg));
        return;
    }
    let n = app.script_find.matches.len();
    ui.label(text(Type::Caption, trn!("{n} match", "{n} matches", n)));
    results(app, ui);
}

fn results(app: &mut App, ui: &mut egui::Ui) {
    let mut clicked = None;
    let n = app.script_find.matches.len();
    egui::ScrollArea::vertical().id_salt("script_find_results").max_height(TARGET * 9.0).auto_shrink([false, true]).show_rows(ui, TARGET, n, |ui, range| {
        for i in range {
            let Some(h) = app.script_find.matches.get(i) else { continue };
            let name = row_name(&app.s.doc, h);
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), TARGET), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(rect, T.rc(), T.hover);
            }
            let clip = rect.intersect(ui.clip_rect());
            ui.painter().with_clip_rect(clip).text(pos2(rect.left() + 8.0, rect.center().y), Align2::LEFT_CENTER, &name, font(Type::Body), color(Type::Body));
            a11y::control(ui, &resp, Role::Button, &name, None);
            if resp.on_hover_text(&name).clicked() {
                clicked = Some(i);
            }
        }
    });
    if let Some(i) = clicked
        && let Some(h) = app.script_find.matches.get(i).cloned()
    {
        visit(app, &h);
    }
}
