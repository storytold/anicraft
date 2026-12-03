//! A monospace code editor for the Actions panel's script view: egui's multiline `TextEdit`
//! with syntax colouring, a line-number gutter that marks problem lines, and a scroll area of
//! its own. The editor is a widget with a small builder API so later script-editor work (folding,
//! editing aids, status) can grow it without the panel knowing the details.
//!
//! Its view options (#725) are the artist's, set from View › Word Wrap, Show Invisible
//! Characters and Line Numbers: long lines wrap at word boundaries inside the editor or run
//! past its edge and scroll sideways, spaces, tabs and line ends show as faint marks over the
//! text (never in it), and the line-number gutter can go, giving the code its width. The gutter
//! numbers the script's logical lines only: a wrapped line's continuation rows carry no number.
//!
//! Colouring comes from the pure scanner in [`anicraft_engine::doc::actions::as3::highlight`];
//! this module only maps its kinds to theme roles. Spans are cached per editor and source text,
//! so a long script is scanned when it changes, not on every frame.

use crate::a11y::Named;
use crate::theme::{T, Type, font};
use anicraft_engine::doc::actions::as3::highlight::{self, Kind, Span};
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use std::collections::BTreeSet;
use std::sync::Arc;

/// Space above the first line of the editor and its numbers.
const MARGIN: i8 = 4;
/// The editor's height at least, so a short window still shows a few lines.
const MIN_HEIGHT: f32 = 120.0;
/// The editor's height when the panel gives it no bound (it sits in a scroll area).
const UNBOUNDED_HEIGHT: f32 = 320.0;
/// The room the editor keeps inside its frame, left and right of the text.
const PAD_X: f32 = 6.0;
/// The narrowest code area an editor gives itself (a very narrow panel still shows code).
const MIN_CODE_W: f32 = 24.0;

/// A span of the code marked by the find bar: byte offsets in the text shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    pub start: usize,
    pub end: usize,
}

/// A code editor: the text, its line numbers and syntax colouring.
pub struct CodeEditor<'a> {
    id: egui::Id,
    text: &'a mut String,
    name: String,
    hint: String,
    problems: Option<&'a BTreeSet<u32>>,
    rows: usize,
    marks: &'a [Mark],
    current: Option<usize>,
    /// A 1-based line to bring into view after the code is drawn (Go to Line, a problem).
    scroll_to: Option<u32>,
    /// View › Word Wrap: long lines wrap at word boundaries inside the editor.
    word_wrap: bool,
    /// View › Show Invisible Characters: spaces, tabs and line ends show as faint marks.
    invisibles: bool,
    /// View › Line Numbers: the gutter beside the code shows.
    line_numbers: bool,
}

impl<'a> CodeEditor<'a> {
    /// An editor for `text`, with `id` kept for its cursor and selection (the same id lets a
    /// problem link move the caret there).
    pub fn new(id: egui::Id, text: &'a mut String) -> Self {
        Self {
            id,
            text,
            name: String::new(),
            hint: String::new(),
            problems: None,
            rows: 12,
            marks: &[],
            current: None,
            scroll_to: None,
            word_wrap: false,
            invisibles: false,
            line_numbers: true,
        }
    }

    /// Scroll the editor so that 1-based `line` is in view, when a command moved the caret
    /// there (Go to Line, or a problem in the status above the code).
    pub fn scroll_to(mut self, line: Option<u32>) -> Self {
        self.scroll_to = line;
        self
    }

    /// The find bar's matches, highlighted behind the code, `current` of them set apart.
    pub fn marks(mut self, marks: &'a [Mark], current: Option<usize>) -> Self {
        self.marks = marks;
        self.current = current;
        self
    }

    /// The name a screen reader says.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    /// The text shown while the script is empty.
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = hint.into();
        self
    }

    /// The 1-based lines whose number is marked as a problem.
    pub fn problems(mut self, lines: &'a BTreeSet<u32>) -> Self {
        self.problems = Some(lines);
        self
    }

    /// How many rows the editor asks for at least (it also fills the height left).
    pub fn rows(mut self, rows: usize) -> Self {
        self.rows = rows.max(1);
        self
    }

    /// View › Word Wrap: wrap long lines at word boundaries inside the editor's width.
    pub fn word_wrap(mut self, on: bool) -> Self {
        self.word_wrap = on;
        self
    }

    /// View › Show Invisible Characters: marks for spaces, tabs and line ends.
    pub fn invisibles(mut self, on: bool) -> Self {
        self.invisibles = on;
        self
    }

    /// View › Line Numbers: the line-number gutter beside the code.
    pub fn line_numbers(mut self, on: bool) -> Self {
        self.line_numbers = on;
        self
    }

    /// Shows the editor and returns its response (`changed` when the text was edited).
    pub fn show(self, ui: &mut egui::Ui) -> egui::Response {
        let Self { id, text, name, hint, problems, rows, marks, current, scroll_to, word_wrap, invisibles, line_numbers } = self;
        let lines = text.split('\n').count().max(1);
        // The code fills the height left in the panel, so a bigger window shows more of it.
        // Inside a scroll area the height left is unbounded: then a fixed height, as before.
        let left = ui.available_height();
        let height = if left.is_finite() { left.max(MIN_HEIGHT) } else { UNBOUNDED_HEIGHT };
        let spans = spans_for(ui, id, text);
        let code = font(Type::Path);
        let mut response = None;
        egui::ScrollArea::both()
            .id_salt(id.with("scroll"))
            .max_height(height)
            .min_scrolled_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    let digits = lines.to_string().len().max(2);
                    let room = ui.available_width();
                    let spacing = if line_numbers { ui.spacing().item_spacing.x } else { 0.0 };
                    let gutter_w = if line_numbers { gutter_width(ui, digits, &code) } else { 0.0 };
                    let code_room = (room - gutter_w - spacing).max(MIN_CODE_W);
                    // Where the text wraps: the editor's inner width when wrapping, otherwise
                    // nowhere (its longest line sets the width the scroll area scrolls over).
                    let wrap = if word_wrap { (code_room - 2.0 * PAD_X).max(1.0) } else { f32::INFINITY };
                    // Laid out once here: the gutter has to know which rows continue a wrapped
                    // line, and the marks in the margins need each character's place.
                    let galley = ui.fonts_mut(|f| f.layout_job(layout_job(text.as_str(), &spans, &code, wrap, marks, current)));
                    if line_numbers {
                        gutter(ui, &galley, digits, problems);
                    }
                    let width = if word_wrap { code_room } else { (galley.rect.width() + 2.0 * PAD_X).max(code_room) };
                    let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, _wrap: f32| {
                        let job = layout_job(buf.as_str(), &spans, &code, wrap, marks, current);
                        ui.fonts_mut(|f| f.layout_job(job))
                    };
                    let mut made = None;
                    ui.allocate_ui_with_layout(egui::vec2(width, height), egui::Layout::top_down(egui::Align::Min), |ui| {
                        let mut editor = egui::TextEdit::multiline(text)
                            .id(id)
                            .code_editor()
                            .font(code.clone())
                            .margin(egui::Margin::symmetric(PAD_X as i8, MARGIN))
                            .desired_rows(rows)
                            .min_size(egui::vec2(width, (height - f32::from(MARGIN) * 2.0).max(0.0)))
                            .desired_width(width)
                            .layouter(&mut layouter);
                        if !hint.is_empty() {
                            editor = editor.hint_text(hint.clone());
                        }
                        let r = ui.add(editor);
                        if invisibles && !text.is_empty() {
                            // Laid out anew: typing changed the text this very frame.
                            let marks_galley = ui.fonts_mut(|f| f.layout_job(plain_job(text.as_str(), &code, wrap)));
                            paint_invisibles(ui, r.rect, &marks_galley);
                        }
                        made = Some(if name.is_empty() { r.clone() } else { r.clone().named(&name) });
                        if let Some(line) = scroll_to {
                            // Roughly where that line is: the editor's rows are one text row apart.
                            let row_h = ui.fonts_mut(|f| f.row_height(&code));
                            let top = r.rect.left_top() + egui::vec2(0.0, row_h * line.saturating_sub(1) as f32);
                            ui.scroll_to_rect(egui::Rect::from_min_size(top, egui::vec2(0.0, row_h)), Some(egui::Align::Center));
                        }
                    });
                    response = made;
                });
            });
        response.unwrap_or_else(|| ui.allocate_response(egui::Vec2::ZERO, egui::Sense::hover()))
    }
}

/// The gutter's width: as many digits as the last line needs, in the code's font.
fn gutter_width(ui: &egui::Ui, digits: usize, code: &egui::FontId) -> f32 {
    ui.fonts_mut(|f| f.layout_no_wrap("0".repeat(digits), code.clone(), T.text_faint)).rect.width()
}

/// One entry per visual row of the laid-out code: the number of the logical line it starts, or
/// `None` for a row that continues a wrapped line. A newline always starts a new row, so a row
/// that follows one starts a logical line and any other continuation does not.
fn gutter_rows(galley: &egui::Galley) -> Vec<Option<usize>> {
    let mut out = Vec::with_capacity(galley.rows.len());
    let mut line = 0usize;
    for i in 0..galley.rows.len() {
        let starts_line = i == 0 || galley.rows[i - 1].ends_with_newline;
        if starts_line {
            line += 1;
            out.push(Some(line));
        } else {
            out.push(None);
        }
    }
    out
}

/// The line numbers, right-aligned in a gutter on the same rows as the text: one number per
/// logical line, a blank row for each row a wrapped line continues on, so the numbers stay
/// beside the lines they belong to. Each row takes the height of the code's row, so a wrapped or
/// taller row keeps the numbers in step, and a line holding a problem is in the error colour.
fn gutter(ui: &mut egui::Ui, galley: &egui::Galley, digits: usize, problems: Option<&BTreeSet<u32>>) {
    let code = font(Type::Path);
    let rows = gutter_rows(galley);
    let last = rows.len().saturating_sub(1);
    let mut numbers = LayoutJob::default();
    for (i, row) in rows.iter().enumerate() {
        let (text, color) = match row {
            Some(n) => {
                let color = if problems.is_some_and(|p| p.contains(&(*n as u32))) { T.error } else { T.text_faint };
                (format!("{n:>digits$}"), color)
            }
            // A continuation row: no number, just the blank row the code's wrapped text takes.
            None => (String::new(), T.text_faint),
        };
        let mut part = text;
        if i < last {
            part.push('\n');
        }
        let line_height = galley.rows.get(i).map(|r| r.size.y.max(1.0));
        numbers.append(&part, 0.0, TextFormat { font_id: code.clone(), color, line_height, ..Default::default() });
    }
    ui.vertical(|ui| {
        ui.add_space(f32::from(MARGIN));
        ui.add(egui::Label::new(numbers).selectable(false));
    });
}

/// The source laid out with one colour per span, in the editor's font. If the spans don't match
/// `text` (the buffer changed between the scan and layout), the text is shown plainly rather
/// than coloured from stale ranges.
///
/// `marks` (the find bar's matches, sorted and not overlapping) are drawn behind the code in
/// [`T::accent_dim`], and the one at index `current` in [`T::selection`] with the text in
/// [`T::on_fill`], so every match shows and the one Next and Previous are on stands out.
fn layout_job(text: &str, spans: &[Span], font: &egui::FontId, wrap: f32, marks: &[Mark], current: Option<usize>) -> LayoutJob {
    // As egui's own editor lays text out: trailing spaces keep their room, so typing at the
    // end of a line doesn't shift the text, and a space there has somewhere to show its mark.
    let mut job = LayoutJob { wrap: TextWrapping { max_width: wrap, ..Default::default() }, keep_trailing_whitespace: true, ..Default::default() };
    if !covers(text, spans) {
        job.append(text, 0.0, TextFormat { font_id: font.clone(), color: T.text, ..Default::default() });
        return job;
    }
    let (mut si, mut mi, mut at) = (0usize, 0usize, 0usize);
    while at < text.len() {
        while si < spans.len() && spans[si].end <= at {
            si += 1;
        }
        while mi < marks.len() && marks[mi].end <= at {
            mi += 1;
        }
        let Some(span) = spans.get(si) else { break };
        let mark = marks.get(mi).filter(|m| m.start <= at);
        let mut end = span.end;
        match mark {
            Some(m) => end = end.min(m.end),
            None => {
                if let Some(m) = marks.get(mi) {
                    end = end.min(m.start.max(at));
                }
            }
        }
        if end <= at {
            // A span that doesn't advance (it shouldn't happen): go on rather than loop.
            at = span.end.max(at + 1);
            continue;
        }
        let is_current = mark.is_some() && current == Some(mi);
        let (colour, background) = match mark {
            Some(_) if is_current => (T.on_fill, T.selection),
            Some(_) => (colour(span.kind), T.accent_dim),
            None => (colour(span.kind), egui::Color32::TRANSPARENT),
        };
        if let Some(part) = text.get(at..end) {
            job.append(part, 0.0, TextFormat { font_id: font.clone(), color: colour, background, ..Default::default() });
        }
        at = end;
    }
    // Anything the spans left out (they cover the text, so nothing): shown plainly.
    if at < text.len()
        && let Some(rest) = text.get(at..)
    {
        job.append(rest, 0.0, TextFormat { font_id: font.clone(), color: T.text, ..Default::default() });
    }
    job
}

/// The source as plain text in the editor's font, wrapped the way the editor wraps it. Marks
/// for invisible characters are placed from this: colour never changes where a glyph goes.
fn plain_job(text: &str, font: &egui::FontId, wrap: f32) -> LayoutJob {
    let mut job = LayoutJob::simple(text.to_string(), font.clone(), T.text, wrap);
    job.keep_trailing_whitespace = true;
    job
}

/// What an invisible character is drawn as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invisible {
    /// A space: a small dot in the middle.
    Space,
    /// A tab: an arrow across its width.
    Tab,
    /// A line ending: a small corner mark at the end of the row it closes.
    LineEnd,
}

/// Where the marks for spaces, tabs and line ends go: `origin` is the top-left of the text (the
/// editor's inner corner), and each rect is in the same space. The marks sit over the text, so
/// the script, the caret and the selection keep exactly where they were.
pub fn invisible_marks(galley: &egui::Galley, origin: egui::Pos2) -> Vec<(Invisible, egui::Rect)> {
    let origin = origin.to_vec2();
    let mut out = Vec::new();
    for row in &galley.rows {
        for glyph in &row.glyphs {
            let kind = match glyph.chr {
                ' ' => Some(Invisible::Space),
                '\t' => Some(Invisible::Tab),
                _ => None,
            };
            if let Some(kind) = kind {
                out.push((kind, glyph.logical_rect().translate(origin + row.pos.to_vec2())));
            }
        }
        if row.ends_with_newline {
            let at = origin + row.pos.to_vec2() + egui::vec2(row.size.x, 0.0);
            out.push((Invisible::LineEnd, egui::Rect::from_min_size(at.to_pos2(), egui::vec2(1.0, row.size.y.max(1.0)))));
        }
    }
    out
}

/// Draws the invisible-character marks over the code, in the faint text colour, without
/// touching the text itself.
fn paint_invisibles(ui: &egui::Ui, rect: egui::Rect, galley: &egui::Galley) {
    let inner = rect.shrink2(egui::vec2(PAD_X, f32::from(MARGIN)));
    let painter = ui.painter().with_clip_rect(rect);
    let stroke = egui::Stroke::new(1.0, T.text_faint);
    for (kind, r) in invisible_marks(galley, inner.min) {
        match kind {
            Invisible::Space => {
                painter.circle_filled(r.center(), 0.8, T.text_faint);
            }
            Invisible::Tab => {
                let y = r.center().y;
                let (left, right) = (r.left() + 1.0, r.right() - 2.0);
                painter.line_segment([egui::pos2(left, y), egui::pos2(right, y)], stroke);
                painter.line_segment([egui::pos2(right - 3.0, y - 2.5), egui::pos2(right, y)], stroke);
                painter.line_segment([egui::pos2(right - 3.0, y + 2.5), egui::pos2(right, y)], stroke);
            }
            Invisible::LineEnd => {
                let (x, top) = (r.left(), r.top() + 1.0);
                painter.line_segment([egui::pos2(x, top), egui::pos2(x + 4.0, top)], stroke);
                painter.line_segment([egui::pos2(x + 4.0, top), egui::pos2(x + 4.0, top + 4.0)], stroke);
            }
        }
    }
}

/// Whether `spans` cover `text` exactly, with boundaries on characters.
fn covers(text: &str, spans: &[Span]) -> bool {
    let mut at = 0;
    for span in spans {
        if span.start != at || span.end <= span.start || !text.is_char_boundary(span.start) || !text.is_char_boundary(span.end) {
            return false;
        }
        at = span.end;
    }
    at == text.len()
}

fn colour(kind: Kind) -> egui::Color32 {
    match kind {
        Kind::Plain => T.text,
        Kind::Keyword => T.code_keyword,
        Kind::Builtin => T.code_builtin,
        Kind::String => T.code_string,
        Kind::Comment => T.code_comment,
        Kind::Number => T.code_number,
    }
}

/// The spans of `text`, cached in the UI's memory for this editor until the text changes.
fn spans_for(ui: &egui::Ui, id: egui::Id, text: &str) -> Arc<Vec<Span>> {
    let key = id.with("syntax_spans");
    let hash = hash(text);
    if let Some(cached) = ui.data(|d| d.get_temp::<CachedSpans>(key))
        && cached.hash == hash
    {
        return cached.spans;
    }
    let spans = Arc::new(highlight::spans(text));
    ui.data_mut(|d| d.insert_temp(key, CachedSpans { hash, spans: spans.clone() }));
    spans
}

#[derive(Clone)]
struct CachedSpans {
    hash: u64,
    spans: Arc<Vec<Span>>,
}

/// FNV-1a, only to notice that the text changed; a collision shows the previous colours until
/// the next edit, which is harmless.
fn hash(text: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in text.as_bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::{Invisible, covers, gutter_rows, invisible_marks, layout_job};
    use crate::theme::{T, Type, font};
    use anicraft_engine::doc::actions::as3::highlight;
    use std::sync::Arc;

    /// `text` laid out the way the editor lays it out, at `wrap` points wide.
    fn laid_out(text: &str, wrap: f32) -> Arc<egui::Galley> {
        let ctx = egui::Context::default();
        // Fonts exist only after the context has drawn once.
        let mut out = ctx.run_ui(egui::RawInput::default(), |_| {});
        out.textures_delta.clear();
        let job = layout_job(text, &highlight::spans(text), &font(Type::Path), wrap, &[], None);
        ctx.fonts_mut(|f| f.layout_job(job))
    }

    fn section_colour(job: &egui::text::LayoutJob, needle: &str) -> egui::Color32 {
        let at = job.text.find(needle).expect("the text holds the word");
        let section = job.sections.iter().find(|s| s.byte_range.start.0 <= at && at < s.byte_range.end.0).expect("a section covers it");
        section.format.color
    }

    #[test]
    fn the_text_is_laid_out_unchanged_in_its_syntax_colours() {
        let src = "var n:int = 1; // count";
        let job = layout_job(src, &highlight::spans(src), &font(Type::Path), 200.0, &[], None);
        assert_eq!(job.text, src, "colouring never changes the text");
        assert_eq!(section_colour(&job, "var"), T.code_keyword);
        assert_eq!(section_colour(&job, "int"), T.code_builtin);
        assert_eq!(section_colour(&job, "1"), T.code_number);
        assert_eq!(section_colour(&job, "// count"), T.code_comment);
        assert_eq!(section_colour(&job, "n:"), T.text, "plain names stay in the text colour");
    }

    #[test]
    fn stale_spans_fall_back_to_plain_text() {
        let src = "var n:int = 1;";
        let stale = highlight::spans("something else entirely");
        assert!(!covers(src, &stale));
        let job = layout_job(src, &stale, &font(Type::Path), 200.0, &[], None);
        assert_eq!(job.text, src);
        assert!(job.sections.iter().all(|s| s.format.color == T.text));
    }

    #[test]
    fn find_marks_show_behind_the_code_and_the_current_one_stands_out() {
        let src = "stop(); stop();";
        let marks = [super::Mark { start: 0, end: 4 }, super::Mark { start: 8, end: 12 }];
        let job = layout_job(src, &highlight::spans(src), &font(Type::Path), 200.0, &marks, Some(1));
        assert_eq!(job.text, src, "marking never changes the text");
        let first = job.sections.iter().find(|s| s.byte_range.start.0 == 0).expect("the first match");
        assert_eq!(first.format.background, T.accent_dim, "the first match is marked");
        assert_ne!(first.format.color, T.on_fill, "matches that aren't current keep their syntax colour");
        let current = job.sections.iter().find(|s| s.byte_range.start.0 == 8).expect("the current match");
        assert_eq!((current.format.background, current.format.color), (T.selection, T.on_fill), "the current match is set apart");
        let plain = job.sections.iter().find(|s| (4..=7).contains(&s.byte_range.start.0)).expect("between the matches");
        assert_eq!(plain.format.background, egui::Color32::TRANSPARENT);
    }

    // ----- view options (#725) -----------------------------------------------------------------

    #[test]
    fn a_wrapped_line_numbers_only_its_logical_lines() {
        let text = "var a_very_long_line = 1;\nstop();";
        // Narrow enough that the first line wraps, wide enough for the second not to.
        let narrow = laid_out(text, 100.0);
        let rows = gutter_rows(&narrow);
        assert!(rows.len() > 3, "the long line wrapped onto more rows: {rows:?}");
        let numbered: Vec<usize> = rows.iter().flatten().copied().collect();
        assert_eq!(numbered, [1, 2], "the script has two logical lines: {rows:?}");
        let first = rows.iter().position(|r| *r == Some(2)).expect("line 2");
        assert!(rows[1..first].iter().all(Option::is_none), "the rows a wrapped line continues on carry no number: {rows:?}");
        // Without wrapping each logical line is one row, and each is numbered.
        let wide = laid_out(text, f32::INFINITY);
        assert_eq!(gutter_rows(&wide), [Some(1), Some(2)]);
    }

    #[test]
    fn invisible_characters_get_faint_marks_without_changing_the_text() {
        let text = "a b\tc\nd";
        let galley = laid_out(text, f32::INFINITY);
        assert_eq!(galley.text(), text, "the marks never change the text");
        let marks = invisible_marks(&galley, egui::Pos2::ZERO);
        let kinds: Vec<Invisible> = marks.iter().map(|(k, _)| *k).collect();
        assert_eq!(kinds.iter().filter(|k| **k == Invisible::Space).count(), 1, "{kinds:?}");
        assert_eq!(kinds.iter().filter(|k| **k == Invisible::Tab).count(), 1, "{kinds:?}");
        assert_eq!(kinds.iter().filter(|k| **k == Invisible::LineEnd).count(), 1, "the line break: {kinds:?}");
        // A tab is wider than a space, so its mark spans more room.
        let width = |want: Invisible| marks.iter().find(|(k, _)| *k == want).map(|(_, r)| r.width()).unwrap_or(0.0);
        assert!(width(Invisible::Tab) > width(Invisible::Space));
        // Nothing to mark in text without them.
        assert!(invisible_marks(&laid_out("abc", f32::INFINITY), egui::Pos2::ZERO).is_empty());
        // A space at the end of a line keeps its room, so it has a mark like any other.
        assert!(invisible_marks(&laid_out("x \n", f32::INFINITY), egui::Pos2::ZERO).iter().any(|(k, _)| *k == Invisible::Space));
    }
}
