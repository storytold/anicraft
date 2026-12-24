//! The Craft runtime shared by the native shell, the browser and the headless editor.
//! The document, command registry, palette and font stack belong to AniCraft.
use std::sync::{Arc, OnceLock};

use craft::theme::{AppSizes, ColorToken as C, ModePins, Pins, Rgba, ThemeId};
use craft::ui::runtime::env::{RootEnv, Scale};
use craft::ui::runtime::focus::{EditSet, KeepKeys, KeyUse};
use craft::ui::runtime::frame::FrameInput;
use egui::{Context, Id};

use crate::theme::Tokens;

pub fn install(ctx: &Context) {
    ctx.add_plugin(HostNavigation);
    let spec = craft::ui::InstallSpec::new(craft::host::target::ShellInfo::default(), Arc::new(craft::window::system::NoWindows)).app_id("anicraft");
    match craft::ui::install(ctx, spec) {
        Ok(()) => ctx.add_plugin(EditorKeys),
        Err(craft::ui::InstallError::AlreadyInstalled) => (),
        Err(error) => eprintln!("AniCraft UI: {error}"), // i18n-exempt: startup diagnostic
    }
}

fn environment() -> Id {
    Id::unique("anicraft_ui_environment")
}

pub fn before_input(ctx: &Context, scale: f32) {
    if let Some(root) = ctx.data(|d| d.get_temp::<RootEnv>(environment())) {
        craft::ui::shell::embed::before_input(ctx, |_| FrameInput::new(root.scale(Scale::new(scale))));
    }
}

/// With no field focused the stage keeps the clipboard, editing chords and Tab
/// (which traverses the artwork). A focused field gets its own editing keys.
pub fn stage(ctx: &Context, id: Id) {
    let keys = KeyUse::CANVAS.with_edits(EditSet::ALL).with_keep(KeepKeys::Tab);
    craft::ui::runtime::focus::host_canvas(ctx, id, keys);
}

/// The active palette can be a user file. Use its resolved colours in both modes
/// so that a system appearance change cannot mix two palettes within one frame.
pub fn palette(ctx: &Context, t: Tokens) {
    static SIZES: OnceLock<Arc<AppSizes>> = OnceLock::new();
    let mut root =
        RootEnv::new().density(craft::theme::Size::Compact).mode(if t.dark { craft::theme::Mode::Dark } else { craft::theme::Mode::Light });
    root.sizes = SIZES.get_or_init(|| Arc::new(AppSizes::parse_or_default(include_bytes!("interface/sizes.json")))).clone();
    root.values.set(craft::ui::buttons::PushButtonLook::Filled);
    root.values.set(craft::ui::buttons::TextToggleLook::new(craft::ui::buttons::ActiveLook::Pressed).flat());
    root.values.set(craft::ui::choice::ChoiceLook::Well);
    if let Some(mut theme) = craft::theme::builtins().iter().find(|theme| theme.id == ThemeId::suite_default()).cloned()
        && let Ok(id) = ThemeId::parse("anicraft.interface")
    {
        let pins: Pins = [
            (C::SurfaceBackground, t.field),
            (C::SurfaceChrome, t.chrome),
            (C::SurfacePanel, t.panel),
            (C::SurfaceRaised, t.panel_alt),
            (C::SurfaceSunken, t.header),
            (C::SurfaceControl, t.header),
            (C::TextNormal, t.text),
            (C::TextMuted, t.text_dim),
            (C::TextFaint, t.text_faint),
            (C::TextDisabled, t.text_faint),
            (C::TextOnSelected, t.text),
            (C::LineBorder, t.border),
            (C::LineDivider, t.border),
            (C::LineFocus, t.accent),
            (
                C::LineControlEdge,
                if t.control_outline {
                    t.control_edge
                } else if t.control_hairline {
                    t.border
                } else {
                    egui::Color32::TRANSPARENT
                },
            ),
            (C::AccentSolid, t.accent),
            (C::AccentSoft, t.accent_dim),
            (C::AccentBorder, t.accent),
            (C::StateHover, t.hover),
            (C::StatePressed, t.accent_dim),
            (C::StateSelected, t.accent_dim),
            (C::StateDisabledFill, t.panel),
        ]
        .into_iter()
        .map(|(key, color)| (key, Rgba(color.to_srgba_unmultiplied())))
        .collect();
        theme
            .shape
            .get_or_insert(craft::theme::ShapeSeed { radius: None, radius_offset: None, button_radius: None, edge: None, knob: None, wells: None })
            .button_radius = Some(t.rc());
        theme.id = id;
        theme.name = "AniCraft".into();
        theme.pins = ModePins { dark: pins.clone(), light: pins };
        root = root.library_theme(Arc::new(theme));
    }
    ctx.data_mut(|d| d.insert_temp(environment(), root));
}

mod controls;
pub use controls::{Action, EditorUi, Picker, caption};
mod fields;
pub use fields::{Input, LIVE_EDITS, Number, edit_ended, entered, number_committed};

/// egui owns the focus order in its popups and modal layers. Record the traversal
/// before Craft handles input, then apply it after its focus pass.
struct HostNavigation;

impl egui::plugin::Plugin for HostNavigation {
    fn debug_name(&self) -> &'static str {
        "AniCraft dialog navigation" // i18n-exempt: internal plugin name
    }

    fn input_hook(&mut self, ctx: &Context, raw: &mut egui::RawInput) {
        use egui::{Event, FocusDirection, Key};
        let popup = egui::Popup::is_any_open(ctx);
        let picker = popup && ctx.data(|d| d.get_temp::<Id>(Id::unique("anicraft_picker"))).is_some_and(|id| egui::Popup::is_id_open(ctx, id));
        if !popup && ctx.memory(|m| m.top_modal_layer().is_none()) {
            return;
        }
        raw.events.retain(|event| {
            let Event::Key { key, pressed: true, modifiers, .. } = event else { return true };
            let direction = match key {
                Key::Tab if modifiers.shift_only() => FocusDirection::Previous,
                Key::Tab if !modifiers.any() => FocusDirection::Next,
                Key::ArrowDown if picker && !modifiers.any() => FocusDirection::Down,
                Key::ArrowUp if picker && !modifiers.any() => FocusDirection::Up,
                _ => return true,
            };
            let tab = (*key == Key::Tab).then(|| event.clone());
            ctx.data_mut(|d| d.insert_temp(Id::unique("anicraft_navigation"), (direction, tab)));
            *key != Key::Tab
        });
    }
}

/// A dialog can own Escape even when its focused field handled the cancel
/// intent. Forward one press to the editor's normal cancellation path.
struct EditorKeys;

impl egui::plugin::Plugin for EditorKeys {
    fn debug_name(&self) -> &'static str {
        "AniCraft editor keys" // i18n-exempt: internal egui plugin debug name
    }
    fn on_begin_pass(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx();
        use craft::ui::runtime::keys::{Intent, with_window_intents};
        type Traversal = (egui::FocusDirection, Option<egui::Event>);
        if let Some((direction, tab)) = ctx.data_mut(|d| d.remove_temp::<Traversal>(Id::unique("anicraft_navigation"))) {
            // Tool flyouts handle Tab by closing and traversing from the anchor.
            if let Some(tab) = tab {
                ctx.input_mut(|input| input.events.push(tab));
            }
            ctx.memory_mut(|m| m.move_focus(direction));
        }
        if with_window_intents(ctx, false, |queue| queue.take(Intent::Cancel)) || !craft::ui::runtime::keys::escape_places(ctx).is_empty() {
            ctx.input_mut(|input| {
                if !input.key_pressed(egui::Key::Escape) {
                    input.events.push(egui::Event::Key {
                        key: egui::Key::Escape,
                        physical_key: None,
                        modifiers: input.modifiers,
                        pressed: true,
                        repeat: false,
                    });
                }
            });
        }
    }
}

/// Move both Craft and host focus when a form opens with a selected field.
pub fn focus(r: &egui::Response) {
    use craft::ui::runtime::focus::{FocusTarget, request};
    request(&r.ctx, FocusTarget::Id(r.id));
}
