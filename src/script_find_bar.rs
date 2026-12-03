//! The find and replace bar in the Actions panel (#728): **Cmd/Ctrl+F** with the keyboard in
//! the script editor, or **Edit › Find in Script**, opens it above the code. It finds in the one
//! script the panel is showing (`script.find_in`), highlights every match in the code with the
//! current one set apart, and says which match that is. Next and Previous wrap (`script.find_next`
//! and `script.find_prev`). The options are match case, whole word and regular expression; a
//! pattern that isn't one is reported in the bar, where nothing was found, never as a crash.
//!
//! **Replace mode** adds the replacement field and **Replace** (one match, then on to the next)
//! and **Replace All** (every match, one undo step, the count said in the status line and in a
//! live region). A script left blank is cleared. **Find in Scripts** opens the window that
//! searches every script (`script.find`, #729).
//!
//! Escape closes the bar and puts the keyboard back in the code.

use crate::a11y::Named;
use crate::app::App;
use crate::code_editor::Mark;
use crate::theme::{T, Type, font, text};
use anicraft_engine::find::TextOptions;
use anicraft_engine::StateId;
use egui::accesskit::Live;
use egui::{Key, Modifiers};
use serde_json::{Value, json};

/// The bar's fields and the search its last frame made (view state, not saved).
#[derive(Default)]
pub struct State {
    pub open: bool,
    /// Put the keyboard in the Find field on the next frame.
    pub focus_find: bool,
    /// Put the keyboard in the Replace field on the next frame.
    pub focus_replace: bool,
    pub text: String,
    pub replacement: String,
    /// Show the replacement field and its buttons.
    pub replacing: bool,
    pub opts: TextOptions,
    /// The current match, an index into the search's list.
    pub current: Option<usize>,
    /// What the last replace did: shown, and announced, until the query changes.
    notice: Option<String>,
    search: Option<Search>,
}

/// A search and what it was made for: the query and the document's state.
struct Search {
    key: QueryKey,
    /// The matches in the current script, or why the text isn't a pattern.
    result: Result<Vec<Match>, String>,
}

#[derive(Clone, PartialEq, Eq)]
struct QueryKey {
    params: String,
    state: StateId,
}

/// One match: its first and last character in the script (as the document keeps it) and in the
/// text the editor shows, where a file's CR LF reads as one line break.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Match {
    raw_start: usize,
    start: usize,
    end: usize,
}

impl State {
    /// Whether there is something to look for.
    fn ready(&self) -> bool {
        !self.text.is_empty()
    }

    /// The matches of the last search, or `None` while the pattern is not one or nothing is typed.
    fn matches(&self) -> Option<&[Match]> {
        match &self.search {
            Some(Search { result: Ok(list), .. }) => Some(list),
            _ => None,
        }
    }

    /// The query, as `script.find_in` and its steps take it: the script to search, and what.
    fn params(&self, base: &Value) -> Value {
        let mut p = base.clone();
        p["text"] = json!(self.text);
        p["match_case"] = json!(self.opts.match_case);
        p["whole_word"] = json!(self.opts.whole_word);
        p["regex"] = json!(self.opts.regex);
        p
    }
}

/// **Edit › Find in Script** and Cmd/Ctrl+F: the bar above the code, the Find field ready.
pub fn open(app: &mut App) {
    crate::actions_panel::open(app);
    app.script_bar.open = true;
    app.script_bar.focus_find = true;
}

/// Draws the bar when it is open. `base` names the script (`symbol`/`layer`/`frame`), `raw` is
/// its text as the document keeps it, and `edited` the text the editor will draw this frame.
pub fn show(app: &mut App, ui: &mut egui::Ui, base: &Value, editor: egui::Id, raw: &str, edited: &mut String) {
    if !app.script_bar.open {
        return;
    }
    // The bar may run a command, which needs the whole app: its own state is taken out first.
    let mut st = std::mem::take(&mut app.script_bar);
    st.bar(app, ui, base, editor, raw, edited);
    app.script_bar = st;
}

/// What a click in the bar asked for, acted on after its fields are done borrowing the state.
#[derive(Clone, Copy)]
enum Act {
    Next,
    Previous,
    Replace,
    ReplaceAll,
    FindInScripts,
    Close,
}

impl State {
    fn bar(&mut self, app: &mut App, ui: &mut egui::Ui, base: &Value, editor: egui::Id, raw: &str, edited: &mut String) {
        // Escape closes the bar and gives the keyboard back to the code.
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.close(ui, editor);
            return;
        }
        self.refresh(app, base, raw);
        let mut act = None;
        let mut enter = false;
        ui.separator();
        egui::Frame::NONE.fill(T.panel_alt).inner_margin(egui::Margin::symmetric(6, 4)).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(text(Type::Label, tr!("Find")));
                let r = ui.add(egui::TextEdit::singleline(&mut self.text).desired_width(crate::theme::fit(ui, 220.0)).hint_text(tr!("Text to find")).font(font(Type::Body))).named(tr!("Find"));
                if self.focus_find {
                    r.request_focus();
                    self.focus_find = false;
                }
                if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    enter = true;
                }
                let next = self.ready() && self.matches().is_some_and(|m| !m.is_empty());
                if ui.add_enabled(next, egui::Button::new(tr!("Previous"))).on_hover_text(tr!("Go to the previous match")).named(tr!("Previous match")).clicked() {
                    act = Some(Act::Previous);
                }
                if ui.add_enabled(next, egui::Button::new(tr!("Next"))).on_hover_text(tr!("Go to the next match")).named(tr!("Next match")).clicked() {
                    act = Some(Act::Next);
                }
                let (count, error) = self.summary();
                let colour = if error { T.error } else { T.text_dim };
                let r = ui.add(egui::Label::new(text(Type::Data, count).color(colour)).truncate());
                // Screen readers hear the count as it changes, without moving focus.
                ui.ctx().accesskit_node_builder(r.id, |n| n.set_live(Live::Polite));
                if let Some(notice) = &self.notice {
                    let r = ui.add(egui::Label::new(text(Type::Caption, notice).color(T.ok)).truncate());
                    ui.ctx().accesskit_node_builder(r.id, |n| n.set_live(Live::Polite));
                }
            });
            ui.horizontal_wrapped(|ui| {
                crate::theme::checkbox(ui, &mut self.opts.match_case, tr!("Match case"));
                crate::theme::checkbox(ui, &mut self.opts.whole_word, tr!("Whole word"));
                crate::theme::checkbox(ui, &mut self.opts.regex, tr!("Regular expression")).on_hover_text(tr!("A pattern such as h.llo or \\d+ (Rust regex syntax; runs in linear time)"));
                ui.separator();
                crate::theme::checkbox(ui, &mut self.replacing, tr!("Replace mode"));
                if ui.button(tr!("Find in Scripts")).on_hover_text(tr!("Search and replace in every script in the document")).clicked() {
                    act = Some(Act::FindInScripts);
                }
                if ui.button(tr!("Close")).on_hover_text(tr!("Close the find bar (Esc)")).clicked() {
                    act = Some(Act::Close);
                }
            });
            if self.replacing {
                ui.horizontal_wrapped(|ui| {
                    ui.label(text(Type::Label, tr!("Replace with")));
                    let r = ui.add(egui::TextEdit::singleline(&mut self.replacement).desired_width(crate::theme::fit(ui, 220.0)).font(font(Type::Body))).named(tr!("Replace with"));
                    if self.focus_replace {
                        r.request_focus();
                        self.focus_replace = false;
                    }
                    if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        act = Some(Act::Replace);
                    }
                    let any = self.ready() && self.matches().is_some_and(|m| !m.is_empty());
                    if ui.add_enabled(any, egui::Button::new(tr!("Replace"))).on_hover_text(tr!("Replace the current match, then go to the next")).clicked() {
                        act = Some(Act::Replace);
                    }
                    if ui.add_enabled(any, egui::Button::new(tr!("Replace All"))).on_hover_text(tr!("Replace every match in this script, as one step you can undo")).clicked() {
                        act = Some(Act::ReplaceAll);
                    }
                });
            }
        });
        if enter {
            act = Some(Act::Next);
        }
        match act {
            Some(Act::Next) => self.step(app, base, true),
            Some(Act::Previous) => self.step(app, base, false),
            Some(Act::Replace) => self.replace(app, base, true, raw, edited),
            Some(Act::ReplaceAll) => self.replace(app, base, false, raw, edited),
            Some(Act::FindInScripts) => crate::script_find::open(app),
            Some(Act::Close) => self.close(ui, editor),
            None => {}
        }
    }

    fn close(&mut self, ui: &egui::Ui, editor: egui::Id) {
        self.open = false;
        ui.ctx().memory_mut(|m| m.request_focus(editor));
    }

    /// The count, and whether it is an error: "Match 2 of 5", "No matches", or why the pattern
    /// isn't one.
    fn summary(&self) -> (String, bool) {
        if !self.ready() {
            return (tr!("Type to find in this script").to_string(), false);
        }
        match &self.search {
            Some(Search { result: Err(e), .. }) => (e.clone(), true),
            Some(Search { result: Ok(list), .. }) if list.is_empty() => (tr!("No matches").to_string(), false),
            Some(Search { result: Ok(list), .. }) => {
                let i = self.current.unwrap_or(0).min(list.len() - 1);
                (tr!("Match {n} of {total}", n = i + 1, total = list.len()), false)
            }
            None => (tr!("Type to find in this script").to_string(), false),
        }
    }

    /// Searches again when the query or the document changed, and keeps the current match on a
    /// match (the first when the query changed).
    fn refresh(&mut self, app: &mut App, base: &Value, raw: &str) {
        if !self.ready() {
            self.search = None;
            self.current = None;
            return;
        }
        let p = self.params(base);
        let key = QueryKey { params: p.to_string(), state: app.s.state };
        if self.search.as_ref().is_some_and(|s| s.key == key) {
            return;
        }
        let query_changed = self.search.as_ref().is_none_or(|s| s.key.params != key.params);
        let result = match app.s.execute("script.find_in", &p) {
            Ok(v) => Ok(parse_matches(&v, raw)),
            // The engine's English, translated when a catalog has that exact message.
            Err(e) => Err(crate::i18n::t_dyn(&e.to_string()).into_owned()),
        };
        let len = result.as_ref().map_or(0, Vec::len);
        self.search = Some(Search { key, result });
        if query_changed {
            self.notice = None;
            self.current = (len > 0).then_some(0);
        } else if len == 0 {
            self.current = None;
        } else {
            self.current = Some(self.current.unwrap_or(0).min(len - 1));
        }
    }

    /// Next or Previous: the commands say which match follows, wrapping round.
    fn step(&mut self, app: &mut App, base: &Value, forward: bool) {
        let at = self.current.and_then(|i| self.matches().and_then(|m| m.get(i))).map(|m| m.raw_start);
        let mut p = self.params(base);
        if let Some(at) = at {
            p["at"] = json!(at);
        }
        let id = if forward { "script.find_next" } else { "script.find_prev" };
        if let Ok(v) = app.s.execute(id, &p)
            && let Some(i) = v["index"].as_u64().and_then(|n| usize::try_from(n).ok())
        {
            self.current = Some(i);
        }
    }

    /// Replace the current match (`current`) or every match, as one undo step; the editor shows
    /// the new text this frame, so the next keystroke doesn't write the old text back.
    fn replace(&mut self, app: &mut App, base: &Value, current: bool, raw: &str, edited: &mut String) {
        let only = if current { self.current.and_then(|i| self.matches().and_then(|m| m.get(i))).map(|m| m.raw_start) } else { None };
        if current && only.is_none() {
            return;
        }
        let mut p = self.params(base);
        p["replacement"] = json!(self.replacement);
        if let Some(at) = only {
            p["at"] = json!(at);
        }
        let Some(v) = app.perform("script.replace_in", p) else { return };
        let n = v["replaced"].as_u64().unwrap_or(0);
        let notice = if v["cleared"] == true {
            trn!("Replaced {n} match and cleared the script", "Replaced {n} matches and cleared the script", n)
        } else {
            trn!("Replaced {n} match", "Replaced {n} matches", n)
        };
        // The document's text now; the search below is made against it, and the editor shows it
        // with a file's CR LF read as one line break, as the panel does.
        let now = v["text"].as_str().unwrap_or(raw).to_string();
        *edited = if now.contains('\r') { now.replace("\r\n", "\n") } else { now.clone() };
        self.search = None;
        self.current = None;
        self.refresh(app, base, &now);
        // Replace goes on to the first match past what it wrote, and back to the top when there
        // is none; Replace All starts at the top. The command says where the replacement ended.
        let after = v["after"].as_u64().and_then(|n| usize::try_from(n).ok());
        self.current = match self.matches() {
            Some(m) if !m.is_empty() => Some(if current { after.and_then(|a| m.iter().position(|m| m.raw_start >= a)).unwrap_or(0) } else { 0 }),
            _ => None,
        };
        // After the search, which would clear a notice for a new query.
        self.notice = Some(notice);
    }

    /// The matches as the editor marks them: byte offsets in the text it shows, and which one is
    /// the current match.
    pub fn marks(&self, shown: &str) -> (Vec<Mark>, Option<usize>) {
        let Some(list) = self.matches() else { return (Vec::new(), None) };
        let marks = marks_for(shown, list);
        let current = self.current.filter(|i| *i < marks.len());
        (marks, current)
    }
}

/// The matches of `script.find_in`, in the text the editor shows.
fn parse_matches(v: &Value, raw: &str) -> Vec<Match> {
    let Some(list) = v["matches"].as_array() else { return Vec::new() };
    let mut starts = Vec::with_capacity(list.len());
    let mut positions = Vec::with_capacity(list.len() * 2);
    for m in list {
        let (Some(start), Some(end)) = (m["start"].as_u64().and_then(|n| usize::try_from(n).ok()), m["end"].as_u64().and_then(|n| usize::try_from(n).ok())) else { continue };
        starts.push(start);
        positions.push(start);
        positions.push(end);
    }
    let shown = shown_positions(raw, &positions);
    starts.into_iter().enumerate().map(|(i, raw_start)| Match { raw_start, start: shown[i * 2], end: shown[i * 2 + 1] }).collect()
}

/// The index of each of `positions` (character counts in `raw`, ascending) in the text the editor
/// shows, where a file's CR LF reads as one line break. Both characters of a CR LF map to the
/// same index, the one the break has in the shown text.
pub(crate) fn shown_positions(raw: &str, positions: &[usize]) -> Vec<usize> {
    let mut out = Vec::with_capacity(positions.len());
    let (mut at, mut removed) = (0usize, 0usize);
    let mut chars = raw.chars().peekable();
    for &want in positions {
        while at < want {
            let Some(c) = chars.next() else { break };
            // A CR followed by LF is the one character the shown text doesn't have.
            if c == '\r' && chars.peek() == Some(&'\n') {
                removed += 1;
            }
            at += 1;
        }
        out.push(want.saturating_sub(removed));
    }
    out
}

/// The byte offsets of the (sorted, non-overlapping) matches in `shown`, walked in one pass.
fn marks_for(shown: &str, list: &[Match]) -> Vec<Mark> {
    let mut out = Vec::with_capacity(list.len());
    let mut at = 0usize;
    let mut bytes = shown.char_indices().map(|(b, _)| b).chain(std::iter::once(shown.len()));
    let mut byte = bytes.next().unwrap_or(0);
    for m in list {
        let (start, end) = (m.start.max(at), m.end.max(at));
        while at < start {
            byte = bytes.next().unwrap_or(shown.len());
            at += 1;
        }
        let from = byte;
        while at < end {
            byte = bytes.next().unwrap_or(shown.len());
            at += 1;
        }
        out.push(Mark { start: from, end: byte });
    }
    out
}
