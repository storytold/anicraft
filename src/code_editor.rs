//! A monospace code editor for the Actions panel's script view: egui's multiline `TextEdit`
//! with syntax colouring, a line-number gutter that marks problem lines, and a scroll area of
//! its own. The editor is a widget with a small builder API so later script-editor work (folding,
//! editing aids, status, wrapping) can grow it without the panel knowing the details.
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
}

impl<'a> CodeEditor<'a> {
    /// An editor for `text`, with `id` kept for its cursor and selection (the same id lets a
    /// problem link move the caret there).
    pub fn new(id: egui::Id, text: &'a mut String) -> Self {
        Self { id, text, name: String::new(), hint: String::new(), problems: None, rows: 12, marks: &[], current: None }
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

    /// Shows the editor and returns its response (`changed` when the text was edited).
    pub fn show(self, ui: &mut egui::Ui) -> egui::Response {
        let Self { id, text, name, hint, problems, rows, marks, current } = self;
        let lines = text.split('\n').count().max(1);
        // The code fills the height left in the panel, so a bigger window shows more of it.
        // Inside a scroll area the height left is unbounded: then a fixed height, as before.
        let left = ui.available_height();
        let height = if left.is_finite() { left.max(MIN_HEIGHT) } else { UNBOUNDED_HEIGHT };
        let spans = spans_for(ui, id, text);
        let mut response = None;
        egui::ScrollArea::both()
            .id_salt(id.with("scroll"))
            .max_height(height)
            .min_scrolled_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    gutter(ui, lines, problems);
                    let code = font(Type::Path);
                    let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
                        let job = layout_job(buf.as_str(), &spans, &code, wrap, marks, current);
                        ui.fonts_mut(|f| f.layout_job(job))
                    };
                    let mut editor = egui::TextEdit::multiline(text)
                        .id(id)
                        .code_editor()
                        .font(code.clone())
                        .margin(egui::Margin::symmetric(6, MARGIN))
                        .desired_rows(rows)
                        .min_size(egui::vec2(0.0, height - f32::from(MARGIN) * 2.0))
                        .desired_width(f32::INFINITY)
                        .layouter(&mut layouter);
                    if !hint.is_empty() {
                        editor = editor.hint_text(hint);
                    }
                    let r = ui.add(editor);
                    response = Some(if name.is_empty() { r } else { r.named(&name) });
                });
            });
        response.unwrap_or_else(|| ui.allocate_response(egui::Vec2::ZERO, egui::Sense::hover()))
    }
}

/// The line numbers, right-aligned in a gutter on the same rows as the text; a line holding a
/// problem is in the error colour.
fn gutter(ui: &mut egui::Ui, lines: usize, problems: Option<&BTreeSet<u32>>) {
    let digits = lines.to_string().len().max(2);
    let code = font(Type::Path);
    let mut numbers = LayoutJob::default();
    for i in 1..=lines {
        let color = if problems.is_some_and(|p| p.contains(&(i as u32))) { T.error } else { T.text_faint };
        let sep = if i < lines { "\n" } else { "" };
        numbers.append(&format!("{i:>digits$}{sep}"), 0.0, TextFormat { font_id: code.clone(), color, ..Default::default() });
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
    let mut job = LayoutJob { wrap: TextWrapping { max_width: wrap, ..Default::default() }, ..Default::default() };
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

/// The editor's selection as `(anchor, primary)` character indices.
pub(crate) fn cursor_range(ctx: &egui::Context, id: egui::Id) -> Option<(usize, usize)> {
    let st = egui::text_edit::TextEditState::load(ctx, id)?;
    let range = st.cursor.char_range()?;
    Some((range.secondary.index.into(), range.primary.index.into()))
}

/// Puts the caret or selection back. `anchor` is the end that stays, `primary` the one that moves.
pub(crate) fn set_cursor(ctx: &egui::Context, id: egui::Id, anchor: usize, primary: usize) {
    let mut st = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
    st.cursor.set_char_range(Some(egui::text::CCursorRange {
        primary: egui::text::CCursor::new(primary),
        secondary: egui::text::CCursor::new(anchor),
        h_pos: None,
    }));
    st.store(ctx, id);
}

fn bare(modifiers: egui::Modifiers) -> bool {
    !modifiers.command && !modifiers.ctrl && !modifiers.alt
}

/// The next key this focused editor wants to handle, without taking it out of the queue.
pub(crate) fn peek_press(ui: &egui::Ui, id: egui::Id) -> Option<crate::code_aids::Press> {
    if ui.memory(|m| m.focused()) != Some(id) {
        return None;
    }
    ui.input(|input| {
        for event in &input.events {
            if let egui::Event::Key { key, pressed: true, modifiers, .. } = event
                && bare(*modifiers)
            {
                match key {
                    egui::Key::Tab => return Some(crate::code_aids::Press::Tab { shift: modifiers.shift }),
                    egui::Key::Enter => return Some(crate::code_aids::Press::Return),
                    _ => {}
                }
            }
        }
        for event in &input.events {
            if let egui::Event::Text(text) = event {
                let mut chars = text.chars();
                if let (Some(ch), None) = (chars.next(), chars.next())
                    && ch != '\n'
                    && ch != '\r'
                {
                    return Some(crate::code_aids::Press::Char(ch));
                }
            }
        }
        None
    })
}

/// Removes the key [`peek_press`] reported, so the text field does not apply it as well.
pub(crate) fn consume_press(ui: &egui::Ui, press: crate::code_aids::Press) {
    ui.input_mut(|input| {
        let mut taken = false;
        input.events.retain(|event| {
            if taken {
                return true;
            }
            let hit = match (press, event) {
                (crate::code_aids::Press::Tab { shift }, egui::Event::Key { key: egui::Key::Tab, pressed: true, modifiers, .. }) => {
                    bare(*modifiers) && modifiers.shift == shift
                }
                (crate::code_aids::Press::Return, egui::Event::Key { key: egui::Key::Enter, pressed: true, modifiers, .. }) => bare(*modifiers),
                (crate::code_aids::Press::Char(ch), egui::Event::Text(text)) => text.chars().eq(std::iter::once(ch)),
                _ => false,
            };
            taken = hit;
            !hit
        });
    });
}

#[cfg(test)]
mod tests {
    use super::{covers, layout_job};
    use crate::theme::{T, Type, font};
    use anicraft_engine::doc::actions::as3::highlight;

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
}
