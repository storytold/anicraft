//! A monospace code editor for the Actions panel's script view: egui's multiline `TextEdit`
//! with syntax colouring, a line-number gutter that marks problem lines, and a scroll area of
//! its own. The editor is a widget with a small builder API so later script-editor work (folding,
//! editing aids, status, wrapping) can grow it without the panel knowing the details.
//!
//! Colouring comes from the pure scanner in [`anicraft_engine::doc::actions::as3::highlight`];
//! this module maps its kinds to theme roles, with the reader's six colour overrides from the
//! script editor's settings over them (#731). Spans are cached per editor and source text, so a
//! long script is scanned when it changes, not on every frame.

use crate::a11y::Named;
use crate::theme::{T, Type, font};
use anicraft_engine::doc::actions::as3::highlight::{self, Kind, Span};
use anicraft_engine::script_settings::{ScriptColours, ScriptSettings};
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use std::collections::BTreeSet;
use std::sync::Arc;

/// Space above the first line of the editor and its numbers.
const MARGIN: i8 = 4;
/// The editor's height at least, so a short window still shows a few lines.
const MIN_HEIGHT: f32 = 120.0;
/// The editor's height when the panel gives it no bound (it sits in a scroll area).
const UNBOUNDED_HEIGHT: f32 = 320.0;

/// A code editor: the text, its line numbers and syntax colouring.
pub struct CodeEditor<'a> {
    id: egui::Id,
    text: &'a mut String,
    name: String,
    hint: String,
    problems: Option<&'a BTreeSet<u32>>,
    rows: usize,
    settings: Option<&'a ScriptSettings>,
}

impl<'a> CodeEditor<'a> {
    /// An editor for `text`, with `id` kept for its cursor and selection (the same id lets a
    /// problem link move the caret there).
    pub fn new(id: egui::Id, text: &'a mut String) -> Self {
        Self { id, text, name: String::new(), hint: String::new(), problems: None, rows: 12, settings: None }
    }

    /// Draws with the reader's script editor settings (#731): font family and size, the six
    /// colour overrides and the editor's background. Without them the theme's own look is used.
    pub fn settings(mut self, settings: &'a ScriptSettings) -> Self {
        self.settings = Some(settings);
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
        let Self { id, text, name, hint, problems, rows, settings } = self;
        let colours = settings.map(|s| s.colours).unwrap_or_default();
        let lines = text.split('\n').count().max(1);
        // The code fills the height left in the panel, so a bigger window shows more of it.
        // Inside a scroll area the height left is unbounded: then a fixed height, as before.
        let left = ui.available_height();
        let height = if left.is_finite() { left.max(MIN_HEIGHT) } else { UNBOUNDED_HEIGHT };
        let spans = spans_for(ui, id, text);
        let code = editor_font(settings);
        let mut response = None;
        // The reader's background, where they chose one (the theme's field otherwise).
        if let Some([r, g, b]) = colours.background {
            ui.style_mut().visuals.extreme_bg_color = crate::theme::srgb([r, g, b]);
        }
        egui::ScrollArea::both()
            .id_salt(id.with("scroll"))
            .max_height(height)
            .min_scrolled_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    gutter(ui, lines, problems, &code);
                    let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
                        let job = layout_job(buf.as_str(), &spans, &code, wrap, &colours);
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

/// The font the editor draws in: the reader's family and size, or the theme's code face.
fn editor_font(settings: Option<&ScriptSettings>) -> egui::FontId {
    settings.map_or_else(|| font(Type::Path), |s| crate::theme::code_font(s.font_size))
}

/// The line numbers, right-aligned in a gutter on the same rows as the text; a line holding a
/// problem is in the error colour.
fn gutter(ui: &mut egui::Ui, lines: usize, problems: Option<&BTreeSet<u32>>, code: &egui::FontId) {
    let digits = lines.to_string().len().max(2);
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
pub(crate) fn layout_job(text: &str, spans: &[Span], font: &egui::FontId, wrap: f32, colours: &ScriptColours) -> LayoutJob {
    let mut job = LayoutJob { wrap: TextWrapping { max_width: wrap, ..Default::default() }, ..Default::default() };
    if !covers(text, spans) {
        job.append(text, 0.0, TextFormat { font_id: font.clone(), color: colours.text.map_or(T.text, crate::theme::srgb), ..Default::default() });
        return job;
    }
    for span in spans {
        if let Some(part) = text.get(span.start..span.end) {
            job.append(part, 0.0, TextFormat { font_id: font.clone(), color: colour(span.kind, colours), ..Default::default() });
        }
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

/// The colour a span draws in: the reader's override for its role, else the theme's (#731).
fn colour(kind: Kind, colours: &ScriptColours) -> egui::Color32 {
    let pick = |over: Option<[u8; 3]>, theme: egui::Color32| over.map_or(theme, crate::theme::srgb);
    match kind {
        Kind::Plain => pick(colours.text, T.text),
        Kind::Keyword => pick(colours.keywords, T.code_keyword),
        Kind::Builtin => pick(colours.builtins, T.code_builtin),
        Kind::String => pick(colours.strings, T.code_string),
        Kind::Comment => pick(colours.comments, T.code_comment),
        // Numbers have no role of their own: they keep the theme's colour.
        Kind::Number => T.code_number,
    }
}

/// The theme's colour for a colour role, as the preferences show it under "Theme default".
pub(crate) fn theme_colour(role: &str) -> egui::Color32 {
    match role {
        "text" => T.text,
        "background" => T.field,
        "keywords" => T.code_keyword,
        "comments" => T.code_comment,
        "builtins" => T.code_builtin,
        "strings" => T.code_string,
        // Only the six roles above are ever asked for; the plain text colour is a safe answer.
        _ => T.text,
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
    use super::{covers, layout_job};
    use crate::theme::{T, Type, font};
    use anicraft_engine::doc::actions::as3::highlight;
    use anicraft_engine::script_settings::ScriptColours;

    fn section_colour(job: &egui::text::LayoutJob, needle: &str) -> egui::Color32 {
        let at = job.text.find(needle).expect("the text holds the word");
        let section = job.sections.iter().find(|s| s.byte_range.start.0 <= at && at < s.byte_range.end.0).expect("a section covers it");
        section.format.color
    }

    #[test]
    fn the_text_is_laid_out_unchanged_in_its_syntax_colours() {
        let src = "var n:int = 1; // count";
        let job = layout_job(src, &highlight::spans(src), &font(Type::Path), 200.0, &ScriptColours::default());
        assert_eq!(job.text, src, "colouring never changes the text");
        assert_eq!(section_colour(&job, "var"), T.code_keyword);
        assert_eq!(section_colour(&job, "int"), T.code_builtin);
        assert_eq!(section_colour(&job, "1"), T.code_number);
        assert_eq!(section_colour(&job, "// count"), T.code_comment);
        assert_eq!(section_colour(&job, "n:"), T.text, "plain names stay in the text colour");
    }

    #[test]
    fn the_readers_colours_win_over_the_themes_and_none_keeps_the_theme() {
        let src = "var n:int = 1; // count";
        let own = ScriptColours { text: Some([1, 2, 3]), keywords: Some([4, 5, 6]), comments: None, ..ScriptColours::default() };
        let job = layout_job(src, &highlight::spans(src), &font(Type::Path), 200.0, &own);
        assert_eq!(section_colour(&job, "var"), crate::theme::srgb([4, 5, 6]), "the keyword role is the reader's");
        assert_eq!(section_colour(&job, "n:"), crate::theme::srgb([1, 2, 3]), "so is the text role");
        assert_eq!(section_colour(&job, "// count"), T.code_comment, "a role left unset is the theme's");
        assert_eq!(section_colour(&job, "1"), T.code_number, "numbers have no role and keep the theme's colour");
    }

    #[test]
    fn stale_spans_fall_back_to_plain_text() {
        let src = "var n:int = 1;";
        let stale = highlight::spans("something else entirely");
        assert!(!covers(src, &stale));
        let job = layout_job(src, &stale, &font(Type::Path), 200.0, &ScriptColours::default());
        assert_eq!(job.text, src);
        assert!(job.sections.iter().all(|s| s.format.color == T.text));
    }
}
