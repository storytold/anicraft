//! Script-editor settings (#731): the code editor's font and size, tab width, the six syntax
//! colour roles, the typing aids and the format options. They are the reader's preferences, not
//! the document's: the session holds them (so a headless client can read and change them through
//! `script.settings_get` and `script.settings_set`) and the desktop app keeps them with its
//! preferences.
//!
//! A colour role of `None` means the theme's colour for that role, so every theme applies. The
//! model is bounded and [`ScriptSettings::sanitized`] clamps what a file or a command gives, so a
//! hand-edited preference can never make the editor unusable.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The editor's text size when nothing else is chosen, in points.
pub const FONT_SIZE_DEFAULT: f32 = 12.0;
/// The text size the editor accepts, in points (clamped on the way in).
pub const FONT_SIZE_RANGE: std::ops::RangeInclusive<f32> = 8.0..=32.0;
/// Spaces a tab shows as when nothing else is chosen.
pub const TAB_WIDTH_DEFAULT: u32 = 4;
/// Spaces a tab may show as.
pub const TAB_WIDTH_RANGE: std::ops::RangeInclusive<u32> = 1..=16;
/// Longest font family name kept: a family name is short; a path is not a family.
const MAX_FONT_NAME: usize = 128;

/// Where a block's opening brace goes (the format-code option).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BraceStyle {
    /// At the end of the head line: `function f() {`.
    #[default]
    SameLine,
    /// On a line of its own, under the head: `function f()` then `{`.
    NewLine,
}

impl BraceStyle {
    /// Both styles, for the preferences.
    pub const ALL: [BraceStyle; 2] = [BraceStyle::SameLine, BraceStyle::NewLine];
    /// The name the commands and the preferences file use.
    pub fn key(self) -> &'static str {
        match self {
            BraceStyle::SameLine => "same_line",
            BraceStyle::NewLine => "new_line",
        }
    }
    /// The style `key` names.
    pub fn from_key(key: &str) -> Option<BraceStyle> {
        BraceStyle::ALL.into_iter().find(|s| s.key() == key)
    }
}

/// The six syntax colour roles, in the order the preferences list them. Each is `None` (the
/// theme's colour) or an sRGB colour the reader chose.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScriptColours {
    /// Plain text: names, numbers, operators and punctuation.
    pub text: Option<[u8; 3]>,
    /// The editor's own background.
    pub background: Option<[u8; 3]>,
    /// Keywords: `var`, `function`, `return`, `if`, `for`…
    pub keywords: Option<[u8; 3]>,
    /// Comments, line and block.
    pub comments: Option<[u8; 3]>,
    /// Built-in names: types, functions and known members.
    pub builtins: Option<[u8; 3]>,
    /// String literals.
    pub strings: Option<[u8; 3]>,
}

/// The role names, as the commands and the preferences file use them.
pub const COLOUR_ROLES: [&str; 6] = ["text", "background", "keywords", "comments", "builtins", "strings"];

impl ScriptColours {
    /// The colour `role` names, or `None` when no role has that name.
    pub fn get(&self, role: &str) -> Option<Option<[u8; 3]>> {
        Some(match role {
            "text" => self.text,
            "background" => self.background,
            "keywords" => self.keywords,
            "comments" => self.comments,
            "builtins" => self.builtins,
            "strings" => self.strings,
            _ => return None,
        })
    }

    /// Sets the colour `role` names; false when no role has that name.
    pub fn set(&mut self, role: &str, colour: Option<[u8; 3]>) -> bool {
        match role {
            "text" => self.text = colour,
            "background" => self.background = colour,
            "keywords" => self.keywords = colour,
            "comments" => self.comments = colour,
            "builtins" => self.builtins = colour,
            "strings" => self.strings = colour,
            _ => return false,
        }
        true
    }

    /// The roles as `{"text": "#rrggbb" | null, …}`.
    pub fn to_json(self) -> Value {
        let mut out = serde_json::Map::new();
        for role in COLOUR_ROLES {
            out.insert(role.to_string(), self.get(role).flatten().map_or(Value::Null, |c| json!(hex(c))));
        }
        Value::Object(out)
    }
}

/// `[r, g, b]` as `#rrggbb`.
pub fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// `#rrggbb` as `[r, g, b]`; `None` for anything else (a short form, junk, a name).
pub fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let digits = s.strip_prefix('#')?;
    if digits.len() != 6 || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |at: usize| u8::from_str_radix(digits.get(at..at + 2)?, 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

/// Everything the script editor reads from the preferences.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScriptSettings {
    /// A monospace family installed on this computer; `None` is the bundled one (and the one
    /// the theme draws code with).
    pub font: Option<String>,
    /// Text size in points, within [`FONT_SIZE_RANGE`].
    pub font_size: f32,
    /// Spaces a tab shows as, within [`TAB_WIDTH_RANGE`].
    pub tab_width: u32,
    /// The six colour roles; `None` is the theme's colour.
    pub colours: ScriptColours,
    /// Close brackets and quotes as they are typed.
    pub auto_close: bool,
    /// Keep the line's indentation on Return, and indent inside a block.
    pub auto_indent: bool,
    /// Offer completions while typing.
    pub code_hints: bool,
    /// Where Format Code puts a block's opening brace.
    pub brace_style: BraceStyle,
    /// Break a chain of calls onto its own lines when formatting.
    pub break_chained_calls: bool,
    /// Leave array literals exactly as written when formatting.
    pub keep_array_indentation: bool,
    /// Keep a space between a control keyword and its `(` when formatting.
    pub space_after_keywords: bool,
}

impl Default for ScriptSettings {
    fn default() -> Self {
        ScriptSettings {
            font: None,
            font_size: FONT_SIZE_DEFAULT,
            tab_width: TAB_WIDTH_DEFAULT,
            colours: ScriptColours::default(),
            auto_close: true,
            auto_indent: true,
            code_hints: true,
            brace_style: BraceStyle::SameLine,
            break_chained_calls: false,
            keep_array_indentation: false,
            space_after_keywords: true,
        }
    }
}

impl ScriptSettings {
    /// A font family name as a setting: empty or missing is the bundled font; a name with
    /// control characters or over [`MAX_FONT_NAME`] is dropped (a hand-edited file).
    pub fn font_from(name: Option<&str>) -> Option<String> {
        let name = name?.trim();
        if name.is_empty() || name.chars().count() > MAX_FONT_NAME || name.chars().any(char::is_control) {
            return None;
        }
        Some(name.to_string())
    }

    /// Everything within its bounds, as a file or a command may not have left it.
    pub fn sanitized(mut self) -> ScriptSettings {
        self.font = ScriptSettings::font_from(self.font.as_deref());
        self.font_size = if self.font_size.is_finite() { self.font_size.clamp(*FONT_SIZE_RANGE.start(), *FONT_SIZE_RANGE.end()) } else { FONT_SIZE_DEFAULT };
        self.tab_width = self.tab_width.clamp(*TAB_WIDTH_RANGE.start(), *TAB_WIDTH_RANGE.end());
        self
    }

    /// The settings as the commands return them, with colours as `#rrggbb` (or null for the
    /// theme's).
    pub fn to_json(&self) -> Value {
        json!({
            "font": self.font,
            "font_size": self.font_size,
            "tab_width": self.tab_width,
            "colours": self.colours.to_json(),
            "auto_close": self.auto_close,
            "auto_indent": self.auto_indent,
            "code_hints": self.code_hints,
            "brace_style": self.brace_style.key(),
            "break_chained_calls": self.break_chained_calls,
            "keep_array_indentation": self.keep_array_indentation,
            "space_after_keywords": self.space_after_keywords,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_go_out_as_hex_and_come_back_clamped() {
        assert_eq!(parse_hex("#0A1b2C"), Some([10, 27, 44]));
        assert_eq!(hex([10, 27, 44]), "#0a1b2c");
        for bad in ["#abc", "0a1b2c", "#gggggg", "#0a1b2c4", "#", ""] {
            assert_eq!(parse_hex(bad), None, "{bad}");
        }
        // A hand-edited file can't put the editor out of its bounds or name a path as a font.
        let hostile = ScriptSettings { font: Some("  \u{0}x  ".into()), font_size: f32::NAN, tab_width: 0, ..ScriptSettings::default() };
        let clean = hostile.sanitized();
        assert_eq!((clean.font, clean.font_size, clean.tab_width), (None, FONT_SIZE_DEFAULT, TAB_WIDTH_RANGE.start().to_owned()));
        let long = ScriptSettings { font: Some("f".repeat(MAX_FONT_NAME + 1)), font_size: 500.0, tab_width: 99, ..ScriptSettings::default() };
        let clean = long.sanitized();
        assert_eq!((clean.font, clean.font_size, clean.tab_width), (None, *FONT_SIZE_RANGE.end(), *TAB_WIDTH_RANGE.end()));
        // Roles are named, and an unknown one is refused rather than silently dropped.
        let mut c = ScriptColours::default();
        for role in COLOUR_ROLES {
            assert!(c.set(role, Some([1, 2, 3])), "{role}");
            assert_eq!(c.get(role), Some(Some([1, 2, 3])));
        }
        assert!(!c.set("numbers", None) && c.get("numbers").is_none());
        assert_eq!(c.to_json()["keywords"], "#010203");
        assert_eq!(ScriptColours::default().to_json()["strings"], Value::Null);
    }
}
