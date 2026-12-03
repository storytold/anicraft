//! Preferences › Code Editor (#731): the script editor's font, size, tab width, the six syntax
//! colour roles, the typing aids and the format options, with a sample that shows the format
//! options at once. The settings themselves live in the engine (`script.settings_get` and
//! `script.settings_set`) and the session draws with them; this module edits the preferences and
//! keeps the two in step.

use crate::a11y::Named;
use crate::app::App;
use crate::prefs::{FontChoice, SystemFonts};
use crate::theme::{FORM_LABEL_DIALOG as LW, Section, T, Type, form_note, form_row, section, text, with_type};
use anicraft_engine::script_settings::{BraceStyle, COLOUR_ROLES, FONT_SIZE_RANGE, ScriptSettings, TAB_WIDTH_RANGE};

/// The English key of a colour role's name, translated where it is drawn.
fn role_label(role: &str) -> &'static str {
    match role {
        "background" => tr_noop!("Background"),
        "keywords" => tr_noop!("Keywords"),
        "comments" => tr_noop!("Comments"),
        "builtins" => tr_noop!("Built-in names"),
        "strings" => tr_noop!("Strings"),
        _ => tr_noop!("Text"),
    }
}

/// The Code Editor section of Preferences.
pub(crate) fn section_ui(ui: &mut egui::Ui, s: &mut ScriptSettings, fonts: Option<&SystemFonts>, bundled: &str) {
    // Under a radio button or checkbox, notes line up with its text, not its box (as in the
    // other preference sections).
    let toggle_indent = (ui.spacing().icon_width + ui.spacing().icon_spacing - ui.spacing().item_spacing.x).max(0.0);
    section(ui, "prefs_code_editor", Section::Rule, tr!("Code Editor"), None, |ui| {
        form_row(ui, LW, tr!("Font"), |ui| {
            let current = s.font.clone().map_or(FontChoice::Bundled, FontChoice::System);
            if let Some(choice) = crate::dialogs::font_picker(ui, "pref_script_font", tr!("Code editor font"), &current, fonts.map(|f| f.monospace.as_slice()), bundled) {
                s.font = match choice {
                    FontChoice::Bundled => None,
                    FontChoice::System(name) => Some(name),
                };
            }
        });
        form_note(ui, LW, text(Type::Caption, tr!("Only monospaced families are listed, so the code's columns line up. The default is the bundled monospace.")));
        ui.add_space(4.0);
        form_row(ui, LW, tr!("Font size"), |ui| {
            with_type(ui, Type::Data, |ui| {
                ui.add(egui::DragValue::new(&mut s.font_size).range(FONT_SIZE_RANGE).speed(0.25).max_decimals(1).suffix(tr!(" pt"))).named(tr!("Code editor font size"));
            });
        });
        form_row(ui, LW, tr!("Tab width"), |ui| {
            with_type(ui, Type::Data, |ui| {
                ui.add(egui::DragValue::new(&mut s.tab_width).range(TAB_WIDTH_RANGE).speed(0.25).suffix(tr!(" spaces"))).named(tr!("Code editor tab width"));
            });
        });
        ui.add_space(4.0);
        form_row(ui, LW, tr!("Typing aids"), |ui| {
            ui.vertical(|ui| {
                crate::theme::checkbox(ui, &mut s.auto_close, text(Type::Body, tr!("Close brackets and quotes as you type")));
                crate::theme::checkbox(ui, &mut s.auto_indent, text(Type::Body, tr!("Keep the indentation when you press Return")));
                crate::theme::checkbox(ui, &mut s.code_hints, text(Type::Body, tr!("Suggest names as you type")));
                form_note(ui, toggle_indent, text(Type::Caption, tr!("The script editor follows these settings wherever it offers the aid.")));
            });
        });
        ui.add_space(4.0);
        form_row(ui, LW, tr!("Syntax colours"), |ui| {
            ui.vertical(|ui| {
                for role in COLOUR_ROLES {
                    let label = crate::i18n::t(role_label(role));
                    form_row(ui, LW, label, |ui| colour_row(ui, role, label, s));
                }
            });
        });
        form_note(ui, LW, text(Type::Caption, tr!("A colour left at “Theme default” follows the theme you chose; a colour you pick applies to the code editor only.")));
        ui.add_space(4.0);
        form_row(ui, LW, tr!("Brace style"), |ui| {
            ui.vertical(|ui| {
                for (style, label) in [(BraceStyle::SameLine, tr_noop!("Same line")), (BraceStyle::NewLine, tr_noop!("New line"))] {
                    crate::theme::radio_value(ui, &mut s.brace_style, style, text(Type::Body, crate::i18n::t(label)));
                }
                form_note(ui, toggle_indent, text(Type::Caption, tr!("Where Format Code puts a block's opening brace: at the end of the line that opens it, or on a line of its own.")));
            });
        });
        form_row(ui, LW, tr!("Format options"), |ui| {
            ui.vertical(|ui| {
                crate::theme::checkbox(ui, &mut s.break_chained_calls, text(Type::Body, tr!("Break chained calls onto new lines")));
                crate::theme::checkbox(ui, &mut s.keep_array_indentation, text(Type::Body, tr!("Keep arrays indented as written")));
                crate::theme::checkbox(ui, &mut s.space_after_keywords, text(Type::Body, tr!("Space after if, for and while")));
            });
        });
        form_note(ui, LW, text(Type::Caption, tr!("Format Code uses these options. The sample below follows each change at once.")));
        ui.add_space(4.0);
        form_row(ui, LW, tr!("Sample"), |ui| preview(ui, s));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button(text(Type::Body, tr!("Reset to Defaults"))).on_hover_text(tr!("Puts the code editor's font, colours, aids and format options back as they came.")).clicked() {
                *s = ScriptSettings::default();
            }
        });
    });
}

/// One colour role: its swatch (a click opens the picker) and a button back to the theme's.
fn colour_row(ui: &mut egui::Ui, role: &str, label: &str, s: &mut ScriptSettings) {
    let theme = crate::code_editor::theme_colour(role).to_array();
    let chosen = s.colours.get(role).flatten();
    let mut shown = chosen.unwrap_or([theme[0], theme[1], theme[2]]);
    let state = if chosen.is_some() { tr!("your colour") } else { tr!("theme default") };
    let name = tr!("{role} colour, {state}", role = label, state = state);
    if crate::colour::button(ui, &mut shown).named(&name).changed() {
        s.colours.set(role, Some(shown));
    }
    let reset = ui.add_enabled(chosen.is_some(), egui::Button::new(text(Type::Caption, tr!("Theme default")))).named(&tr!("Theme default for the {role} colour", role = label));
    if reset.clicked() {
        s.colours.set(role, None);
    }
}

/// The sample the format options are shown on, laid out in the reader's font and colours.
fn preview(ui: &mut egui::Ui, s: &ScriptSettings) {
    let text = preview_sample(s);
    let spans = anicraft_engine::doc::actions::as3::highlight::spans(&text);
    let width = ui.available_width().max(120.0);
    let job = crate::code_editor::layout_job(&text, &spans, &crate::theme::code_font(s.font_size), width, &s.colours);
    let fill = s.colours.background.map_or(T.field, crate::theme::srgb);
    egui::Frame::NONE.fill(fill).inner_margin(egui::Margin::same(6)).show(ui, |ui| {
        ui.add(egui::Label::new(job).selectable(false));
    });
}

/// The ActionScript of the sample, piece by piece: code, never interface words.
// i18n-exempt: the sample is ActionScript code, not a label.
const SAMPLE: [&str; 12] = ["function greet(name:String):void", "if", "name != \"\"", "trace(\"Hello, \" + name);", "var names:Array = [", "\"Ada\"", "\"Grace\"", "\"Alan\"", "stage.addChild(this)", ".alpha = 0.5;", "}", "];"];

/// A short ActionScript 3.0 function laid out with the format options: braces, a chained call
/// and an array literal, so each option shows at once. Pure, so a test can read what it makes.
pub(crate) fn preview_sample(s: &ScriptSettings) -> String {
    let unit = " ".repeat(s.tab_width.max(1) as usize);
    let ind = |depth: usize| unit.repeat(depth);
    // A block's opening brace, where the style puts it.
    let open = |head: String, depth: usize| match s.brace_style {
        BraceStyle::SameLine => format!("{}{} {{", ind(depth), head),
        BraceStyle::NewLine => format!("{}{}\n{}{{", ind(depth), head, ind(depth)),
    };
    let keyword = |head: &str, rest: &str| if s.space_after_keywords { format!("{head} ({rest})") } else { format!("{head}({rest})") };
    let mut out = vec![open(SAMPLE[0].into(), 0), open(keyword(SAMPLE[1], SAMPLE[2]), 1), format!("{}{}", ind(2), SAMPLE[3]), format!("{}}}", ind(1))];
    if s.keep_array_indentation {
        out.push(format!("{}{}", ind(1), SAMPLE[4]));
        for (i, name) in SAMPLE[5..8].iter().enumerate() {
            let comma = if i < 2 { "," } else { "" };
            out.push(format!("{}{name}{comma}", ind(2)));
        }
        out.push(format!("{}{}", ind(1), SAMPLE[11]));
    } else {
        out.push(format!("{}{}{}, {}, {}];", ind(1), SAMPLE[4], SAMPLE[5], SAMPLE[6], SAMPLE[7]));
    }
    if s.break_chained_calls {
        out.push(format!("{}{}", ind(1), SAMPLE[8]));
        out.push(format!("{}{}", ind(2), SAMPLE[9]));
    } else {
        out.push(format!("{}{}{}", ind(1), SAMPLE[8], SAMPLE[9]));
    }
    out.push(SAMPLE[10].into());
    out.join("\n")
}

/// Keeps the preferences with the settings the session holds, as a command may have changed them
/// (#731), and redraws with a new family at once.
pub(crate) fn sync(app: &mut App, ctx: &egui::Context) {
    if app.s.script_editor == app.prefs.script_editor {
        return;
    }
    app.prefs.script_editor = app.s.script_editor.clone();
    if app.shot.is_some() {
        return;
    }
    app.apply_prefs(ctx);
    if let Err(e) = app.prefs.save() {
        app.status_err(tr!("Could not save preferences: {e}", e = e));
    }
}
