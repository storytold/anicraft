//! A monospace code editor for the Actions panel's script view: egui's multiline `TextEdit`
//! with syntax colouring, a line-number gutter that marks problem lines, a folding margin and a
//! scroll area of its own. The editor is a widget with a small builder API so later
//! script-editor work (editing aids, status) can grow it without the panel knowing the details.
//!
//! Its view options (#725, #722) are the artist's, set from View › Word Wrap, Show Invisible
//! Characters, Line Numbers and Folding Margin: long lines wrap at word boundaries inside the
//! editor or run past its edge and scroll sideways, spaces, tabs and line ends show as faint
//! marks over the text (never in it), the line-number gutter can go, and the folding margin
//! beside it can go too. The gutter numbers the script's logical lines only: a wrapped line's
//! continuation rows carry no number, and a folded block's hidden lines carry none either.
//!
//! Folding never touches the text: the editor is handed the whole script and lays out only the
//! blocks' first lines while a fold is closed, so a hidden line always comes back exactly as it
//! was. The panel opens every fold before the code takes the keyboard (typing must never edit a
//! line that isn't shown).
//!
//! Colouring comes from the pure scanner in [`anicraft_engine::doc::actions::as3::highlight`];
//! this module only maps its kinds to theme roles. Spans are cached per editor and source text,
//! so a long script is scanned when it changes, not on every frame.

use crate::a11y::{self, Named};
use crate::theme::{T, Type, font};
use anicraft_engine::doc::actions::as3::fold::{self, Bracket, Fold};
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
/// The folding margin's width, and the side of a fold box on it.
const FOLD_W: f32 = 14.0;
const FOLD_BOX: f32 = 9.0;
/// How far the guide's hook turns in at the last line.
const HOOK: f32 = 4.0;
/// The folds of an editor that hasn't been given any.
static NO_FOLDS: BTreeSet<(u32, u32)> = BTreeSet::new();

/// A span of the code marked by the find bar: byte offsets in the text shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    pub start: usize,
    pub end: usize,
}

/// What [`CodeEditor::show`] gives back: the editor's response, and the block whose fold box
/// was clicked (or pressed with Enter or Space), for the panel to run `script.fold_toggle`.
pub struct Shown {
    pub response: egui::Response,
    pub fold: Option<Fold>,
}

impl Shown {
    /// Whether the text was edited. A closed fold is never in the buffer the editor edits, so a
    /// change is always a change of the whole script.
    pub fn changed(&self) -> bool {
        self.response.changed()
    }
}

/// A code editor: the text, its line numbers, its folds and syntax colouring.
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
    /// View › Folding Margin: the fold boxes beside the numbers show.
    folding_margin: bool,
    /// The blocks folded closed, as `(first line, last line)`.
    folds: &'a BTreeSet<(u32, u32)>,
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
            folding_margin: true,
            folds: &NO_FOLDS,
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

    /// View › Folding Margin: the fold boxes beside the numbers.
    pub fn folding_margin(mut self, on: bool) -> Self {
        self.folding_margin = on;
        self
    }

    /// The blocks folded closed. The editor keeps only those that are still foldable in `text`,
    /// and lays out their first lines only; the text itself is never changed.
    pub fn folds(mut self, folds: &'a BTreeSet<(u32, u32)>) -> Self {
        self.folds = folds;
        self
    }

    /// Shows the editor and returns its response and any fold box that was activated.
    pub fn show(self, ui: &mut egui::Ui) -> Shown {
        let Self { id, text, name, hint, problems, rows, marks, current, scroll_to, word_wrap, invisibles, line_numbers, folding_margin, folds } = self;
        let total = text.split('\n').count().max(1);
        // The whole script's structure, cached until the text changes: only the blocks that are
        // still foldable here fold, so an old fold can never hide a line of another script.
        let structure = structure_for(ui, id, text.as_str());
        let folded: BTreeSet<(u32, u32)> = folds.iter().copied().filter(|key| structure.folds.iter().any(|r| (r.start, r.end) == *key)).collect();
        // A folded block's hidden lines are not in the buffer, so the caret can't sit beside a
        // bracket across one: the match is drawn only while the whole script is shown.
        let caret = caret_of(ui, id);
        let brackets = if folded.is_empty() { fold::bracket_at(text.as_str(), caret) } else { None };
        // The buffer the editor shows: the whole script, or the visible lines of it while a
        // block is folded. The caller's script is only ever edited when nothing is hidden.
        let mut hidden_lines = String::new();
        let mut numbers: Vec<u32> = (1..=u32::try_from(total).unwrap_or(u32::MAX)).collect();
        if !folded.is_empty() {
            let (shown, shown_numbers) = visible_lines(text.as_str(), &folded);
            hidden_lines = shown;
            numbers = shown_numbers;
        }
        let buffer: &mut String = if folded.is_empty() { &mut *text } else { &mut hidden_lines };
        // Where each original 1-based line sits in the view (`None`: hidden by a fold).
        let mut view_line = vec![None; total];
        for (at, number) in numbers.iter().enumerate() {
            if let Some(slot) = view_line.get_mut(*number as usize - 1) {
                *slot = Some(at);
            }
        }
        let spans = spans_for(ui, id, buffer.as_str());
        let code = font(Type::Path);
        let caret_line = line_of_char(buffer.as_str(), caret);
        let enclosed = numbers.get(caret_line.saturating_sub(1) as usize).and_then(|line| fold::enclosing_in(&structure.folds, *line));
        // The code fills the height left in the panel, so a bigger window shows more of it.
        // Inside a scroll area the height left is unbounded: then a fixed height, as before.
        let left = ui.available_height();
        let height = if left.is_finite() { left.max(MIN_HEIGHT) } else { UNBOUNDED_HEIGHT };
        let mut response = None;
        let mut fold_click = None;
        egui::ScrollArea::both()
            .id_salt(id.with("scroll"))
            .max_height(height)
            .min_scrolled_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    let digits = total.to_string().len().max(2);
                    let room = ui.available_width();
                    let spacing = ui.spacing().item_spacing.x;
                    let gutter_w = if line_numbers { gutter_width(ui, digits, &code) } else { 0.0 };
                    let margin_w = if folding_margin { FOLD_W } else { 0.0 };
                    let gaps = if line_numbers { spacing } else { 0.0 } + if folding_margin { spacing } else { 0.0 };
                    let code_room = (room - gutter_w - margin_w - gaps).max(MIN_CODE_W);
                    // Where the text wraps: the editor's inner width when wrapping, otherwise
                    // nowhere (its longest line sets the width the scroll area scrolls over).
                    let wrap = if word_wrap { (code_room - 2.0 * PAD_X).max(1.0) } else { f32::INFINITY };
                    // Laid out once here: the gutter has to know which rows continue a wrapped
                    // line, the folding margin where each block starts and ends, and the marks in
                    // the margins need each character's place.
                    let galley = ui.fonts_mut(|f| f.layout_job(layout_job(buffer.as_str(), &spans, &code, wrap, marks, current)));
                    let rows_of = line_rows(&galley);
                    if line_numbers {
                        gutter(ui, &galley, digits, problems, &numbers);
                    }
                    if folding_margin {
                        let (margin, _) = ui.allocate_exact_size(egui::vec2(FOLD_W, height), egui::Sense::hover());
                        let plan = FoldPlan { regions: &structure.folds, folded: &folded, view_line: &view_line, enclosed, id };
                        fold_click = paint_folds(ui, margin, &galley, &rows_of, &plan);
                    }
                    let width = if word_wrap { code_room } else { (galley.rect.width() + 2.0 * PAD_X).max(code_room) };
                    let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, _wrap: f32| {
                        let job = layout_job(buf.as_str(), &spans, &code, wrap, marks, current);
                        ui.fonts_mut(|f| f.layout_job(job))
                    };
                    let mut made = None;
                    ui.allocate_ui_with_layout(egui::vec2(width, height), egui::Layout::top_down(egui::Align::Min), |ui| {
                        let mut editor = egui::TextEdit::multiline(buffer)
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
                        if invisibles && !buffer.is_empty() {
                            // Laid out anew: typing changed the text this very frame.
                            let marks_galley = ui.fonts_mut(|f| f.layout_job(plain_job(buffer.as_str(), &code, wrap)));
                            paint_invisibles(ui, r.rect, &marks_galley);
                        }
                        paint_folded_and_brackets(ui, r.rect, &galley, &rows_of, &folded, &view_line, brackets);
                        made = Some(if name.is_empty() { r.clone() } else { r.clone().named(&name) });
                        if let Some(line) = scroll_to
                            && let Some(at) = line.checked_sub(1).and_then(|i| view_line.get(i as usize)).copied().flatten()
                            && let Some(row) = rows_of.get(at).map(|(first, _)| *first)
                            && let Some(visual) = galley.rows.get(row)
                        {
                            // Roughly where that line is: one height of its first row.
                            let top = r.rect.left_top() + egui::vec2(0.0, f32::from(MARGIN) + visual.pos.y);
                            ui.scroll_to_rect(egui::Rect::from_min_size(top, egui::vec2(0.0, visual.size.y.max(1.0))), Some(egui::Align::Center));
                        }
                    });
                    response = made;
                });
            });
        let response = response.unwrap_or_else(|| ui.allocate_response(egui::Vec2::ZERO, egui::Sense::hover()));
        Shown { response, fold: fold_click }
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
/// beside the lines they belong to. `numbers` gives each shown line its number in the whole
/// script, so the numbers skip a folded block's hidden lines (1, 2, 10 …). Each row takes the
/// height of the code's row, so a wrapped or taller row keeps the numbers in step, and a line
/// holding a problem is in the error colour.
fn gutter(ui: &mut egui::Ui, galley: &egui::Galley, digits: usize, problems: Option<&BTreeSet<u32>>, numbers: &[u32]) {
    let code = font(Type::Path);
    let rows = gutter_rows(galley);
    let last = rows.len().saturating_sub(1);
    let mut job = LayoutJob::default();
    for (i, row) in rows.iter().enumerate() {
        let (text, color) = match row {
            Some(at) => {
                let n = numbers.get(*at - 1).copied().unwrap_or(*at as u32);
                let color = if problems.is_some_and(|p| p.contains(&n)) { T.error } else { T.text_faint };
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
        job.append(&part, 0.0, TextFormat { font_id: code.clone(), color, line_height, ..Default::default() });
    }
    ui.vertical(|ui| {
        ui.add_space(f32::from(MARGIN));
        ui.add(egui::Label::new(job).selectable(false));
    });
}

/// Per shown line (0-based index), the first and last visual row it takes: a long line that
/// wraps covers several rows. The code's own layout, so a fold box sits on the line it names.
fn line_rows(galley: &egui::Galley) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for i in 0..galley.rows.len() {
        if i == 0 || galley.rows[i - 1].ends_with_newline {
            out.push((i, i));
        } else if let Some(last) = out.last_mut() {
            last.1 = i;
        }
    }
    out
}

/// The text the editor shows with the folded blocks closed: every line outside their hidden
/// range, in order, and each shown line's 1-based number in the whole script. The lines keep
/// their exact text (a trailing newline still ends an empty last line).
pub(crate) fn visible_lines(text: &str, folds: &BTreeSet<(u32, u32)>) -> (String, Vec<u32>) {
    let lines: Vec<&str> = text.split('\n').collect();
    let total = lines.len();
    // A block hides the lines after its first, through its closing line.
    let mut hide = vec![0i32; total + 1];
    for &(start, end) in folds {
        let first = (start as usize).max(1);
        let last = (end as usize).min(total);
        if first < last {
            hide[first] += 1;
            hide[last] -= 1;
        }
    }
    let mut shown = String::new();
    let mut numbers = Vec::new();
    let mut depth = 0i32;
    for (i, line) in lines.iter().enumerate() {
        depth += hide.get(i).copied().unwrap_or(0);
        if depth > 0 {
            continue;
        }
        if !numbers.is_empty() {
            shown.push('\n');
        }
        shown.push_str(line);
        numbers.push(i as u32 + 1);
    }
    (shown, numbers)
}

/// The 1-based line a 0-based character offset is on.
fn line_of_char(text: &str, at: usize) -> u32 {
    let mut line = 1u32;
    for (i, c) in text.chars().enumerate() {
        if i >= at {
            break;
        }
        if c == '\n' {
            line = line.saturating_add(1);
        }
    }
    line
}

/// The editor's caret, in 0-based characters: where it was left last frame.
fn caret_of(ui: &egui::Ui, id: egui::Id) -> usize {
    egui::text_edit::TextEditState::load(ui.ctx(), id)
        .and_then(|state| state.cursor.char_range())
        .map_or(0, |range| range.primary.index.into())
}

/// Where a caret in the folded view lands in the whole script, once its block is opened: the
/// same line (that line's number in the script) and the same column, kept inside the line.
pub fn caret_after_unfold(text: &str, folds: &BTreeSet<(u32, u32)>, at: usize) -> usize {
    let (shown, numbers) = visible_lines(text, folds);
    let line = line_of_char(&shown, at) as usize;
    let column = at.saturating_sub(char_index_of_line(&shown, line as u32));
    let original = numbers.get(line.saturating_sub(1)).copied().unwrap_or(line as u32);
    char_index_of_line(text, original).saturating_add(column)
}

/// The 0-based character index where 1-based `line` starts.
fn char_index_of_line(text: &str, line: u32) -> usize {
    let mut at = 0usize;
    for (i, part) in text.split('\n').enumerate() {
        if i as u32 + 1 >= line {
            break;
        }
        at += part.chars().count() + 1;
    }
    at
}

/// Puts the caret back at 0-based character `at`, for when folding opened under it.
pub fn set_caret(ctx: &egui::Context, id: egui::Id, at: usize) {
    if let Some(mut state) = egui::text_edit::TextEditState::load(ctx, id) {
        state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(at))));
        state.store(ctx, id);
    }
}

/// What the folding margin draws: the blocks, the folded ones, where each script line sits in
/// the view, the block holding the caret and the editor's id for the fold boxes' controls.
struct FoldPlan<'a> {
    regions: &'a [Fold],
    folded: &'a BTreeSet<(u32, u32)>,
    view_line: &'a [Option<usize>],
    enclosed: Option<Fold>,
    id: egui::Id,
}

/// The folding margin: a box on every block's first line (`-` open, `+` closed), a thin guide
/// from the box down to the block's last line with a hook, in the accent colour for the block
/// holding the caret and in the border colour for the rest. Returns the block whose box was
/// clicked or pressed, for the panel to fold.
fn paint_folds(ui: &egui::Ui, margin: egui::Rect, galley: &egui::Galley, rows: &[(usize, usize)], plan: &FoldPlan<'_>) -> Option<Fold> {
    let x = margin.center().x;
    let top = margin.top() + f32::from(MARGIN);
    let stroke = |color| egui::Stroke::new(1.0, color);
    // Where each block's box and guide go, in the view's rows: a block whose first line is
    // hidden by another fold has no box to click.
    let mut marks: Vec<(Fold, bool, f32, f32)> = Vec::new();
    for region in plan.regions {
        // A block whose first line is hidden by another fold has no box to click. A closed
        // block's own last line is hidden (that is what folding did), so only an open one needs
        // its end row for the guide.
        let Some(at) = plan.view_line.get(region.start as usize - 1).copied().flatten() else { continue };
        let Some(&(first, _)) = rows.get(at) else { continue };
        let folded = plan.folded.contains(&(region.start, region.end));
        let end_row = plan.view_line.get(region.end as usize - 1).copied().flatten().and_then(|at_end| rows.get(at_end)).map(|(_, last)| *last);
        if !folded && end_row.is_none() {
            continue;
        }
        let centre = |row: usize| top + galley.rows[row].pos.y + galley.rows[row].size.y * 0.5;
        let y1 = end_row.map_or_else(|| centre(first), centre);
        marks.push((*region, folded, centre(first), y1));
    }
    let painter = ui.painter();
    for (region, folded, y0, y1) in &marks {
        if *folded {
            continue;
        }
        let color = if plan.enclosed.is_some_and(|e| e == *region) { T.accent } else { T.border };
        painter.line_segment([egui::pos2(x, *y0 + FOLD_BOX * 0.5), egui::pos2(x, *y1)], stroke(color));
        painter.line_segment([egui::pos2(x, *y1), egui::pos2(x + HOOK, *y1)], stroke(color));
    }
    let mut clicked = None;
    for (region, folded, y0, _) in &marks {
        let box_rect = egui::Rect::from_center_size(egui::pos2(x, *y0), egui::vec2(FOLD_BOX, FOLD_BOX));
        let resp = ui.interact(box_rect, plan.id.with(("fold", region.start, region.end)), egui::Sense::click());
        let name = if *folded { tr!("Unfold line {n}", n = region.start) } else { tr!("Fold line {n}", n = region.start) };
        a11y::control(ui, &resp, egui::Role::Button, &name, None);
        ui.ctx().accesskit_node_builder(resp.id, |node| node.set_expanded(!*folded));
        let pressed = resp.has_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter) || i.consume_key(egui::Modifiers::NONE, egui::Key::Space));
        if resp.clicked() || pressed {
            clicked = Some(*region);
        }
        let color = if plan.enclosed.is_some_and(|e| e == *region) {
            T.accent
        } else if resp.hovered() || resp.has_focus() {
            T.text_dim
        } else {
            T.border
        };
        let painter = ui.painter();
        painter.rect_stroke(box_rect, 1.0, stroke(color), egui::StrokeKind::Inside);
        painter.line_segment([egui::pos2(x - 2.5, *y0), egui::pos2(x + 2.5, *y0)], stroke(color));
        if *folded {
            painter.line_segment([egui::pos2(x, *y0 - 2.5), egui::pos2(x, *y0 + 2.5)], stroke(color));
        }
    }
    clicked
}

/// The subtle marker of a closed block — a hairline under its first line, where the hidden lines
/// would start — and the box around the caret's bracket and its partner.
fn paint_folded_and_brackets(ui: &egui::Ui, rect: egui::Rect, galley: &egui::Galley, rows: &[(usize, usize)], folded: &BTreeSet<(u32, u32)>, view_line: &[Option<usize>], brackets: Option<Bracket>) {
    let inner = rect.min + egui::vec2(PAD_X, f32::from(MARGIN));
    let painter = ui.painter().with_clip_rect(rect);
    for &(start, _) in folded {
        let Some(&(_, last)) = view_line.get(start as usize - 1).copied().flatten().and_then(|at| rows.get(at)) else { continue };
        let row = &galley.rows[last];
        let y = inner.y + row.pos.y + row.size.y - 1.0;
        let color = T.border;
        painter.line_segment([egui::pos2(inner.x, y), egui::pos2(rect.right() - PAD_X, y)], egui::Stroke::new(1.0, color));
        painter.line_segment([egui::pos2(inner.x, y - 2.0), egui::pos2(inner.x, y)], egui::Stroke::new(1.0, color));
    }
    if let Some(pair) = brackets {
        for at in [pair.open, pair.close] {
            if let Some(r) = char_rect(galley, inner, at) {
                painter.rect_stroke(r.expand(1.0), 1.0, egui::Stroke::new(1.0, T.accent), egui::StrokeKind::Outside);
            }
        }
    }
}

/// The rect of the glyph at 0-based character `at`, in the space `origin` is in.
pub(crate) fn char_rect(galley: &egui::Galley, origin: egui::Pos2, at: usize) -> Option<egui::Rect> {
    let origin = origin.to_vec2();
    let mut seen = 0usize;
    for row in &galley.rows {
        for glyph in &row.glyphs {
            if seen == at {
                return Some(glyph.logical_rect().translate(origin + row.pos.to_vec2()));
            }
            seen += 1;
        }
        if row.ends_with_newline {
            seen += 1;
        }
    }
    None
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

/// The foldable blocks and bracket pairs of `text`, cached for this editor until it changes.
fn structure_for(ui: &egui::Ui, id: egui::Id, text: &str) -> Arc<fold::Structure> {
    let key = id.with("fold_structure");
    let hash = hash(text);
    if let Some(cached) = ui.data(|d| d.get_temp::<CachedStructure>(key))
        && cached.hash == hash
    {
        return cached.structure;
    }
    let structure = Arc::new(fold::structure(text));
    ui.data_mut(|d| d.insert_temp(key, CachedStructure { hash, structure: structure.clone() }));
    structure
}

#[derive(Clone)]
struct CachedStructure {
    hash: u64,
    structure: Arc<fold::Structure>,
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
    use super::{Invisible, caret_after_unfold, char_rect, covers, gutter_rows, invisible_marks, layout_job, line_rows, visible_lines};
    use crate::theme::{T, Type, font};
    use anicraft_engine::doc::actions::as3::highlight;
    use anicraft_engine::doc::actions::as3::fold;
    use std::collections::BTreeSet;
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
    // ----- folding, the enclosing block and bracket matching (#722) ----------------------------

    #[test]
    fn folding_hides_the_lines_after_a_blocks_first_and_keeps_their_numbers_out() {
        let text = "one\ntwo\nthree\nfour\n";
        let folds: BTreeSet<(u32, u32)> = [(2, 3)].into_iter().collect();
        let (shown, numbers) = visible_lines(text, &folds);
        assert_eq!(shown, "one\ntwo\nfour\n", "the block's first line stays, its closing line and the rest follow");
        assert_eq!(numbers, [1, 2, 4, 5], "the hidden line has no number of its own; the trailing line end keeps its");
        // Nothing folded: the text is shown exactly, every line numbered.
        let (same, all) = visible_lines(text, &BTreeSet::new());
        assert_eq!(same, text);
        assert_eq!(all, [1, 2, 3, 4, 5], "a trailing newline's empty last line still has its number");
    }

    #[test]
    fn a_wrapped_line_takes_several_rows_and_a_block_sits_on_its_first() {
        let text = "var a_really_long_name = 1;\nstop();";
        let galley = laid_out(text, 80.0);
        let rows = line_rows(&galley);
        assert_eq!(rows.len(), 2, "two logical lines: {rows:?}");
        assert!(rows[0].1 > rows[0].0, "the first wrapped onto several rows: {rows:?}");
        assert_eq!(rows[1], (rows[0].1 + 1, rows[0].1 + 1), "the second is one row, right after");
    }

    #[test]
    fn the_caret_beside_a_bracket_gets_a_box_around_both_brackets() {
        let text = "trace(1);";
        let galley = laid_out(text, f32::INFINITY);
        let pair = fold::bracket_at(text, 5).expect("the caret is on trace's '('");
        let open = char_rect(&galley, egui::Pos2::ZERO, pair.open).expect("the opener has a rect");
        let close = char_rect(&galley, egui::Pos2::ZERO, pair.close).expect("the closer has a rect");
        assert!(open.left() < close.left(), "the opener is left of its closer: {open:?} {close:?}");
        assert!((open.center().y - close.center().y).abs() < 1.0, "both on one line");
        assert!((open.width() - close.width()).abs() < 1.0, "each box fits its glyph");
        assert!(char_rect(&galley, egui::Pos2::ZERO, 3).is_some(), "a plain character has a rect too");
    }

    #[test]
    fn the_innermost_block_around_the_caret_is_the_one_highlighted() {
        let text = "class Hero {\n    function run():void {\n        if (ready) {\n            go();\n        }\n    }\n}\n";
        let regions = fold::folds(text);
        let enclosed = fold::enclosing_in(&regions, 4).expect("the caret is in the if");
        assert_eq!((enclosed.start, enclosed.end), (3, 5), "the if, not the function or the class");
        assert_ne!(fold::enclosing_in(&regions, 6), Some(enclosed), "a line outside it belongs to the function");
    }

    #[test]
    fn opening_a_fold_under_the_caret_keeps_its_line_and_column() {
        let text = "one\ntwo\nthree\nfour\nfive";
        let folds: BTreeSet<(u32, u32)> = [(2, 4)].into_iter().collect();
        let (shown, _numbers) = visible_lines(text, &folds);
        assert_eq!(shown, "one\ntwo\nfive");
        // The caret on the folded view's second line, before its second character.
        let at = shown.find("ive").expect("the second shown line");
        let mapped = caret_after_unfold(text, &folds, at);
        let (line, _column, _) = crate::actions_panel::caret_position(text, mapped);
        assert_eq!(line, 5, "it lands on the same script line (line 5), not inside the hidden block");
        assert_eq!(&text[mapped..mapped + 1], "i", "and at the same column");
    }

}
