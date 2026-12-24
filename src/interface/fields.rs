//! Compact fields for the editor. One edit changes the caller's typed value
//! only when Craft reports a new value, including when a scrub is cancelled.
use crate::theme::{T, Type, font};
use craft::ui::contract::{Bind, Props, Show};
use craft::ui::text::{NumberField, NumberFit, TextField};
use egui::{Response, Ui, Widget, emath::Numeric};
use std::ops::RangeInclusive;

pub const LIVE_EDITS: &str = "anicraft.live_edits";

pub struct Number<'a, N> {
    value: &'a mut N,
    range: Option<RangeInclusive<f64>>,
    prefix: String,
    suffix: String,
    decimals: Option<usize>,
    fixed: bool,
    speed: f64,
    name: String,
    immediate: bool,
}

impl<'a, N: Numeric> Number<'a, N> {
    pub fn new(value: &'a mut N) -> Self {
        Self {
            value,
            range: None,
            prefix: String::new(),
            suffix: String::new(),
            decimals: None,
            fixed: false,
            speed: if N::INTEGRAL { 0.25 } else { 1.0 },
            name: String::new(),
            immediate: false,
        }
    }
    /// Editors with immediate host-owned focus use the same gestures as their
    /// slider or dialog (including submitting a dialog on focus loss).
    pub fn live(mut self) -> Self {
        self.immediate = true;
        self
    }
    pub fn name(mut self, label: &str) -> Self {
        self.name = label.to_owned();
        self
    }
    pub fn range<R: Numeric>(mut self, range: RangeInclusive<R>) -> Self {
        self.range = Some(range.start().to_f64()..=range.end().to_f64());
        self
    }
    pub fn max_decimals(mut self, count: usize) -> Self {
        self.decimals = Some(count);
        self
    }
    pub fn fixed_decimals(mut self, count: usize) -> Self {
        self.fixed = true;
        self.max_decimals(count)
    }
    pub fn speed(mut self, step: impl Into<f64>) -> Self {
        self.speed = step.into();
        self
    }
    pub fn prefix(mut self, text: impl Into<String>) -> Self {
        self.prefix = text.into();
        self
    }
    pub fn suffix(mut self, text: impl Into<String>) -> Self {
        self.suffix = text.into();
        self
    }
}

/// Craft's inner text part holds egui focus. Release only that part, so a
/// subsequent Undo reaches the editor even when a form has several fields.
fn finish_edit(response: &Response) {
    if craft::ui::runtime::focus::is_focused(&response.ctx, response.id) {
        response.ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
    }
}

/// A discrete step, such as an accessibility action, is a complete edit
/// even when the control stays focused for the next step.
pub fn number_committed(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<u64>(egui::Id::unique("anicraft_number_commit"))) == Some(ctx.cumulative_pass_nr())
}

impl<N: Numeric> Widget for Number<'_, N> {
    fn ui(self, ui: &mut Ui) -> Response {
        // Array preview history observes egui's drag id and text focus on each
        // individual event. Keep those edits live, including the first motion.
        if self.immediate || ui.stack().iter().any(|node| node.tags().contains(LIVE_EDITS)) {
            use crate::a11y::Named;
            let mut field = egui::DragValue::new(self.value).speed(self.speed).prefix(self.prefix).suffix(self.suffix);
            if let Some(range) = self.range {
                field = field.range(range).clamp_existing_to_range(false);
            }
            if let Some(d) = self.decimals {
                field = if self.fixed { field.fixed_decimals(d) } else { field.max_decimals(d) };
            }
            let response = ui.add(field);
            return if self.name.is_empty() { response } else { response.named(&self.name) };
        }
        let old = self.value.to_f64();
        let digits = if N::INTEGRAL { 0 } else { self.decimals.unwrap_or(3) };
        let minimum = if self.fixed { digits } else { ((-self.speed.log10()).ceil() as usize).min(digits) };
        let mut number = if self.fixed { format!("{old:.digits$}") } else { egui::emath::format_with_decimals_in_range(old, minimum..=digits) };
        number.push_str(&self.suffix);
        let width = |s: &str| ui.painter().layout_no_wrap(s.to_owned(), font(Type::Data), T.text).size().x;
        let prefix_width = if self.prefix.is_empty() { 0. } else { width(&self.prefix) };
        let size = egui::vec2(width(&number) + prefix_width + 2. * ui.spacing().button_padding.x, ui.spacing().interact_size.y);
        let (id, mut rect) = ui.allocate_space(size.max(ui.spacing().interact_size));
        if prefix_width > 0. {
            let mut label = rect;
            label.max.x = label.left() + prefix_width;
            // In the flat palette a prefix shares the well with its value.
            // Keep it outside the outline when the palette outlines fields.
            let flat = !T.control_outline && !T.control_hairline;
            let (offset, ink) = if flat {
                ui.painter().rect_filled(rect, T.rc(), T.header);
                (ui.spacing().button_padding.x.min(ui.spacing().item_spacing.x), T.text)
            } else {
                (0.0, T.text_dim)
            };
            ui.painter().text(label.left_center() + egui::vec2(offset, 0.0), egui::Align2::LEFT_CENTER, self.prefix, font(Type::Data), ink);
            rect.min.x = label.max.x;
        }
        let mut shown = old;
        let mut field = NumberField::named(self.name, Bind::bound(&mut shown))
            .id(id)
            .fit(NumberFit::Value)
            .step(self.speed.max(10_f64.powf(-(digits as f64))))
            .scrub_step(self.speed)
            .max_decimals(digits)
            .submits()
            .cancel_rejected_submit()
            .select_on_focus();
        if let Some(range) = self.range {
            field = field.range(range);
        }
        if minimum > 0 && (self.fixed || format!("{old:.minimum$}").parse::<f64>() == Ok(old)) {
            field = field.fixed_decimals(minimum);
        }
        if N::INTEGRAL {
            field = field.whole_only(true);
        }
        if !self.suffix.is_empty() {
            field = field.unit(self.suffix.trim().to_owned());
        }
        let edit = field.show_at(ui, rect).edit;
        let mut r = edit.response;
        if (edit.submitted && !edit.unparsed) || edit.rejected {
            finish_edit(&r);
        }
        if edit.events.committed().is_some() {
            let pass = ui.ctx().cumulative_pass_nr();
            ui.data_mut(|d| d.insert_temp(egui::Id::unique("anicraft_number_commit"), pass));
        }
        if shown != old && shown.is_finite() {
            *self.value = N::from_f64(if N::INTEGRAL { shown.round() } else { shown });
            if self.value.to_f64() != old {
                r.mark_changed();
            }
        }
        r
    }
}

/// A single-line editor. Names, paths and search expressions have no implicit
/// length limit. A document field can supply its own limit.
pub struct Input<'a> {
    field: TextField<'a>,
    width: f32,
}

impl<'a> Input<'a> {
    pub fn new(value: &'a mut String) -> Self {
        Self {
            field: TextField::new("", Bind::bound(value)).look(craft::ui::text::FieldLook::Quiet).limit(None).keeps_on_escape().submits(),
            width: f32::INFINITY,
        }
    }
    pub fn name(mut self, name: &str) -> Self {
        self.field = self.field.label(name.to_owned());
        self
    }
    pub fn desired_width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }
    pub fn hint_text(mut self, hint: impl Into<egui::WidgetText>) -> Self {
        self.field = self.field.placeholder(hint.into().text().to_owned());
        self
    }
    pub fn char_limit(mut self, limit: usize) -> Self {
        self.field = self.field.limit(limit);
        self
    }
    pub fn mono(mut self) -> Self {
        self.field = self.field.mono();
        self
    }
    pub fn invalid(mut self, reason: &str) -> Self {
        self.field = self.field.unparsed(reason.to_owned());
        self
    }
}

impl Widget for Input<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let width = self.width.min(ui.available_width()).max(ui.spacing().interact_size.x);
        let (id, rect) = ui.allocate_space(egui::vec2(width, ui.spacing().interact_size.y));
        let edit = self.field.id(id).show_at(ui, rect);
        let mut response = edit.response;
        if edit.events.landed().is_some() {
            response.mark_changed();
        }
        if edit.submitted || edit.text_lost_focus {
            let pass = ui.ctx().cumulative_pass_nr();
            ui.data_mut(|d| d.insert_temp(response.id.with("edit_ended"), pass));
        }
        if edit.submitted {
            finish_edit(&response);
            let pass = ui.ctx().cumulative_pass_nr();
            ui.data_mut(|d| d.insert_temp(response.id.with("submitted"), pass));
        }
        response
    }
}

/// A single-line draft becomes final on submission or when its text part loses focus.
pub fn edit_ended(response: &Response) -> bool {
    let ctx = &response.ctx;
    ctx.data(|d| d.get_temp::<u64>(response.id.with("edit_ended"))) == Some(ctx.cumulative_pass_nr())
}

/// The editor also contains native single-line fields with custom selections.
pub fn entered(response: &Response) -> bool {
    let ctx = &response.ctx;
    let submitted = ctx.data(|d| d.get_temp::<u64>(response.id.with("submitted")));
    submitted == Some(ctx.cumulative_pass_nr()) || (response.lost_focus() && ctx.input(|i| i.key_pressed(egui::Key::Enter)))
}
