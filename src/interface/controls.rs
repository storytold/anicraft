//! Control styles shared by the inspectors, dialogs, command menus and timeline.
//! AniCraft's rows wrap and its dock can get very narrow. Allocate in the host
//! layout, then give Craft that rectangle for painting, input and accessibility.
use crate::theme::{T, Type, font};
use craft::ui::buttons::{Button, ToggleButton};
use craft::ui::choice::Checkbox;
use craft::ui::contract::{Bind, Props, Show};
use craft::ui::display::{Divider, Elide, Text};
use craft::ui::fonts::FontRef;
use craft::ui::menu::MenuItem;
use craft::ui::primitives::DocRun;
use egui::{Color32, Response, TextStyle, TextWrapMode, Ui, Vec2, Widget, WidgetText};

pub trait EditorUi {
    fn caption(&mut self, text: impl Into<WidgetText>) -> Response;
    fn action(&mut self, text: impl Into<WidgetText>) -> Response;
    fn compact_action(&mut self, text: impl Into<WidgetText>) -> Response;
    fn choice(&mut self, selected: bool, text: impl Into<WidgetText>) -> Response;
    fn choose<V: PartialEq>(&mut self, current: &mut V, value: V, text: impl Into<WidgetText>) -> Response;
    fn check(&mut self, on: &mut bool, text: impl Into<WidgetText>) -> Response;
    fn rule(&mut self) -> Response;
}

impl EditorUi for Ui {
    fn caption(&mut self, text: impl Into<WidgetText>) -> Response {
        caption(self, text.into(), self.wrap_mode())
    }

    fn action(&mut self, text: impl Into<WidgetText>) -> Response {
        self.add(Action::new(text))
    }

    fn compact_action(&mut self, text: impl Into<WidgetText>) -> Response {
        self.add(Action::new(text).small())
    }

    fn choice(&mut self, selected: bool, text: impl Into<WidgetText>) -> Response {
        self.add(Action::choice(selected, text))
    }

    fn choose<V: PartialEq>(&mut self, current: &mut V, value: V, text: impl Into<WidgetText>) -> Response {
        let mut response = self.choice(*current == value, text);
        if response.clicked() && *current != value {
            *current = value;
            response.mark_changed();
        }
        response
    }

    fn check(&mut self, on: &mut bool, text: impl Into<WidgetText>) -> Response {
        let was = *on;
        let label = text.into().text().to_owned();
        let check = Checkbox::new(Bind::bound(on));
        let mut response = if label.is_empty() {
            let (id, rect) = self.allocate_space(Vec2::splat(self.spacing().interact_size.y));
            check.id(id).show_at(self, rect)
        } else if !egui::containers::menu::is_in_menu(self) {
            check.label(label.clone()).show(self)
        } else {
            // Bound the label when measuring an auto-sized popup. Giving the
            // label the whole viewport would make a short menu as wide as it.
            let width = self.painter().layout_no_wrap(label.clone(), font(Type::Body), T.text).size().x
                + self.spacing().icon_width
                + self.spacing().icon_spacing;
            let height = self.spacing().interact_size.y;
            self.allocate_ui_with_layout(egui::vec2(width, height), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.set_min_height(height);
                check.label(label.clone()).show(ui)
            })
            .inner
        }
        .response;
        let edge = self.visuals().widgets.inactive.bg_stroke;
        if edge.width > 0. && !T.control_outline {
            let side = self.spacing().icon_width;
            let square = egui::Rect::from_center_size(response.rect.center(), Vec2::splat(side));
            self.painter().rect_stroke(square, T.rc(), edge, egui::StrokeKind::Inside);
        }
        if !label.is_empty() {
            use craft::ui::runtime::memory::sub;
            let caption = sub(sub(response.id, "field"), "label");
            self.ctx().accesskit_node_builder(caption, |node| node.clear_label());
        }
        if was != *on {
            response.mark_changed();
        }
        response
    }

    fn rule(&mut self) -> Response {
        let horizontal = self.layout().is_horizontal();
        let room = if self.is_sizing_pass() { Vec2::ZERO } else { self.available_size_before_wrap() };
        let (divider, size) =
            if horizontal { (Divider::vertical(), egui::vec2(6., room.y)) } else { (Divider::horizontal(), egui::vec2(room.x, 6.)) };
        let (id, rect) = self.allocate_space(size);
        divider.id(id).show_at(self, rect)
    }
}

/// Resolve existing typography roles, including font overrides and coloured
/// document runs, without flattening data and prose to the same face.
pub fn caption(ui: &mut Ui, text: WidgetText, mode: TextWrapMode) -> Response {
    let galley = text.into_galley(ui, Some(mode), ui.available_width(), TextStyle::Body);
    let runs: Vec<_> = galley
        .job
        .sections
        .iter()
        .map(|section| {
            let f = &section.format;
            let face = match &f.font_id.family {
                egui::FontFamily::Monospace => FontRef::monospace(),
                egui::FontFamily::Proportional => FontRef::proportional(),
                egui::FontFamily::Name(name) => FontRef::named(name),
            };
            let ink = if f.color == Color32::PLACEHOLDER { T.text } else { f.color };
            let mut span = DocRun::new(&galley.job.text[section.byte_range.start.0..section.byte_range.end.0], face, f.font_id.size, ink.into());
            span.italic = f.italics;
            span.underline = !f.underline.is_empty();
            span.strikethrough = !f.strikethrough.is_empty();
            span
        })
        .collect();
    let (id, rect) = ui.allocate_space(galley.size());
    let how = if mode == TextWrapMode::Truncate { Elide::End } else { Elide::Off };
    let response = Text::spans(&runs).id(id).elide(how).show_at(ui, rect);
    // A label exposes its text as the value. Reserve the accessible name
    // for the control it describes and for explicit Named::named overrides.
    ui.ctx().accesskit_node_builder(response.id, |node| node.clear_label());
    response
}

pub struct Action {
    label: WidgetText,
    selected: Option<bool>,
    fill: Option<Color32>,
    minimum: Vec2,
    key: Option<WidgetText>,
    small: bool,
}

impl Action {
    pub fn new(label: impl Into<WidgetText>) -> Self {
        Self { label: label.into(), selected: None, fill: None, minimum: Vec2::ZERO, key: None, small: false }
    }
    pub fn choice(selected: bool, label: impl Into<WidgetText>) -> Self {
        Self { selected: Some(selected), ..Self::new(label) }
    }
    pub fn min_size(mut self, size: Vec2) -> Self {
        self.minimum = size;
        self
    }
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }
    pub fn fill(mut self, ink: Color32) -> Self {
        self.fill = Some(ink);
        self
    }
    pub fn shortcut_text(mut self, key: impl Into<WidgetText>) -> Self {
        self.key = Some(key.into());
        self
    }
}

impl Widget for Action {
    fn ui(self, ui: &mut Ui) -> Response {
        let mut pad = ui.spacing().button_padding;
        if self.small {
            pad.y = 0.;
        }
        let label = self.label.text().to_owned();
        let in_menu = egui::containers::menu::is_in_menu(ui);
        let menu = (!ui.layout().is_horizontal() && in_menu) || self.key.is_some();
        // Menus reduce egui's padding to almost zero. Their inline controls
        // still need room for Craft's button face on both sides of the text.
        if in_menu && !menu {
            pad.x = pad.x.max(ui.spacing().item_spacing.x);
        }
        let available = (ui.available_width() - 2. * pad.x).max(1.);
        let text = self.label.into_galley(ui, Some(TextWrapMode::Extend), available, if self.small { TextStyle::Small } else { TextStyle::Button });
        let mut size = text.size() + 2. * pad;
        if !self.small {
            size.y = size.y.max(ui.spacing().interact_size.y);
        }
        if let Some(k) = &self.key
            && !k.text().is_empty()
        {
            size.x += ui.painter().layout_no_wrap(k.text().to_owned(), font(Type::Key), T.text_faint).size().x + ui.spacing().item_spacing.x;
        }
        let (id, rect) = ui.allocate_space(size.max(self.minimum));
        if menu {
            let mut row = MenuItem::new(craft::keymap::mnemonic::literal(&label)).id(id).no_icon(true);
            if let Some(selected) = self.selected {
                row = row.entry_checked(selected);
            }
            // AniCraft manages the focused item of an egui menu (F10, Alt and
            // mnemonics), so activation need not come from a Craft menu level.
            let focused = ui.memory(|m| m.has_focus(id));
            if ui.is_enabled() && (focused || ui.rect_contains_pointer(rect)) {
                ui.painter().rect_filled(rect, T.rc(), if focused { T.accent_dim } else { T.hover });
            }
            let keyed = focused && ui.input(|i| i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Space));
            let output = row.show_at(ui, rect);
            let mut response = output.response;
            if let Some(key) = self.key
                && !key.text().is_empty()
            {
                // Keep the editor's monospace key column and expose the actual
                // binding separately from the translated command name.
                ui.ctx().accesskit_node_builder(response.id, |node| node.set_keyboard_shortcut(key.text()));
                ui.painter().text(rect.right_center() - egui::vec2(pad.x, 0.), egui::Align2::RIGHT_CENTER, key.text(), font(Type::Key), T.text_faint);
            }
            if (keyed || output.ran) && response.enabled() && !response.clicked() {
                response.flags.insert(egui::response::Flags::FAKE_PRIMARY_CLICKED);
            }
            response
        } else if let Some(selected) = self.selected {
            ToggleButton::new(label, Bind::given(selected)).id(id).show_at(ui, rect).edit.response
        } else {
            let mut button = Button::new(label).id(id);
            if in_menu {
                button = button.variant(craft::theme::Variant::GHOST);
            }
            if let Some(fill) = self.fill {
                button = button.tint(craft::theme::Rgba(fill.to_srgba_unmultiplied()));
            }
            if self.small {
                button = button.size(craft::theme::ControlSize::Sm);
            }
            button.show_at(ui, rect).response
        }
    }
}

/// Inspector pickers can contain commands, live previews and filter fields as
/// well as choices. Keep the popup in the same stack as AniCraft's menus so
/// that opening one dismisses the other and focus loss closes both.
pub struct Picker {
    widget_key: egui::IdSalt,
    value: WidgetText,
    width: Option<f32>,
    height: Option<f32>,
    truncate: bool,
}

impl Picker {
    pub fn new(widget_key: impl egui::AsIdSalt) -> Self {
        Self { widget_key: egui::IdSalt::new(widget_key), value: WidgetText::default(), width: None, height: None, truncate: false }
    }
    pub fn selected_text(mut self, value: impl Into<WidgetText>) -> Self {
        self.value = value.into();
        self
    }
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }
    pub fn height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }
    pub fn truncate(mut self) -> Self {
        self.truncate = true;
        self
    }
    pub fn show_ui<R>(self, ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<Option<R>> {
        let id = ui.make_persistent_id(self.widget_key);
        let list = id.with("popup");
        let value = self.value.text().to_owned();
        let mut width = self.width.unwrap_or(ui.spacing().combo_width);
        if !self.truncate {
            let text = self.value.into_galley(ui, Some(TextWrapMode::Extend), f32::INFINITY, TextStyle::Button);
            width = width.max(text.size().x + ui.spacing().icon_width + ui.spacing().icon_spacing + 2. * ui.spacing().button_padding.x);
        }
        let size = egui::vec2(width, ui.spacing().interact_size.y);
        let (_, rect) = ui.allocate_space(size);
        let response = Button::new(value.clone())
            .id(id)
            .frame(craft::ui::buttons::ButtonFrame::Dropdown)
            .align(craft::ui::primitives::HAlign::Start)
            .trailing_icon(craft::behavior::IconId::new("chevron_down"))
            .popup(craft::ui::contract::PopupKind::Listbox)
            .expanded(egui::Popup::is_id_open(ui.ctx(), list))
            .show_at(ui, rect)
            .response;
        let height = self.height.unwrap_or(ui.spacing().combo_height);
        let inner = egui::Popup::menu(&response)
            .id(list)
            .width(rect.width())
            .max_height_from_constrain(true)
            .style(egui::style::StyleModifier::default())
            .show(|ui| {
                ui.set_min_width(ui.available_width());
                egui::ScrollArea::vertical().max_height(height).show(ui, |ui| {
                    ui.style_mut().wrap_mode = Some(TextWrapMode::Extend);
                    contents(ui)
                }).inner
            })
            .map(|outer| outer.inner);
        if inner.is_some() {
            ui.data_mut(|d| d.insert_temp(egui::Id::unique("anicraft_picker"), list));
            ui.ctx().accesskit_node_builder(list, |node| node.set_role(egui::accesskit::Role::ListBox));
        }
        ui.ctx().accesskit_node_builder(id, |node| {
            node.set_role(egui::accesskit::Role::ComboBox);
            node.set_value(value);
            node.set_expanded(inner.is_some());
        });
        egui::InnerResponse { response, inner }
    }
}
