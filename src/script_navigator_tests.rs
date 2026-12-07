//! The script navigator (#719): what the tree lists and in which order, that it follows the
//! document as scripts, layers and labels change, and that choosing a row, with the pointer's
//! click or by keyboard, shows that script.

use crate::app::App;
use crate::script_navigator::{GroupKey, Row, rows};
use anicraft_engine::Session;
use anicraft_engine::doc::sample;
use egui::accesskit::{Action, ActionRequest, Node, NodeId, Role, TreeId};
use egui::{Event, Key, Modifiers, Pos2, Rect, vec2};
use serde_json::json;
use std::collections::{HashMap, HashSet};

pub(crate) fn script(s: &mut Session, symbol: Option<u64>, layer: u64, frame: u32, text: &str) {
    let mut p = json!({"layer": layer, "frame": frame, "text": text});
    if let Some(id) = symbol {
        p["symbol"] = json!(id);
    }
    s.execute("script.set", &p).unwrap_or_else(|e| panic!("script.set {p}: {e}"));
}

/// A movie with two scenes and symbols, scripts on several layers: kept scripts, in an order that
/// is not the order they are listed in. The unplaced symbol is in no scene.
pub(crate) fn movie() -> Session {
    let mut s = Session::new(sample::interactive());
    let main = s.doc.timeline(0).layers.iter().map(|l| (l.name.clone(), l.id.0)).collect::<Vec<_>>();
    // The top layer, the highest frame first; and the layer below it.
    let (top, below) = (main[0].1, main[1].1);
    s.execute("timeline.goto", &json!({"frame": 0})).unwrap();
    for (layer, frame) in [(below, 1u32), (top, 35), (top, 1), (top, 0)] {
        // The sample's own keyframes start here, or the keyframe is added.
        if s.doc.timeline(0).layer(anicraft_engine::doc::LayerId(layer)).and_then(|l| l.keyframe_at(frame)).is_none_or(|k| k.start != frame) {
            s.execute("layer.select", &json!({"layer": layer})).unwrap();
            s.execute("timeline.goto", &json!({"frame": frame})).unwrap();
            s.execute("timeline.insert_keyframe", &json!({})).unwrap();
        }
        script(&mut s, None, layer, frame, "stop();");
    }
    // A second scene, after the first.
    s.execute("scene.new", &json!({"name": "Credits"})).unwrap();
    let layer = s.timeline().layers[0].id.0;
    s.execute("timeline.goto", &json!({"frame": 4})).unwrap();
    s.execute("timeline.insert_keyframe", &json!({})).unwrap();
    script(&mut s, None, layer, 4, "stop();");
    s.execute("timeline.set_label", &json!({"label": "end"})).unwrap();
    // Symbols: the sample's movie clip, and one that is placed nowhere.
    let spinner = s.doc.library.iter().find(|x| x.name == "Spinner").map(|x| (x.id.0, x.timeline.layers[0].id.0)).unwrap();
    let mut loose = (**s.doc.library.iter().find(|x| x.name == "Spinner").unwrap()).clone();
    loose.id = anicraft_engine::doc::SymbolId(s.doc.alloc_id());
    loose.name = "Loose".into();
    // (Its own layer id: ids are unique in a document.)
    let mut layer = (*loose.timeline.layers[0]).clone();
    layer.id = anicraft_engine::doc::LayerId(s.doc.alloc_id());
    let loose_layer = layer.id.0;
    loose.timeline.layers[0] = std::sync::Arc::new(layer);
    let loose_id = loose.id.0;
    s.doc.library.push(std::sync::Arc::new(loose));
    script(&mut s, Some(spinner.0), spinner.1, 12, "stop();");
    script(&mut s, Some(spinner.0), spinner.1, 0, "play();");
    script(&mut s, Some(loose_id), loose_layer, 0, "trace(1);");
    s
}

/// A row as a line: depth, then what it says.
fn lines(s: &Session, closed: &HashSet<GroupKey>) -> Vec<String> {
    rows(&s.doc, closed)
        .into_iter()
        .map(|r| match r {
            Row::Group { depth, name, count, open, .. } => format!("{}{name} ({count}){}", "  ".repeat(depth), if open { "" } else { " closed" }),
            Row::Script { depth, script } => format!("{}{} @{}{}", "  ".repeat(depth), script.layer_name, script.frame + 1, if script.label.is_empty() { String::new() } else { format!(" “{}”", script.label) }),
        })
        .collect()
}

#[test]
fn scripts_are_listed_by_scene_then_symbol_layers_top_first_and_frames_ascending() {
    let s = movie();
    let main = s.doc.timeline(0).layers.iter().map(|l| l.name.clone()).collect::<Vec<_>>();
    let got = lines(&s, &HashSet::new());
    // Scene 1: the top layer's frames 1, 2 and 36, then the layer below; then the next scene.
    let scene_1 = &got[..5];
    assert_eq!(scene_1[0], "Scene 1 (4)");
    assert_eq!(&scene_1[1..4], &[format!("  {} @1 “menu”", main[0]), format!("  {} @2 “show”", main[0]), format!("  {} @36", main[0])], "frames ascend on a layer: {got:?}");
    assert_eq!(scene_1[4], format!("  {} @2", main[1]), "the layer below comes after the top layer");
    assert_eq!(got[5], "Credits (1)");
    assert_eq!(got[6], "  Layer 1 @5 “end”", "a label is part of the row");
    // Symbols: one group, a sub-group per symbol in Library order, placed or not.
    assert_eq!(&got[7..], ["Symbols (3)", "  Spinner (2)", "    spin @1", "    spin @13", "  Loose (1)", "    spin @1"].map(String::from), "{got:?}");
}

#[test]
fn only_keyframes_that_hold_script_text_get_rows_and_groups_fold() {
    let mut s = movie();
    let all = lines(&s, &HashSet::new());
    // Actions are not scripts: the sample's own keyframes without script text have no row.
    assert!(!all.iter().any(|l| l.contains("Play Button")), "a symbol without scripts has no group: {all:?}");
    // A folded group hides what is in it; the Symbols heading folds its symbols too.
    let one = lines(&s, &HashSet::from([GroupKey::Scene(0)]));
    assert_eq!(one.len(), all.len() - 4, "{one:?}");
    assert_eq!(one[0], "Scene 1 (4) closed");
    let symbols = lines(&s, &HashSet::from([GroupKey::Symbols]));
    assert_eq!(symbols.last().map(String::as_str), Some("Symbols (3) closed"));
    // Clearing the last script of a symbol takes its group away.
    let spinner = s.doc.library.iter().find(|x| x.name == "Spinner").map(|x| (x.id.0, x.timeline.layers[0].id.0)).unwrap();
    for frame in [0, 12] {
        s.execute("script.clear", &json!({"symbol": spinner.0, "layer": spinner.1, "frame": frame})).unwrap();
    }
    let now = lines(&s, &HashSet::new());
    assert!(!now.iter().any(|l| l.contains("Spinner")) && now.iter().any(|l| l == "Symbols (1)"), "{now:?}");
}

#[test]
fn rows_follow_layer_names_labels_scenes_and_scripts() {
    let mut s = movie();
    let top = s.doc.timeline(0).layers[0].id.0;
    s.execute("scene.select", &json!({"scene": 0})).unwrap();
    s.execute("layer.rename", &json!({"layer": top, "name": "Code"})).unwrap();
    s.execute("timeline.goto", &json!({"frame": 35})).unwrap();
    s.execute("layer.select", &json!({"layer": top})).unwrap();
    s.execute("timeline.set_label", &json!({"label": "last"})).unwrap();
    s.execute("scene.rename", &json!({"scene": 0, "name": "Intro"})).unwrap();
    let got = lines(&s, &HashSet::new());
    assert_eq!((got[0].as_str(), got[3].as_str()), ("Intro (4)", "  Code @36 “last”"), "{got:?}");
    // Moving the second scene before the first moves its rows with it.
    s.execute("scene.move_up", &json!({"scene": 1})).unwrap();
    let got = lines(&s, &HashSet::new());
    assert_eq!((got[0].as_str(), got[2].as_str()), ("Credits (1)", "Intro (4)"), "{got:?}");
    // A script that is typed appears, and one cleared by typing nothing goes.
    let n = got.len();
    script(&mut s, None, top, 0, "play();");
    assert_eq!(lines(&s, &HashSet::new()).len(), n, "the keyframe at frame 1 already had one");
    s.execute("script.set", &json!({"layer": top, "frame": 0, "text": " "})).unwrap();
    assert_eq!(lines(&s, &HashSet::new()).len(), n - 1);
}

// ----- the panel, driven as a person does ----------------------------------------------------

pub(crate) struct Ui {
    pub(crate) app: App,
    ctx: egui::Context,
    /// The accessibility tree of the last frame.
    pub(crate) nodes: HashMap<NodeId, Node>,
    pub(crate) focus: Option<NodeId>,
}

pub(crate) fn open_panel(session: Session) -> Ui {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = App::with_context(&ctx, session, Some(std::path::PathBuf::from("unused.png")));
    crate::actions_panel::open(&mut app);
    let mut ui = Ui { app, ctx, nodes: HashMap::new(), focus: None };
    ui.app.run("scene.select", json!({"scene": 0}));
    ui.settle();
    ui
}

impl Ui {
    pub(crate) fn frame(&mut self, events: Vec<Event>) {
        let mut all = vec![Event::ModifiersChanged(Modifiers::NONE)];
        all.extend(events);
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 940.0))), events: all, ..Default::default() };
        let mut out = self.ctx.run_ui(input, |ui| self.app.frame(ui));
        out.textures_delta.clear();
        if let Some(update) = out.platform_output.accesskit_update {
            self.nodes = update.nodes.into_iter().collect();
            self.focus = Some(update.focus);
        }
    }

    pub(crate) fn settle(&mut self) {
        for _ in 0..4 {
            self.frame(Vec::new());
        }
    }

    /// The tree's rows top down, as a screen reader meets them.
    pub(crate) fn items(&self) -> Vec<(NodeId, String, Node)> {
        let mut v: Vec<(NodeId, String, Node)> = self.nodes.iter().filter(|(_, n)| n.role() == Role::TreeItem).filter_map(|(id, n)| Some((*id, n.label()?.to_string(), n.clone()))).collect();
        v.sort_by_key(|(_, _, n)| n.position_in_set());
        v
    }

    pub(crate) fn row(&self, contains: &str) -> NodeId {
        self.items().into_iter().find(|(_, l, _)| l.contains(contains)).map(|(id, ..)| id).unwrap_or_else(|| panic!("no row with {contains:?} in {:?}", self.items().iter().map(|r| r.1.clone()).collect::<Vec<_>>()))
    }

    pub(crate) fn selected(&self) -> Vec<String> {
        self.items().into_iter().filter(|(_, _, n)| n.is_selected() == Some(true)).map(|(_, l, _)| l).collect()
    }

    pub(crate) fn editor(&self) -> Option<String> {
        self.nodes.values().find(|n| n.role() == Role::MultilineTextInput && n.label() == Some("Frame script")).and_then(|n| n.value().map(str::to_string))
    }

    pub(crate) fn act(&mut self, id: NodeId, action: Action) {
        self.frame(vec![Event::AccessKitActionRequest(ActionRequest { action, target_tree: TreeId::ROOT, target_node: id, data: None })]);
        self.settle();
    }

    pub(crate) fn press(&mut self, key: Key, modifiers: Modifiers) {
        self.frame(vec![Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers }]);
        self.frame(vec![Event::Key { key, physical_key: Some(key), pressed: false, repeat: false, modifiers }]);
        self.settle();
    }

    pub(crate) fn focused_label(&self) -> Option<String> {
        self.focus.and_then(|id| self.nodes.get(&id)).and_then(|n| n.label().map(str::to_string))
    }

    /// Puts the editor's selection at character indices `(anchor, primary)` for the next key.
    pub(crate) fn editor_select(&mut self, anchor: usize, primary: usize) {
        self.app.script_nav.caret = Some((anchor, primary));
        let Some(id) = self.app.script_nav.editor else { return };
        crate::code_editor::set_cursor(&self.ctx, id, anchor, primary);
    }

    /// The editor's selection, `(anchor, primary)`.
    pub(crate) fn editor_range(&self) -> Option<(usize, usize)> {
        let id = self.app.script_nav.editor?;
        crate::code_editor::cursor_range(&self.ctx, id)
    }
}

#[test]
fn the_tree_is_exposed_with_roles_levels_and_state_and_the_highlight_follows_the_timeline() {
    let mut ui = open_panel(movie());
    let tree = ui.nodes.values().find(|n| n.role() == Role::Tree).expect("the tree has a node");
    assert_eq!(tree.label(), Some("Scripts in this document"));
    let items = ui.items();
    assert!(items[0].1.starts_with("Scene 1 · 4 scripts"), "a group's name starts with what is drawn: {:?}", items[0].1);
    assert_eq!((items[0].2.level(), items[0].2.is_expanded()), (Some(1), Some(true)));
    let show = items.iter().find(|(_, l, _)| l.contains("“show”")).expect("a script row");
    assert_eq!(show.2.level(), Some(2));
    assert!(show.2.is_expanded().is_none(), "a script is not expandable");
    let symbol_script = items.iter().find(|(_, l, _)| l.ends_with("frame 13")).expect("a symbol's script row");
    assert_eq!(symbol_script.2.level(), Some(3), "symbols are a level down, under the Symbols group");
    // The highlighted row is the script the timeline is on; it moves with the playhead and layer.
    assert_eq!(ui.selected().len(), 1, "the playhead is on the first script: {:?}", ui.selected());
    assert!(ui.selected()[0].contains("“menu”"));
    let top = ui.app.s.timeline().layers[0].id.0;
    ui.app.run("layer.select", json!({"layer": top}));
    ui.app.run("timeline.goto", json!({"frame": 1}));
    ui.settle();
    assert_eq!(ui.selected().len(), 1, "{:?}", ui.selected());
    assert!(ui.selected()[0].contains("“show”"));
    ui.app.run("timeline.goto", json!({"frame": 20}));
    ui.settle();
    assert!(ui.selected()[0].contains("“show”"), "a frame inside the keyframe's span is in that keyframe: {:?}", ui.selected());
    // A script typed in the editor adds its row at once.
    let before = ui.items().len();
    ui.app.run("timeline.goto", json!({"frame": 30}));
    ui.app.run("timeline.insert_keyframe", json!({}));
    ui.app.run("script.set", json!({"text": "gotoAndStop(1);"}));
    ui.settle();
    assert_eq!(ui.items().len(), before + 1);
    assert!(ui.selected()[0].contains("frame 31"), "and the new script is the one shown: {:?}", ui.selected());
}

#[test]
fn choosing_a_row_goes_to_its_scene_or_symbol_and_shows_the_script() {
    let mut ui = open_panel(movie());
    // A script in the second scene.
    let end = ui.row("“end”");
    ui.act(end, Action::Click);
    assert_eq!((ui.app.s.scene, ui.app.s.frame), (1, 4), "the scene opens and the playhead goes to the frame");
    assert_eq!(ui.app.s.layer, ui.app.s.timeline().layers[0].id, "its layer is the active one");
    assert!(ui.app.frame_sel.is_some_and(|f| f.frames() == (4, 4)), "the frame is selected in the timeline");
    assert!(ui.app.s.editing.is_empty());
    assert_eq!(ui.editor().as_deref(), Some("stop();"), "the editor shows it");
    assert_eq!(ui.selected().len(), 1, "and its row is the highlighted one");
    // A script in a symbol that is placed nowhere: the symbol is entered.
    let loose = ui.app.s.doc.library.iter().find(|x| x.name == "Loose").map(|x| x.id).expect("the unplaced symbol");
    let items = ui.items();
    let group = items.iter().position(|(_, l, _)| l.starts_with("Loose")).expect("its group");
    ui.act(items[group + 1].0, Action::Click);
    assert_eq!(ui.app.s.editing_symbol(), Some(loose), "the symbol is entered");
    assert_eq!(ui.app.s.frame, 0);
    assert_eq!(ui.editor().as_deref(), Some("trace(1);"), "the editor shows the script of the symbol");
    assert_eq!(ui.selected().len(), 1);
    // A script of the first scene leaves the symbol again.
    ui.act(ui.row("“show”"), Action::Click);
    assert_eq!((ui.app.s.scene, ui.app.s.frame, ui.app.s.editing.len()), (0, 1, 0));
    assert_eq!(ui.editor().as_deref(), Some("stop();"));
    // A group opens and closes by click, and says so.
    let scene = ui.row("Scene 1");
    ui.act(scene, Action::Click);
    assert_eq!(ui.nodes[&ui.row("Scene 1")].is_expanded(), Some(false));
    assert!(!ui.items().iter().any(|(_, l, _)| l.contains("“show”")), "its scripts are folded away");
}

#[test]
fn the_keyboard_walks_the_tree_folds_groups_and_moves_to_the_editor_and_back() {
    let mut ui = open_panel(movie());
    // The tree is one Tab stop: the row of the script being shown.
    let menu = ui.items()[1].1.clone();
    assert!(menu.contains("“menu”"), "{menu}");
    ui.act(ui.row("“menu”"), Action::Focus);
    assert_eq!(ui.focused_label().as_deref(), Some(menu.as_str()));
    ui.press(Key::ArrowUp, Modifiers::NONE);
    let group = ui.focused_label().expect("focus moved");
    assert!(group.starts_with("Scene 1"), "Up goes to the row above: {group}");
    ui.press(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(ui.focused_label().as_deref(), Some(menu.as_str()), "Down goes back");
    // Left on a script goes to its group, and folds it; Right opens it; on an open group it goes in.
    ui.press(Key::ArrowLeft, Modifiers::NONE);
    assert_eq!(ui.focused_label().as_deref(), Some(group.as_str()), "Left on a script goes to its group");
    let open = ui.items().len();
    ui.press(Key::ArrowLeft, Modifiers::NONE);
    assert!(ui.items().len() < open, "Left on an open group folds it");
    assert_eq!(ui.nodes[&ui.row("Scene 1")].is_expanded(), Some(false), "and the group says so");
    assert_eq!(ui.focused_label().as_deref(), Some(group.as_str()), "the focus stays on the group");
    ui.press(Key::ArrowRight, Modifiers::NONE);
    assert_eq!(ui.items().len(), open, "Right opens it");
    ui.press(Key::ArrowRight, Modifiers::NONE);
    assert_eq!(ui.focused_label().as_deref(), Some(menu.as_str()), "Right on an open group goes into it");
    // Enter on a script shows it and puts the keyboard in the editor; Alt+F9 goes back and forth.
    ui.press(Key::ArrowDown, Modifiers::NONE);
    let next = ui.focused_label().expect("a row");
    assert!(next.contains("“show”"), "{next}");
    ui.press(Key::Enter, Modifiers::NONE);
    assert_eq!(ui.focused_label().as_deref(), Some("Frame script"), "the editor has the focus after a script was chosen");
    assert_eq!(ui.app.s.frame, 1, "the playhead is on the script's frame");
    ui.press(Key::F9, Modifiers::ALT);
    assert_eq!(ui.focused_label().as_deref(), Some(next.as_str()), "Alt+F9 from the editor returns to the tree, on the script shown");
    ui.press(Key::F9, Modifiers::ALT);
    assert_eq!(ui.focused_label().as_deref(), Some("Frame script"), "and from the tree to the editor");
}

#[test]
fn down_reaches_rows_below_the_visible_window_and_the_list_scrolls_with_it() {
    let mut s = movie();
    s.execute("scene.select", &json!({"scene": 0})).unwrap();
    let top = s.doc.timeline(0).layers[0].id.0;
    s.execute("layer.select", &json!({"layer": top})).unwrap();
    for frame in 40..80 {
        s.execute("timeline.goto", &json!({"frame": frame})).unwrap();
        s.execute("timeline.insert_keyframe", &json!({})).unwrap();
        script(&mut s, None, top, frame, "stop();");
    }
    s.execute("timeline.goto", &json!({"frame": 0})).unwrap();
    let mut ui = open_panel(s);
    ui.act(ui.row("“menu”"), Action::Focus);
    assert!(ui.focused_label().is_some_and(|l| l.contains("“menu”")), "the row has the focus first: {:?}", ui.focused_label());
    let mut at = String::new();
    for step in 0..30 {
        ui.press(Key::ArrowDown, Modifiers::NONE);
        let now = ui.focused_label().unwrap_or_else(|| panic!("the focus is on a row after {step} presses; it was on {at:?} (focus {:?} {:?}, rows {})", ui.focus, ui.focus.and_then(|f| ui.nodes.get(&f)).map(|n| (n.role(), n.label().map(str::to_string), n.bounds())), ui.items().len()));
        assert_ne!(now, at, "Down moved on");
        at = now;
    }
    assert!(at.contains("frame 6"), "{at}: thirty rows down, past what a window of the list shows");
}
