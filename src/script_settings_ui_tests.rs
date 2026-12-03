//! Preferences › Code Editor (#731), driven as a person does: every setting is on screen with a
//! role and a name, the sample follows the format options at once, and Reset to Defaults puts
//! the editor back as it came.

use crate::script_navigator_tests::{Ui, open_panel};
use crate::script_settings_ui::preview_sample;
use anicraft_engine::Session;
use anicraft_engine::doc::sample;
use anicraft_engine::script_settings::{BraceStyle, ScriptSettings};
use egui::accesskit::{Action, NodeId, Role, Toggled};
use serde_json::json;

/// The app with Preferences open on its Code Editor section.
fn prefs() -> Ui {
    let mut ui = open_panel(Session::new(sample::interactive()));
    ui.app.open_prefs();
    ui.settle();
    ui
}

fn text_of(ui: &Ui) -> Vec<String> {
    ui.nodes.values().flat_map(|n| [n.label().map(str::to_string), n.value().map(str::to_string)]).flatten().collect()
}

/// Whether a control is switched on (egui says so with `toggled` for check boxes, radios and
/// disclosure triangles).
fn on(node: &egui::accesskit::Node) -> bool {
    node.toggled() == Some(Toggled::True)
}

fn find(ui: &Ui, name: &str) -> NodeId {
    ui.nodes.iter().find(|(_, n)| n.label() == Some(name) || n.value() == Some(name)).map(|(id, _)| *id).unwrap_or_else(|| panic!("nothing named {name:?} on screen: {:?}", text_of(ui)))
}

fn click(ui: &mut Ui, name: &str) {
    let id = find(ui, name);
    ui.act(id, Action::Click);
}

/// The sample preview's text, as the screen reader reads it.
fn sample_text(ui: &Ui) -> String {
    ui.nodes
        .values()
        .filter_map(|n| n.label().or_else(|| n.value()))
        .find(|t| t.contains("function greet") && t.contains("stage.addChild"))
        .unwrap_or_else(|| panic!("no formatted sample on screen: {:?}", text_of(ui)))
        .to_string()
}

#[test]
fn the_code_editor_section_shows_every_setting_with_a_role_and_a_name() {
    let ui = prefs();
    let texts = text_of(&ui);
    // The section itself, a disclosure the keyboard can open and close.
    let header = ui.nodes.values().find(|n| n.label() == Some("Code Editor")).expect("the Code Editor section");
    assert_eq!(header.role(), Role::DisclosureTriangle);
    assert!(on(header), "the section starts open");
    // Row labels and the controls: font, size, tab width, the three aids.
    for label in ["Font", "Font size", "Tab width", "Typing aids", "Close brackets and quotes as you type", "Keep the indentation when you press Return", "Suggest names as you type"] {
        assert!(texts.iter().any(|t| t == label), "no {label:?}: {texts:?}");
    }
    for n in ["Code editor font size", "Code editor tab width"] {
        let node = ui.nodes.values().find(|x| x.label() == Some(n)).unwrap_or_else(|| panic!("no {n}"));
        assert_eq!(node.role(), Role::SpinButton, "{n}");
    }
    // The six colour roles: a swatch named by its role and state, and a button back to the theme.
    for role in ["Text", "Background", "Keywords", "Comments", "Built-in names", "Strings"] {
        let swatch = format!("{role} colour, theme default");
        assert!(texts.contains(&swatch), "no {swatch:?}: {texts:?}");
        assert!(texts.contains(&format!("Theme default for the {role} colour")), "no reset for {role}: {texts:?}");
    }
    // The format options and the sample.
    for label in ["Same line", "New line", "Break chained calls onto new lines", "Keep arrays indented as written", "Space after if, for and while"] {
        assert!(texts.iter().any(|t| t == label), "no {label:?}: {texts:?}");
        let node = ui.nodes.values().find(|n| n.label() == Some(label)).unwrap_or_else(|| panic!("no {label}"));
        let role = node.role();
        if label == "Same line" || label == "New line" {
            assert_eq!(role, Role::RadioButton, "{label}");
        } else {
            assert_eq!(role, Role::CheckBox, "{label}");
        }
    }
    assert!(texts.iter().any(|t| t == "Reset to Defaults"), "{texts:?}");
    assert!(!sample_text(&ui).is_empty());
    // The brace style starts on its default, and the aids are on, as the model says.
    let same = ui.nodes.values().find(|n| n.label() == Some("Same line")).expect("the same line style");
    assert!(on(same));
    let close = ui.nodes.values().find(|n| n.label() == Some("Close brackets and quotes as you type")).expect("auto-close");
    assert!(on(close));
}

#[test]
fn changing_a_format_option_redraws_the_sample_at_once() {
    let mut ui = prefs();
    let joined = sample_text(&ui);
    assert!(joined.contains("if (name != \"\") {"), "the sample shows the default style: {joined}");
    assert!(joined.contains("stage.addChild(this).alpha = 0.5;"), "{joined}");
    // A chained call broken onto its own line, and the brace moved to a line of its own.
    click(&mut ui, "Break chained calls onto new lines");
    let broken = sample_text(&ui);
    assert_ne!(broken, joined, "the sample follows the option at once");
    assert!(broken.contains("stage.addChild(this)\n"), "{broken}");
    assert!(broken.contains(".alpha = 0.5;"), "nothing was dropped from the sample: {broken}");
    click(&mut ui, "New line");
    let braced = sample_text(&ui);
    assert_ne!(braced, broken);
    assert!(braced.contains("function greet(name:String):void\n{"), "the opening brace has its own line: {braced}");
    assert!(ui.app.prefs.script_editor.brace_style == BraceStyle::NewLine, "the choice reaches the settings");
    // Back to the same line, and the sample is as it started.
    click(&mut ui, "Same line");
    click(&mut ui, "Break chained calls onto new lines");
    assert_eq!(sample_text(&ui), joined);
    assert_eq!(ui.app.prefs.script_editor, ScriptSettings::default());
}

#[test]
fn the_sample_follows_every_option_and_never_changes_the_code_itself() {
    // The pure sample: each option shows, and turning each off gives the default back exactly.
    let base = ScriptSettings::default();
    let default = preview_sample(&base);
    // Breaking a chain puts white space between the call and its `.`, so compare without any.
    let code = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    let variants = [
        ScriptSettings { brace_style: BraceStyle::NewLine, ..base.clone() },
        ScriptSettings { break_chained_calls: true, ..base.clone() },
        ScriptSettings { keep_array_indentation: true, ..base.clone() },
        ScriptSettings { space_after_keywords: false, ..base.clone() },
        ScriptSettings { tab_width: 8, ..base.clone() },
    ];
    for v in variants {
        let shown = preview_sample(&v);
        assert_ne!(shown, default, "{v:?}");
        assert_eq!(code(&shown), code(&default), "formatting never changes the sample's code, only its white space: {v:?}");
    }
    let compact = preview_sample(&ScriptSettings { space_after_keywords: false, ..base.clone() });
    assert!(compact.contains("if(name != \"\")"), "{compact}");
    let arrays = preview_sample(&ScriptSettings { keep_array_indentation: true, ..base.clone() });
    assert!(arrays.contains("[\n        \"Ada\",\n"), "the array keeps its own lines: {arrays}");
}

#[test]
fn reset_to_defaults_puts_every_code_editor_setting_back() {
    let mut ui = prefs();
    // What a command changes is what Preferences shows and the sample draws.
    ui.app.run("script.settings_set", json!({"font_size": 20, "tab_width": 8, "colours": {"keywords": "#ff0000"}, "brace_style": "new_line", "auto_close": false}));
    ui.settle();
    assert_eq!((ui.app.prefs.script_editor.font_size, ui.app.prefs.script_editor.tab_width), (20.0, 8));
    assert!(sample_text(&ui).contains("function greet(name:String):void\n{"), "the editor settings reach the sample");
    assert!(text_of(&ui).iter().any(|t| t == "Keywords colour, your colour"), "the swatch says the colour is yours: {:?}", text_of(&ui));
    click(&mut ui, "Reset to Defaults");
    assert_eq!(ui.app.prefs.script_editor, ScriptSettings::default(), "every setting is back");
    let texts = text_of(&ui);
    assert!(texts.iter().any(|t| t == "Keywords colour, theme default"), "the swatch is the theme's again: {texts:?}");
    assert!(texts.iter().any(|t| t == "Same line"));
    let same = ui.nodes.values().find(|n| n.label() == Some("Same line")).expect("the same line style");
    assert!(on(same));
    assert!(sample_text(&ui).contains("stage.addChild(this).alpha = 0.5;"));
}
