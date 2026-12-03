//! Code hints for ActionScript 3.0: what to offer after a type annotation (`var x:`), after a
//! dot on a known object, class or typed variable (`stage.`, `MouseEvent.`, `mc.`), and as a
//! word being typed (Ctrl+Space).
//!
//! The hints are written here from the public ActionScript 3.0 language reference and from the
//! subset AniCraft runs ([`super`]), in our own words and data: no vendor code, wording or
//! assets. The scan is tolerant, like the editor's colouring: it reads whatever is half-typed,
//! never fails and never panics, and a name in a string or a comment is not a declaration.
//!
//! The result is a [`Completion`]: which kind of hint it is, the character range it replaces
//! (indices count characters, as the editor does), and the items already filtered by the word
//! before the caret. [`filter`] ranks prefix matches before matches inside a name, so a panel
//! can filter again as the person keeps typing.

use super::highlight::{self, Kind as SpanKind};
use super::lex::{ident_part, ident_start};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Most items one completion offers (far more than one popup lists).
pub const MAX_HINTS: usize = 200;

/// Which kind of completion a caret position asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompletionKind {
    /// A type annotation after `:` (`var x:`, `function f(e:`).
    Type,
    /// A member after `.` (`stage.`, `MouseEvent.`, `mc.`).
    Member,
    /// A word being typed, or asked for by hand (Ctrl+Space).
    Identifier,
}

/// What one hint is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HintKind {
    Class,
    Interface,
    Keyword,
    Global,
    Variable,
    Function,
    Parameter,
    Instance,
    Property,
    Method,
    Constant,
}

impl HintKind {
    /// The kind as the panel shows it, in English (the keys of the translated labels).
    pub fn label(self) -> &'static str {
        match self {
            HintKind::Class => "class",
            HintKind::Interface => "interface",
            HintKind::Keyword => "keyword",
            HintKind::Global => "global",
            HintKind::Variable => "variable",
            HintKind::Function => "function",
            HintKind::Parameter => "parameter",
            HintKind::Instance => "instance",
            HintKind::Property => "property",
            HintKind::Method => "method",
            HintKind::Constant => "constant",
        }
    }
}

/// One item in a completion: its name, what it is and its type or signature.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hint {
    pub label: String,
    pub kind: HintKind,
    pub detail: String,
}

/// What a caret position asks for: the kind, the character range being typed (from its start
/// to the end of the word), and the items that match the word before the caret.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Completion {
    pub kind: CompletionKind,
    pub replace_from: usize,
    pub replace_to: usize,
    pub items: Vec<Hint>,
}

/// What the script's timeline knows: named instances on it, each with its ActionScript type
/// (`hero` → `MovieClip`, `play_btn` → `SimpleButton`).
#[derive(Clone, Copy, Debug, Default)]
pub struct Context<'a> {
    pub instances: &'a [(String, String)],
}

/// The completion for `at` (a character index) in `src`.
pub fn complete(src: &str, at: usize, cx: &Context<'_>) -> Completion {
    let total = src.chars().count();
    let at = at.min(total);
    let from = word_start(src, at);
    let to = word_end(src, at);
    let typed = slice(src, from, at);
    let decls = declarations(src);
    let (kind, items) = if let Some(base) = member_base(src, from) {
        (CompletionKind::Member, member_hints(&base, &decls, cx))
    } else if type_annotation(src, from) {
        (CompletionKind::Type, type_hints())
    } else {
        (CompletionKind::Identifier, identifier_hints(&decls, cx))
    };
    let mut items = filter(&items, typed);
    items.truncate(MAX_HINTS);
    Completion { kind, replace_from: from, replace_to: to, items }
}

/// The kind of hint a character just typed at `at` should open on its own: a type hint after
/// `:` (not `::`), a member hint after `.` (not `..`), when the character is code and not part
/// of a string or comment.
pub fn auto_trigger(src: &str, at: usize) -> Option<CompletionKind> {
    let total = src.chars().count();
    let start = word_start(src, at.min(total));
    if start == 0 {
        return None;
    }
    let prev = char_at(src, start - 1)?;
    let prev2 = start.checked_sub(2).and_then(|i| char_at(src, i));
    let next = char_at(src, start);
    let kind = match prev {
        ':' if prev2 != Some(':') => CompletionKind::Type,
        '.' if prev2 != Some('.') && next != Some('.') && !prev2.is_some_and(|c: char| c.is_ascii_digit()) => CompletionKind::Member,
        _ => return None,
    };
    let byte = byte_of(src, start - 1);
    let span = highlight::spans(src).into_iter().find(|s| s.start <= byte && byte < s.end);
    (span.is_some_and(|s| s.kind == SpanKind::Plain)).then_some(kind)
}

/// `items` filtered by `word`: case-insensitive matches, prefix matches before matches inside a
/// name, then in name order. An empty word keeps everything.
pub fn filter(items: &[Hint], word: &str) -> Vec<Hint> {
    let needle = word.to_lowercase();
    let mut scored: Vec<(u8, String, usize, &Hint)> = items
        .iter()
        .enumerate()
        .filter_map(|(i, h)| {
            let lower = h.label.to_lowercase();
            let rank = if needle.is_empty() || lower.starts_with(&needle) {
                0
            } else if lower.contains(&needle) {
                1
            } else {
                return None;
            };
            Some((rank, lower, i, h))
        })
        .collect();
    scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)).then_with(|| a.2.cmp(&b.2)));
    scored.into_iter().map(|(_, _, _, h)| h.clone()).collect()
}

// ----- character helpers ---------------------------------------------------------------------

/// The byte offset of character index `i` (the end for one past the last).
fn byte_of(src: &str, i: usize) -> usize {
    src.char_indices().nth(i).map_or(src.len(), |(b, _)| b)
}

fn slice(src: &str, from: usize, to: usize) -> &str {
    let (a, b) = (byte_of(src, from), byte_of(src, to));
    src.get(a..b).unwrap_or("")
}

fn char_at(src: &str, i: usize) -> Option<char> {
    src.chars().nth(i)
}

/// The first character of the word that ends at `at`.
fn word_start(src: &str, at: usize) -> usize {
    let mut start = at.min(src.chars().count());
    while start > 0 && char_at(src, start - 1).is_some_and(ident_part) {
        start -= 1;
    }
    start
}

/// One past the last character of the word that starts at `at`.
fn word_end(src: &str, at: usize) -> usize {
    let total = src.chars().count();
    let mut end = at.min(total);
    while end < total && char_at(src, end).is_some_and(ident_part) {
        end += 1;
    }
    end
}

fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(ident_start) && chars.all(ident_part)
}

// ----- positions -----------------------------------------------------------------------------

/// Whether the caret after `:`, at `from`, is a type annotation: `var x:`, a function's
/// parameter (`function f(e:`) or its result (`function f():`), `for (var i:` and `catch (e:`.
fn type_annotation(src: &str, from: usize) -> bool {
    let before = slice(src, 0, from).trim_end();
    let Some(head) = before.strip_suffix(':') else { return false };
    if head.ends_with(':') {
        return false;
    }
    annotation(&tokens(head))
}

fn annotation(toks: &[Tok]) -> bool {
    match toks.last() {
        Some(Tok::Name(_)) => {
            let prev = toks.len().checked_sub(2).and_then(|i| toks.get(i));
            if matches!(prev, Some(Tok::Name(k)) if k == "var" || k == "const") {
                return true;
            }
            in_parameters(toks)
        }
        Some(Tok::Punct(')')) => function_signature(toks),
        _ => false,
    }
}

/// Inside a `(` that opens a function's, `for`'s or `catch`'s parameter list.
fn in_parameters(toks: &[Tok]) -> bool {
    let mut depth = 0i32;
    let mut open = None;
    for (i, t) in toks.iter().enumerate() {
        match t {
            Tok::Punct('(') => {
                if depth == 0 {
                    open = Some(i);
                }
                depth += 1;
            }
            Tok::Punct(')') => depth -= 1,
            _ => {}
        }
    }
    let Some(open) = open.filter(|_| depth > 0) else { return false };
    toks[..open].iter().rev().take(12).any(|t| matches!(t, Tok::Name(k) if matches!(k.as_str(), "function" | "for" | "catch" | "each")))
}

/// After a function's closing `)`, as in `function f():`.
fn function_signature(toks: &[Tok]) -> bool {
    let mut depth = 0i32;
    let mut open = None;
    for (i, t) in toks.iter().enumerate().rev() {
        match t {
            Tok::Punct(')') => depth += 1,
            Tok::Punct('(') => {
                depth -= 1;
                if depth == 0 {
                    open = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(open) = open else { return false };
    toks[..open].iter().rev().take(16).any(|t| matches!(t, Tok::Name(k) if k == "function"))
}

/// The dotted name just before the `.` that ends the text before the word at `from`.
fn member_base(src: &str, from: usize) -> Option<String> {
    let before = slice(src, 0, from);
    let dotless = before.trim_end().strip_suffix('.')?;
    if dotless.ends_with('.') {
        return None;
    }
    let head = dotless.trim_end();
    // `1.` is a number being typed, not a member access.
    if head.chars().last().is_some_and(|c| c.is_ascii_digit()) {
        return None;
    }
    let chars: Vec<char> = head.chars().collect();
    let mut i = chars.len();
    while i > 0 && (ident_part(chars[i - 1]) || chars[i - 1] == '.') {
        i -= 1;
    }
    let chain: String = chars[i..].iter().collect();
    let chain = chain.trim_matches('.');
    (!chain.is_empty()).then(|| chain.to_string())
}

// ----- declarations --------------------------------------------------------------------------

/// A token the hint scanner needs: a name, or punctuation. Strings, comments, numbers and
/// white space are skipped, so a `var` in a comment declares nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Tok {
    Name(String),
    Punct(char),
}

fn tokens(src: &str) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < src.len() {
        let rest = src.get(at..).unwrap_or_default();
        let Some(c) = rest.chars().next() else { break };
        if c.is_whitespace() || c == '\u{feff}' {
            at += c.len_utf8();
        } else if rest.starts_with("//") {
            at += rest.find('\n').map_or(rest.len(), |i| i + 1);
        } else if rest.starts_with("/*") {
            at += rest.find("*/").map_or(rest.len(), |i| i + 2);
        } else if c == '"' || c == '\'' {
            at += c.len_utf8();
            while at < src.len() {
                let d = src.get(at..).and_then(|s| s.chars().next()).unwrap_or('\0');
                at += d.len_utf8();
                if d == '\\' {
                    if let Some(e) = src.get(at..).and_then(|s| s.chars().next()) {
                        at += e.len_utf8();
                    }
                } else if d == c || d == '\n' || d == '\r' {
                    break;
                }
            }
        } else if ident_start(c) {
            let from = at;
            at += c.len_utf8();
            while at < src.len() && src.get(at..).and_then(|s| s.chars().next()).is_some_and(ident_part) {
                at += src.get(at..).and_then(|s| s.chars().next()).map_or(1, char::len_utf8);
            }
            out.push(Tok::Name(src.get(from..at).unwrap_or_default().to_string()));
        } else if c.is_ascii_digit() {
            at += c.len_utf8();
            while at < src.len() && src.get(at..).and_then(|s| s.chars().next()).is_some_and(|d| d.is_ascii_alphanumeric() || d == '.') {
                at += src.get(at..).and_then(|s| s.chars().next()).map_or(1, char::len_utf8);
            }
        } else {
            out.push(Tok::Punct(c));
            at += c.len_utf8();
        }
    }
    out
}

/// The `var`, `const` and `function` names a script declares, function parameters included.
fn declarations(src: &str) -> Vec<Hint> {
    let toks = tokens(src);
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            Tok::Name(k) if k == "var" || k == "const" => i = declarators(&toks, i + 1, k == "const", &mut out),
            Tok::Name(k) if k == "function" => i = function_decl(&toks, i + 1, &mut out),
            _ => i += 1,
        }
    }
    out
}

fn declarators(toks: &[Tok], mut i: usize, constant: bool, out: &mut Vec<Hint>) -> usize {
    loop {
        let Some(Tok::Name(name)) = toks.get(i) else { return i };
        let name = name.clone();
        i += 1;
        let mut ty = "Any".to_string();
        if matches!(toks.get(i), Some(Tok::Punct(':'))) {
            if let Some(Tok::Name(t)) = toks.get(i + 1) {
                ty = t.clone();
                i += 2;
            } else {
                i += 1;
            }
        }
        out.push(Hint { label: name, kind: if constant { HintKind::Constant } else { HintKind::Variable }, detail: ty });
        // A value being given: skip it to the next `,` or `;` at this level.
        let mut depth = 0i32;
        while let Some(t) = toks.get(i) {
            match t {
                Tok::Punct('(' | '[' | '{') => depth += 1,
                Tok::Punct(')' | ']' | '}') => {
                    if depth > 0 {
                        depth -= 1;
                    }
                }
                Tok::Punct(',') if depth == 0 => {
                    i += 1;
                    break;
                }
                Tok::Punct(';') if depth == 0 => return i + 1,
                _ => {}
            }
            i += 1;
        }
        if !matches!(toks.get(i), Some(Tok::Name(_))) {
            return i;
        }
    }
}

fn function_decl(toks: &[Tok], mut i: usize, out: &mut Vec<Hint>) -> usize {
    let mut name = None;
    if let Some(Tok::Name(n)) = toks.get(i) {
        name = Some(n.clone());
        i += 1;
    }
    if !matches!(toks.get(i), Some(Tok::Punct('('))) {
        return i;
    }
    i += 1;
    let mut depth = 1i32;
    let mut want = true;
    while i < toks.len() && depth > 0 {
        match &toks[i] {
            Tok::Punct('(') => {
                depth += 1;
                want = false;
                i += 1;
            }
            Tok::Punct(')') => {
                depth -= 1;
                want = false;
                i += 1;
            }
            Tok::Punct(',') if depth == 1 => {
                want = true;
                i += 1;
            }
            Tok::Name(p) if depth == 1 && want => {
                let p = p.clone();
                i += 1;
                want = false;
                let mut ty = "Any".to_string();
                if matches!(toks.get(i), Some(Tok::Punct(':'))) {
                    if let Some(Tok::Name(t)) = toks.get(i + 1) {
                        ty = t.clone();
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
                out.push(Hint { label: p, kind: HintKind::Parameter, detail: ty });
            }
            _ => {
                want = false;
                i += 1;
            }
        }
    }
    let mut result = "void".to_string();
    if matches!(toks.get(i), Some(Tok::Punct(':'))) {
        if let Some(Tok::Name(t)) = toks.get(i + 1) {
            result = t.clone();
            i += 2;
        } else {
            i += 1;
        }
    }
    if let Some(name) = name {
        out.push(Hint { label: name, kind: HintKind::Function, detail: format!("():{result}") });
    }
    i
}

// ----- what to offer -------------------------------------------------------------------------

fn type_hints() -> Vec<Hint> {
    let mut out: Vec<Hint> =
        CLASSES.iter().map(|c| Hint { label: c.name.to_string(), kind: HintKind::Class, detail: c.package.to_string() }).collect();
    out.push(Hint { label: "void".into(), kind: HintKind::Class, detail: "top level".into() });
    out
}

fn identifier_hints(decls: &[Hint], cx: &Context<'_>) -> Vec<Hint> {
    let mut out = decls.to_vec();
    for (name, ty) in cx.instances {
        if is_ident(name) {
            out.push(Hint { label: name.clone(), kind: HintKind::Instance, detail: ty.clone() });
        }
    }
    for (label, kind, detail) in GLOBALS {
        out.push(Hint { label: (*label).into(), kind: *kind, detail: (*detail).into() });
    }
    for c in CLASSES {
        out.push(Hint { label: c.name.into(), kind: HintKind::Class, detail: c.package.into() });
    }
    for k in KEYWORDS {
        out.push(Hint { label: (*k).into(), kind: HintKind::Keyword, detail: "keyword".into() });
    }
    dedupe(out)
}

fn member_hints(base: &str, decls: &[Hint], cx: &Context<'_>) -> Vec<Hint> {
    let mut parts = base.split('.').filter(|s| !s.is_empty());
    let Some(first) = parts.next() else { return Vec::new() };
    let (mut current, mut is_class) = if matches!(first, "this" | "root") {
        ("MovieClip".to_string(), false)
    } else if first == "stage" {
        ("Stage".to_string(), false)
    } else if let Some((_, ty)) = cx.instances.iter().find(|(name, _)| name == first) {
        (ty.clone(), false)
    } else if let Some(ty) = declared_type(first, decls) {
        (ty.to_string(), false)
    } else if let Some(c) = class_info(first) {
        (c.name.to_string(), true)
    } else {
        return Vec::new();
    };
    for part in parts {
        let Some(ty) = member_type(&current, part, is_class) else { return Vec::new() };
        current = ty;
        is_class = false;
    }
    if is_class { class_members(&current) } else { instance_members(&current) }
}

fn declared_type<'a>(name: &str, decls: &'a [Hint]) -> Option<&'a str> {
    decls
        .iter()
        .find(|h| h.label == name && matches!(h.kind, HintKind::Variable | HintKind::Constant | HintKind::Parameter))
        .map(|h| h.detail.as_str())
}

fn member_type(ty: &str, member: &str, is_class: bool) -> Option<String> {
    let table = if is_class { class_members(ty) } else { instance_members(ty) };
    let hint = table.into_iter().find(|h| h.label == member)?;
    class_info(&hint.detail).map(|c| c.name.to_string())
}

fn class_members(ty: &str) -> Vec<Hint> {
    let Some(info) = class_info(ty) else { return Vec::new() };
    info.statics.iter().map(|(label, kind, detail)| Hint { label: (*label).into(), kind: *kind, detail: (*detail).into() }).collect()
}

fn instance_members(ty: &str) -> Vec<Hint> {
    let tables: &[&[(&str, HintKind, &str)]] = match ty {
        "MovieClip" => &[DISPLAY, EVENT_DISPATCHER, INTERACTIVE, DISPLAY_CONTAINER, SPRITE, MOVIECLIP],
        "Sprite" => &[DISPLAY, EVENT_DISPATCHER, INTERACTIVE, DISPLAY_CONTAINER, SPRITE],
        "SimpleButton" => &[DISPLAY, EVENT_DISPATCHER, INTERACTIVE, SIMPLEBUTTON],
        "DisplayObjectContainer" => &[DISPLAY, EVENT_DISPATCHER, DISPLAY_CONTAINER],
        "DisplayObject" => &[DISPLAY, EVENT_DISPATCHER],
        "InteractiveObject" => &[DISPLAY, EVENT_DISPATCHER, INTERACTIVE],
        "TextField" => &[DISPLAY, EVENT_DISPATCHER, INTERACTIVE, TEXTFIELD],
        "Stage" => &[DISPLAY, EVENT_DISPATCHER, DISPLAY_CONTAINER, STAGE],
        "Event" => &[EVENT],
        "MouseEvent" => &[EVENT, MOUSEEVENT],
        "KeyboardEvent" => &[EVENT, KEYBOARDEVENT],
        "TimerEvent" => &[EVENT, TIMEREVENT],
        "TextEvent" => &[EVENT, TEXTEVENT],
        "FocusEvent" => &[EVENT, FOCUSEVENT],
        "Sound" => &[SOUND],
        "SoundChannel" => &[SOUNDCHANNEL],
        "SoundTransform" => &[SOUNDTRANSFORM],
        "Timer" => &[TIMER],
        "Point" => &[POINT],
        "Rectangle" => &[RECTANGLE],
        "Matrix" => &[MATRIX],
        "ColorTransform" => &[COLORTRANSFORM],
        "Array" | "Vector" => &[ARRAY],
        "String" => &[STRING],
        "Number" | "int" | "uint" => &[NUMBER],
        "Boolean" => &[BOOLEAN],
        "Object" => &[OBJECT],
        "Date" => &[DATE],
        "RegExp" => &[REGEXP],
        "Transform" => &[TRANSFORM],
        _ => &[],
    };
    let mut out = Vec::new();
    for table in tables {
        out.extend(table.iter().map(|(label, kind, detail)| Hint { label: (*label).into(), kind: *kind, detail: (*detail).into() }));
    }
    dedupe(out)
}

fn dedupe(items: Vec<Hint>) -> Vec<Hint> {
    let mut seen = BTreeSet::new();
    items.into_iter().filter(|h| seen.insert(h.label.clone())).collect()
}

// ----- the classes ---------------------------------------------------------------------------

struct ClassInfo {
    name: &'static str,
    package: &'static str,
    statics: &'static [(&'static str, HintKind, &'static str)],
}

const P: HintKind = HintKind::Property;
const M: HintKind = HintKind::Method;
const C: HintKind = HintKind::Constant;

const CLASSES: &[ClassInfo] = &[
    ClassInfo { name: "int", package: "top level", statics: &[] },
    ClassInfo { name: "uint", package: "top level", statics: &[] },
    ClassInfo { name: "Number", package: "top level", statics: NUMBER_STATIC },
    ClassInfo { name: "String", package: "top level", statics: STRING_STATIC },
    ClassInfo { name: "Boolean", package: "top level", statics: &[] },
    ClassInfo { name: "Object", package: "top level", statics: &[] },
    ClassInfo { name: "Array", package: "top level", statics: &[] },
    ClassInfo { name: "Vector", package: "top level", statics: &[] },
    ClassInfo { name: "Math", package: "top level", statics: MATH_STATIC },
    ClassInfo { name: "Date", package: "top level", statics: &[] },
    ClassInfo { name: "RegExp", package: "top level", statics: &[] },
    ClassInfo { name: "Function", package: "top level", statics: &[] },
    ClassInfo { name: "Class", package: "top level", statics: &[] },
    ClassInfo { name: "Namespace", package: "top level", statics: &[] },
    ClassInfo { name: "XML", package: "top level", statics: &[] },
    ClassInfo { name: "XMLList", package: "top level", statics: &[] },
    ClassInfo { name: "MovieClip", package: "flash.display", statics: &[] },
    ClassInfo { name: "Sprite", package: "flash.display", statics: &[] },
    ClassInfo { name: "SimpleButton", package: "flash.display", statics: &[] },
    ClassInfo { name: "DisplayObject", package: "flash.display", statics: &[] },
    ClassInfo { name: "DisplayObjectContainer", package: "flash.display", statics: &[] },
    ClassInfo { name: "InteractiveObject", package: "flash.display", statics: &[] },
    ClassInfo { name: "Shape", package: "flash.display", statics: &[] },
    ClassInfo { name: "Stage", package: "flash.display", statics: &[] },
    ClassInfo { name: "TextField", package: "flash.display", statics: &[] },
    ClassInfo { name: "Bitmap", package: "flash.display", statics: &[] },
    ClassInfo { name: "BitmapData", package: "flash.display", statics: &[] },
    ClassInfo { name: "Graphics", package: "flash.display", statics: &[] },
    ClassInfo { name: "Loader", package: "flash.display", statics: &[] },
    ClassInfo { name: "LoaderInfo", package: "flash.display", statics: &[] },
    ClassInfo { name: "Transform", package: "flash.geom", statics: &[] },
    ClassInfo { name: "Scene", package: "flash.display", statics: &[] },
    ClassInfo { name: "BlendMode", package: "flash.display", statics: &[] },
    ClassInfo { name: "Event", package: "flash.events", statics: EVENT_STATIC },
    ClassInfo { name: "MouseEvent", package: "flash.events", statics: MOUSEEVENT_STATIC },
    ClassInfo { name: "KeyboardEvent", package: "flash.events", statics: KEYBOARDEVENT_STATIC },
    ClassInfo { name: "TimerEvent", package: "flash.events", statics: TIMEREVENT_STATIC },
    ClassInfo { name: "TextEvent", package: "flash.events", statics: TEXTEVENT_STATIC },
    ClassInfo { name: "FocusEvent", package: "flash.events", statics: FOCUSEVENT_STATIC },
    ClassInfo { name: "IOErrorEvent", package: "flash.events", statics: &[] },
    ClassInfo { name: "ProgressEvent", package: "flash.events", statics: &[] },
    ClassInfo { name: "SecurityErrorEvent", package: "flash.events", statics: &[] },
    ClassInfo { name: "NetStatusEvent", package: "flash.events", statics: &[] },
    ClassInfo { name: "Keyboard", package: "flash.ui", statics: KEYBOARD_STATIC },
    ClassInfo { name: "Mouse", package: "flash.ui", statics: MOUSE_STATIC },
    ClassInfo { name: "Sound", package: "flash.media", statics: &[] },
    ClassInfo { name: "SoundChannel", package: "flash.media", statics: &[] },
    ClassInfo { name: "SoundTransform", package: "flash.media", statics: &[] },
    ClassInfo { name: "SoundMixer", package: "flash.media", statics: &[] },
    ClassInfo { name: "Video", package: "flash.media", statics: &[] },
    ClassInfo { name: "Camera", package: "flash.media", statics: &[] },
    ClassInfo { name: "Microphone", package: "flash.media", statics: &[] },
    ClassInfo { name: "Point", package: "flash.geom", statics: POINT_STATIC },
    ClassInfo { name: "Rectangle", package: "flash.geom", statics: &[] },
    ClassInfo { name: "Matrix", package: "flash.geom", statics: &[] },
    ClassInfo { name: "ColorTransform", package: "flash.geom", statics: &[] },
    ClassInfo { name: "Timer", package: "flash.utils", statics: &[] },
    ClassInfo { name: "ByteArray", package: "flash.utils", statics: &[] },
    ClassInfo { name: "Dictionary", package: "flash.utils", statics: &[] },
    ClassInfo { name: "URLLoader", package: "flash.net", statics: &[] },
    ClassInfo { name: "URLRequest", package: "flash.net", statics: &[] },
    ClassInfo { name: "URLVariables", package: "flash.net", statics: &[] },
    ClassInfo { name: "LocalConnection", package: "flash.net", statics: &[] },
    ClassInfo { name: "NetConnection", package: "flash.net", statics: &[] },
    ClassInfo { name: "NetStream", package: "flash.net", statics: &[] },
    ClassInfo { name: "SharedObject", package: "flash.net", statics: &[] },
    ClassInfo { name: "FileReference", package: "flash.net", statics: &[] },
    ClassInfo { name: "Capabilities", package: "flash.system", statics: CAPABILITIES_STATIC },
    ClassInfo { name: "Security", package: "flash.system", statics: &[] },
    ClassInfo { name: "System", package: "flash.system", statics: SYSTEM_STATIC },
    ClassInfo { name: "LoaderContext", package: "flash.system", statics: &[] },
    ClassInfo { name: "TextFormat", package: "flash.text", statics: &[] },
    ClassInfo { name: "TextLineMetrics", package: "flash.text", statics: &[] },
    ClassInfo { name: "StaticText", package: "flash.text", statics: &[] },
    ClassInfo { name: "Font", package: "flash.text", statics: &[] },
];

fn class_info(name: &str) -> Option<&'static ClassInfo> {
    CLASSES.iter().find(|c| c.name == name)
}

// ----- member tables -------------------------------------------------------------------------

const DISPLAY: &[(&str, HintKind, &str)] = &[
    ("x", P, "Number"),
    ("y", P, "Number"),
    ("alpha", P, "Number"),
    ("visible", P, "Boolean"),
    ("rotation", P, "Number"),
    ("scaleX", P, "Number"),
    ("scaleY", P, "Number"),
    ("width", P, "Number"),
    ("height", P, "Number"),
    ("name", P, "String"),
    ("parent", P, "DisplayObjectContainer"),
    ("root", P, "DisplayObject"),
    ("stage", P, "Stage"),
    ("mouseX", P, "Number"),
    ("mouseY", P, "Number"),
    ("transform", P, "Transform"),
    ("filters", P, "Array"),
    ("blendMode", P, "String"),
    ("cacheAsBitmap", P, "Boolean"),
    ("mask", P, "DisplayObject"),
];

const EVENT_DISPATCHER: &[(&str, HintKind, &str)] = &[
    ("addEventListener", M, "(type:String, listener:Function, useCapture:Boolean = false, priority:int = 0, useWeakReference:Boolean = false):void"),
    ("removeEventListener", M, "(type:String, listener:Function, useCapture:Boolean = false):void"),
    ("dispatchEvent", M, "(event:Event):Boolean"),
    ("hasEventListener", M, "(type:String):Boolean"),
    ("willTrigger", M, "(type:String):Boolean"),
];

const INTERACTIVE: &[(&str, HintKind, &str)] = &[
    ("enabled", P, "Boolean"),
    ("tabEnabled", P, "Boolean"),
    ("tabIndex", P, "int"),
    ("focusRect", P, "Object"),
    ("mouseEnabled", P, "Boolean"),
    ("doubleClickEnabled", P, "Boolean"),
];

const DISPLAY_CONTAINER: &[(&str, HintKind, &str)] = &[
    ("numChildren", P, "int"),
    ("addChild", M, "(child:DisplayObject):DisplayObject"),
    ("addChildAt", M, "(child:DisplayObject, index:int):DisplayObject"),
    ("removeChild", M, "(child:DisplayObject):DisplayObject"),
    ("removeChildAt", M, "(index:int):DisplayObject"),
    ("getChildAt", M, "(index:int):DisplayObject"),
    ("getChildByName", M, "(name:String):DisplayObject"),
    ("getChildIndex", M, "(child:DisplayObject):int"),
    ("setChildIndex", M, "(child:DisplayObject, index:int):void"),
    ("contains", M, "(child:DisplayObject):Boolean"),
    ("swapChildren", M, "(child1:DisplayObject, child2:DisplayObject):void"),
    ("swapChildrenAt", M, "(index1:int, index2:int):void"),
    ("removeChildren", M, "(beginIndex:int = 0, endIndex:int = 2147483647):void"),
];

const SPRITE: &[(&str, HintKind, &str)] = &[
    ("graphics", P, "Graphics"),
    ("buttonMode", P, "Boolean"),
    ("useHandCursor", P, "Boolean"),
    ("hitArea", P, "Sprite"),
    ("soundTransform", P, "SoundTransform"),
    ("startDrag", M, "(lockCenter:Boolean = false, bounds:Rectangle = null):void"),
    ("stopDrag", M, "():void"),
];

const MOVIECLIP: &[(&str, HintKind, &str)] = &[
    ("currentFrame", P, "int"),
    ("totalFrames", P, "int"),
    ("currentLabel", P, "String"),
    ("framesLoaded", P, "int"),
    ("play", M, "():void"),
    ("stop", M, "():void"),
    ("gotoAndPlay", M, "(frame:Object, scene:String = null):void"),
    ("gotoAndStop", M, "(frame:Object, scene:String = null):void"),
    ("nextFrame", M, "():void"),
    ("prevFrame", M, "():void"),
    ("addFrameScript", M, "(frame:int, method:Function):void"),
];

const SIMPLEBUTTON: &[(&str, HintKind, &str)] = &[
    ("upState", P, "DisplayObject"),
    ("overState", P, "DisplayObject"),
    ("downState", P, "DisplayObject"),
    ("hitTestState", P, "DisplayObject"),
    ("trackAsMenu", P, "Boolean"),
    ("soundTransform", P, "SoundTransform"),
];

const STAGE: &[(&str, HintKind, &str)] = &[
    ("align", P, "String"),
    ("displayState", P, "String"),
    ("frameRate", P, "Number"),
    ("quality", P, "String"),
    ("scaleMode", P, "String"),
    ("stageFocusRect", P, "Boolean"),
    ("stageWidth", P, "int"),
    ("stageHeight", P, "int"),
    ("fullScreenWidth", P, "int"),
    ("fullScreenHeight", P, "int"),
    ("color", P, "uint"),
    ("focus", P, "InteractiveObject"),
    ("softKeyboardRect", P, "Rectangle"),
    ("invalidate", M, "():void"),
];

const TEXTFIELD: &[(&str, HintKind, &str)] = &[
    ("text", P, "String"),
    ("htmlText", P, "String"),
    ("length", P, "int"),
    ("maxChars", P, "int"),
    ("restrict", P, "String"),
    ("type", P, "String"),
    ("selectable", P, "Boolean"),
    ("border", P, "Boolean"),
    ("background", P, "Boolean"),
    ("backgroundColor", P, "uint"),
    ("borderColor", P, "uint"),
    ("textColor", P, "uint"),
    ("textWidth", P, "Number"),
    ("textHeight", P, "Number"),
    ("numLines", P, "int"),
    ("multiline", P, "Boolean"),
    ("wordWrap", P, "Boolean"),
    ("defaultTextFormat", P, "TextFormat"),
    ("appendText", M, "(newText:String):void"),
    ("getLineIndexAtPoint", M, "(x:Number, y:Number):int"),
    ("getLineLength", M, "(lineIndex:int):int"),
    ("getLineText", M, "(lineIndex:int):String"),
    ("setSelection", M, "(beginIndex:int, endIndex:int):void"),
    ("getCharIndexAtPoint", M, "(x:Number, y:Number):int"),
    ("getFirstCharInParagraph", M, "(charIndex:int):int"),
];

const EVENT: &[(&str, HintKind, &str)] = &[
    ("type", P, "String"),
    ("target", P, "Object"),
    ("currentTarget", P, "Object"),
    ("bubbles", P, "Boolean"),
    ("cancelable", P, "Boolean"),
    ("eventPhase", P, "uint"),
    ("clone", M, "():Event"),
    ("stopPropagation", M, "():void"),
    ("stopImmediatePropagation", M, "():void"),
    ("preventDefault", M, "():void"),
    ("isDefaultPrevented", M, "():Boolean"),
    ("formatToString", M, "(className:String, ...args):String"),
];

const MOUSEEVENT: &[(&str, HintKind, &str)] = &[
    ("altKey", P, "Boolean"),
    ("buttonDown", P, "Boolean"),
    ("clickCount", P, "int"),
    ("ctrlKey", P, "Boolean"),
    ("delta", P, "int"),
    ("localX", P, "Number"),
    ("localY", P, "Number"),
    ("relatedObject", P, "InteractiveObject"),
    ("shiftKey", P, "Boolean"),
    ("stageX", P, "Number"),
    ("stageY", P, "Number"),
    ("updateAfterEvent", M, "():void"),
];

const KEYBOARDEVENT: &[(&str, HintKind, &str)] = &[
    ("altKey", P, "Boolean"),
    ("charCode", P, "uint"),
    ("ctrlKey", P, "Boolean"),
    ("commandKey", P, "Boolean"),
    ("controlKey", P, "Boolean"),
    ("keyCode", P, "uint"),
    ("keyLocation", P, "uint"),
    ("shiftKey", P, "Boolean"),
    ("updateAfterEvent", M, "():void"),
];

const TIMEREVENT: &[(&str, HintKind, &str)] = &[("updateAfterEvent", M, "():void")];
const TEXTEVENT: &[(&str, HintKind, &str)] = &[("text", P, "String"), ("updateAfterEvent", M, "():void")];
const FOCUSEVENT: &[(&str, HintKind, &str)] = &[
    ("relatedObject", P, "InteractiveObject"),
    ("shiftKey", P, "Boolean"),
    ("keyCode", P, "uint"),
    ("direction", P, "String"),
    ("isRelatedObjectInaccessible", P, "Boolean"),
];

const SOUND: &[(&str, HintKind, &str)] = &[
    ("length", P, "Number"),
    ("bytesLoaded", P, "int"),
    ("bytesTotal", P, "int"),
    ("url", P, "String"),
    ("id3", P, "Object"),
    ("play", M, "(startTime:Number = 0, loops:int = 0, sndTransform:SoundTransform = null):SoundChannel"),
    ("load", M, "(stream:URLRequest, context:SoundLoaderContext = null):void"),
    ("close", M, "():void"),
];

const SOUNDCHANNEL: &[(&str, HintKind, &str)] = &[("position", P, "Number"), ("soundTransform", P, "SoundTransform"), ("stop", M, "():void")];

const SOUNDTRANSFORM: &[(&str, HintKind, &str)] = &[
    ("volume", P, "Number"),
    ("pan", P, "Number"),
    ("leftToLeft", P, "Number"),
    ("leftToRight", P, "Number"),
    ("rightToLeft", P, "Number"),
    ("rightToRight", P, "Number"),
    ("concat", M, "(other:SoundTransform):void"),
];

const TIMER: &[(&str, HintKind, &str)] = &[
    ("currentCount", P, "int"),
    ("delay", P, "Number"),
    ("repeatCount", P, "int"),
    ("running", P, "Boolean"),
    ("start", M, "():void"),
    ("stop", M, "():void"),
    ("reset", M, "():void"),
];

const POINT: &[(&str, HintKind, &str)] = &[
    ("x", P, "Number"),
    ("y", P, "Number"),
    ("length", P, "Number"),
    ("add", M, "(v:Point):Point"),
    ("subtract", M, "(v:Point):Point"),
    ("normalize", M, "(thickness:Number):void"),
    ("offset", M, "(dx:Number, dy:Number):void"),
    ("clone", M, "():Point"),
    ("distance", M, "(pt1:Point, pt2:Point):Number"),
    ("interpolate", M, "(pt1:Point, pt2:Point, f:Number):Point"),
    ("polar", M, "(len:Number, angle:Number):Point"),
    ("equals", M, "(toCompare:Point):Boolean"),
];

const RECTANGLE: &[(&str, HintKind, &str)] = &[
    ("x", P, "Number"),
    ("y", P, "Number"),
    ("width", P, "Number"),
    ("height", P, "Number"),
    ("left", P, "Number"),
    ("right", P, "Number"),
    ("top", P, "Number"),
    ("bottom", P, "Number"),
    ("topLeft", P, "Point"),
    ("bottomRight", P, "Point"),
    ("size", P, "Point"),
    ("clone", M, "():Rectangle"),
    ("contains", M, "(x:Number, y:Number):Boolean"),
    ("containsPoint", M, "(point:Point):Boolean"),
    ("containsRect", M, "(rect:Rectangle):Boolean"),
    ("equals", M, "(toCompare:Rectangle):Boolean"),
    ("inflate", M, "(dx:Number, dy:Number):void"),
    ("inflatePoint", M, "(point:Point):void"),
    ("intersection", M, "(toIntersect:Rectangle):Rectangle"),
    ("isEmpty", M, "():Boolean"),
    ("offset", M, "(dx:Number, dy:Number):void"),
    ("offsetPoint", M, "(point:Point):void"),
    ("setEmpty", M, "():void"),
    ("union", M, "(toUnion:Rectangle):Rectangle"),
];

const MATRIX: &[(&str, HintKind, &str)] = &[
    ("a", P, "Number"),
    ("b", P, "Number"),
    ("c", P, "Number"),
    ("d", P, "Number"),
    ("tx", P, "Number"),
    ("ty", P, "Number"),
    ("clone", M, "():Matrix"),
    ("concat", M, "(m:Matrix):void"),
    ("createBox", M, "(scaleX:Number, scaleY:Number, rotation:Number = 0, tx:Number = 0, ty:Number = 0):void"),
    ("createGradientBox", M, "(width:Number, height:Number, rotation:Number = 0, tx:Number = 0, ty:Number = 0):void"),
    ("deltaTransformPoint", M, "(point:Point):Point"),
    ("identity", M, "():void"),
    ("invert", M, "():void"),
    ("rotate", M, "(angle:Number):void"),
    ("scale", M, "(sx:Number, sy:Number):void"),
    ("transformPoint", M, "(point:Point):Point"),
    ("translate", M, "(dx:Number, dy:Number):void"),
];

const COLORTRANSFORM: &[(&str, HintKind, &str)] = &[
    ("alphaMultiplier", P, "Number"),
    ("alphaOffset", P, "Number"),
    ("blueMultiplier", P, "Number"),
    ("blueOffset", P, "Number"),
    ("color", P, "uint"),
    ("greenMultiplier", P, "Number"),
    ("greenOffset", P, "Number"),
    ("redMultiplier", P, "Number"),
    ("redOffset", P, "Number"),
    ("concat", M, "(second:ColorTransform):void"),
    ("toString", M, "():String"),
];

const ARRAY: &[(&str, HintKind, &str)] = &[
    ("length", P, "uint"),
    ("concat", M, "(...args):Array"),
    ("join", M, "(sep:String = \",\"):String"),
    ("pop", M, "():Object"),
    ("push", M, "(...args):uint"),
    ("reverse", M, "():Array"),
    ("shift", M, "():Object"),
    ("slice", M, "(startIndex:int = 0, endIndex:int = 16777215):Array"),
    ("splice", M, "(startIndex:int, deleteCount:uint, ...items):Array"),
    ("sort", M, "(compareFunction:Function = null):Array"),
    ("sortOn", M, "(fieldName:Object, options:Object = null):Array"),
    ("unshift", M, "(...args):uint"),
    ("indexOf", M, "(searchElement:Object, fromIndex:int = 0):int"),
    ("lastIndexOf", M, "(searchElement:Object, fromIndex:int = 16777215):int"),
    ("forEach", M, "(callback:Function, thisObject:Object = null):void"),
    ("map", M, "(callback:Function, thisObject:Object = null):Array"),
    ("filter", M, "(callback:Function, thisObject:Object = null):Array"),
    ("every", M, "(callback:Function, thisObject:Object = null):Boolean"),
    ("some", M, "(callback:Function, thisObject:Object = null):Boolean"),
];

const STRING: &[(&str, HintKind, &str)] = &[
    ("length", P, "int"),
    ("charAt", M, "(index:Number = 0):String"),
    ("charCodeAt", M, "(index:Number = 0):Number"),
    ("indexOf", M, "(val:String, startIndex:Number = 0):int"),
    ("lastIndexOf", M, "(val:String, startIndex:Number = 0x7fffffff):int"),
    ("localeCompare", M, "(other:String):int"),
    ("match", M, "(pattern:*):Array"),
    ("replace", M, "(pattern:*, repl:Object):String"),
    ("search", M, "(pattern:*):int"),
    ("slice", M, "(startIndex:Number = 0, endIndex:Number = 0x7fffffff):String"),
    ("split", M, "(delimiter:*, limit:Number = 0x7fffffff):Array"),
    ("substr", M, "(startIndex:Number, len:Number = 0x7fffffff):String"),
    ("substring", M, "(startIndex:Number = 0, endIndex:Number = 0x7fffffff):String"),
    ("toLowerCase", M, "():String"),
    ("toUpperCase", M, "():String"),
    ("toString", M, "():String"),
    ("valueOf", M, "():String"),
];

const NUMBER: &[(&str, HintKind, &str)] = &[
    ("toFixed", M, "(fractionDigits:int = 0):String"),
    ("toPrecision", M, "(precision:int = 0):String"),
    ("toString", M, "(radix:Number = 10):String"),
    ("valueOf", M, "():Number"),
];

const BOOLEAN: &[(&str, HintKind, &str)] = &[("toString", M, "():String"), ("valueOf", M, "():Boolean")];

const OBJECT: &[(&str, HintKind, &str)] = &[
    ("hasOwnProperty", M, "(name:String):Boolean"),
    ("isPrototypeOf", M, "(theClass:Object):Boolean"),
    ("propertyIsEnumerable", M, "(name:String):Boolean"),
    ("setPropertyIsEnumerable", M, "(name:String, isEnum:Boolean = true):void"),
    ("toString", M, "():String"),
    ("valueOf", M, "():Object"),
];

const DATE: &[(&str, HintKind, &str)] = &[
    ("getDate", M, "():Number"),
    ("getDay", M, "():Number"),
    ("getFullYear", M, "():Number"),
    ("getHours", M, "():Number"),
    ("getMilliseconds", M, "():Number"),
    ("getMinutes", M, "():Number"),
    ("getMonth", M, "():Number"),
    ("getSeconds", M, "():Number"),
    ("getTime", M, "():Number"),
    ("setDate", M, "(day:Number):Number"),
    ("setFullYear", M, "(year:Number, month:Number, day:Number):Number"),
    ("toLocaleString", M, "():String"),
    ("toString", M, "():String"),
];

const REGEXP: &[(&str, HintKind, &str)] = &[
    ("exec", M, "(str:String):Object"),
    ("test", M, "(str:String):Boolean"),
    ("global", P, "Boolean"),
    ("ignoreCase", P, "Boolean"),
    ("multiline", P, "Boolean"),
    ("lastIndex", P, "int"),
    ("source", P, "String"),
];

const TRANSFORM: &[(&str, HintKind, &str)] =
    &[("colorTransform", P, "ColorTransform"), ("concatenatedMatrix", P, "Matrix"), ("matrix", P, "Matrix"), ("pixelBounds", P, "Rectangle")];

// ----- class members (statics) ---------------------------------------------------------------

const EVENT_STATIC: &[(&str, HintKind, &str)] = &[
    ("ACTIVATE", C, "String"),
    ("ADDED", C, "String"),
    ("ADDED_TO_STAGE", C, "String"),
    ("CANCEL", C, "String"),
    ("CHANGE", C, "String"),
    ("CLOSE", C, "String"),
    ("COMPLETE", C, "String"),
    ("CONNECT", C, "String"),
    ("DEACTIVATE", C, "String"),
    ("ENTER_FRAME", C, "String"),
    ("EXIT_FRAME", C, "String"),
    ("INIT", C, "String"),
    ("OPEN", C, "String"),
    ("REMOVED", C, "String"),
    ("REMOVED_FROM_STAGE", C, "String"),
    ("RENDER", C, "String"),
    ("RESIZE", C, "String"),
    ("SCROLL", C, "String"),
    ("SELECT", C, "String"),
];

const MOUSEEVENT_STATIC: &[(&str, HintKind, &str)] = &[
    ("CLICK", C, "String"),
    ("CONTEXT_MENU", C, "String"),
    ("DOUBLE_CLICK", C, "String"),
    ("MIDDLE_CLICK", C, "String"),
    ("MOUSE_DOWN", C, "String"),
    ("MOUSE_MOVE", C, "String"),
    ("MOUSE_OUT", C, "String"),
    ("MOUSE_OVER", C, "String"),
    ("MOUSE_UP", C, "String"),
    ("MOUSE_WHEEL", C, "String"),
    ("RIGHT_CLICK", C, "String"),
    ("RIGHT_MOUSE_DOWN", C, "String"),
    ("RIGHT_MOUSE_UP", C, "String"),
    ("ROLL_OUT", C, "String"),
    ("ROLL_OVER", C, "String"),
];

const KEYBOARDEVENT_STATIC: &[(&str, HintKind, &str)] = &[("KEY_DOWN", C, "String"), ("KEY_UP", C, "String")];
const TIMEREVENT_STATIC: &[(&str, HintKind, &str)] = &[("TIMER", C, "String"), ("TIMER_COMPLETE", C, "String")];
const TEXTEVENT_STATIC: &[(&str, HintKind, &str)] = &[("LINK", C, "String"), ("TEXT_INPUT", C, "String")];
const FOCUSEVENT_STATIC: &[(&str, HintKind, &str)] =
    &[("FOCUS_IN", C, "String"), ("FOCUS_OUT", C, "String"), ("KEY_FOCUS_CHANGE", C, "String"), ("MOUSE_FOCUS_CHANGE", C, "String")];

const NUMBER_STATIC: &[(&str, HintKind, &str)] = &[
    ("MAX_VALUE", C, "Number"),
    ("MIN_VALUE", C, "Number"),
    ("NaN", C, "Number"),
    ("NEGATIVE_INFINITY", C, "Number"),
    ("POSITIVE_INFINITY", C, "Number"),
];

const STRING_STATIC: &[(&str, HintKind, &str)] = &[("fromCharCode", M, "(...charCodes):String")];

const POINT_STATIC: &[(&str, HintKind, &str)] = &[
    ("distance", M, "(pt1:Point, pt2:Point):Number"),
    ("interpolate", M, "(pt1:Point, pt2:Point, f:Number):Point"),
    ("polar", M, "(len:Number, angle:Number):Point"),
];

const MOUSE_STATIC: &[(&str, HintKind, &str)] = &[("hide", M, "():void"), ("show", M, "():void")];

const CAPABILITIES_STATIC: &[(&str, HintKind, &str)] = &[
    ("hasAccessibility", C, "Boolean"),
    ("hasAudio", C, "Boolean"),
    ("hasEmbeddedVideo", C, "Boolean"),
    ("hasIME", C, "Boolean"),
    ("hasMP3", C, "Boolean"),
    ("hasPrinting", C, "Boolean"),
    ("hasScreenBroadcast", C, "Boolean"),
    ("hasScreenPlayback", C, "Boolean"),
    ("hasStreamingAudio", C, "Boolean"),
    ("hasStreamingVideo", C, "Boolean"),
    ("hasTLS", C, "Boolean"),
    ("isDebugger", C, "Boolean"),
    ("language", C, "String"),
    ("os", C, "String"),
    ("pixelAspectRatio", C, "Number"),
    ("playerType", C, "String"),
    ("screenResolutionX", C, "Number"),
    ("screenResolutionY", C, "Number"),
    ("version", C, "String"),
];

const SYSTEM_STATIC: &[(&str, HintKind, &str)] = &[
    ("gc", M, "():void"),
    ("pause", M, "():void"),
    ("resume", M, "():void"),
    ("setClipboard", M, "(string:String):void"),
    ("totalMemory", C, "uint"),
    ("useCodePage", C, "Boolean"),
];

const MATH_STATIC: &[(&str, HintKind, &str)] = &[
    ("E", C, "Number"),
    ("LN10", C, "Number"),
    ("LN2", C, "Number"),
    ("LOG10E", C, "Number"),
    ("LOG2E", C, "Number"),
    ("PI", C, "Number"),
    ("SQRT1_2", C, "Number"),
    ("SQRT2", C, "Number"),
    ("abs", M, "(x:Number):Number"),
    ("acos", M, "(x:Number):Number"),
    ("asin", M, "(x:Number):Number"),
    ("atan", M, "(x:Number):Number"),
    ("atan2", M, "(y:Number, x:Number):Number"),
    ("ceil", M, "(x:Number):Number"),
    ("cos", M, "(x:Number):Number"),
    ("exp", M, "(x:Number):Number"),
    ("floor", M, "(x:Number):Number"),
    ("log", M, "(x:Number):Number"),
    ("max", M, "(x:Number, y:Number):Number"),
    ("min", M, "(x:Number, y:Number):Number"),
    ("pow", M, "(x:Number, y:Number):Number"),
    ("random", M, "():Number"),
    ("round", M, "(x:Number):Number"),
    ("sin", M, "(x:Number):Number"),
    ("sqrt", M, "(x:Number):Number"),
    ("tan", M, "(x:Number):Number"),
];

/// The `Keyboard` constants (the letter and digit keys, then the named keys).
const KEYBOARD_STATIC: &[(&str, HintKind, &str)] = &[
    ("A", C, "uint"),
    ("B", C, "uint"),
    ("C", C, "uint"),
    ("D", C, "uint"),
    ("E", C, "uint"),
    ("F", C, "uint"),
    ("G", C, "uint"),
    ("H", C, "uint"),
    ("I", C, "uint"),
    ("J", C, "uint"),
    ("K", C, "uint"),
    ("L", C, "uint"),
    ("M", C, "uint"),
    ("N", C, "uint"),
    ("O", C, "uint"),
    ("P", C, "uint"),
    ("Q", C, "uint"),
    ("R", C, "uint"),
    ("S", C, "uint"),
    ("T", C, "uint"),
    ("U", C, "uint"),
    ("V", C, "uint"),
    ("W", C, "uint"),
    ("X", C, "uint"),
    ("Y", C, "uint"),
    ("Z", C, "uint"),
    ("NUMBER_0", C, "uint"),
    ("NUMBER_1", C, "uint"),
    ("NUMBER_2", C, "uint"),
    ("NUMBER_3", C, "uint"),
    ("NUMBER_4", C, "uint"),
    ("NUMBER_5", C, "uint"),
    ("NUMBER_6", C, "uint"),
    ("NUMBER_7", C, "uint"),
    ("NUMBER_8", C, "uint"),
    ("NUMBER_9", C, "uint"),
    ("ALT", C, "uint"),
    ("BACKSPACE", C, "uint"),
    ("CAPS_LOCK", C, "uint"),
    ("CONTROL", C, "uint"),
    ("DELETE", C, "uint"),
    ("DOWN", C, "uint"),
    ("END", C, "uint"),
    ("ENTER", C, "uint"),
    ("ESCAPE", C, "uint"),
    ("HOME", C, "uint"),
    ("INSERT", C, "uint"),
    ("LEFT", C, "uint"),
    ("NUM_LOCK", C, "uint"),
    ("PAGE_DOWN", C, "uint"),
    ("PAGE_UP", C, "uint"),
    ("RIGHT", C, "uint"),
    ("SHIFT", C, "uint"),
    ("SPACE", C, "uint"),
    ("TAB", C, "uint"),
    ("UP", C, "uint"),
    ("F1", C, "uint"),
    ("F2", C, "uint"),
    ("F3", C, "uint"),
    ("F4", C, "uint"),
    ("F5", C, "uint"),
    ("F6", C, "uint"),
    ("F7", C, "uint"),
    ("F8", C, "uint"),
    ("F9", C, "uint"),
    ("F10", C, "uint"),
    ("F11", C, "uint"),
    ("F12", C, "uint"),
    ("isDown", M, "(keyCode:uint):Boolean"),
];

// ----- globals and keywords ------------------------------------------------------------------

const GLOBALS: &[(&str, HintKind, &str)] = &[
    ("trace", HintKind::Function, "(...args):void"),
    ("stop", HintKind::Function, "():void"),
    ("play", HintKind::Function, "():void"),
    ("gotoAndPlay", HintKind::Function, "(frame:Object, scene:String = null):void"),
    ("gotoAndStop", HintKind::Function, "(frame:Object, scene:String = null):void"),
    ("nextFrame", HintKind::Function, "():void"),
    ("prevFrame", HintKind::Function, "():void"),
    ("nextScene", HintKind::Function, "():void"),
    ("prevScene", HintKind::Function, "():void"),
    (
        "addEventListener",
        HintKind::Function,
        "(type:String, listener:Function, useCapture:Boolean = false, priority:int = 0, useWeakReference:Boolean = false):void",
    ),
    ("removeEventListener", HintKind::Function, "(type:String, listener:Function, useCapture:Boolean = false):void"),
    ("dispatchEvent", HintKind::Function, "(event:Event):Boolean"),
    ("getTimer", HintKind::Function, "():int"),
    ("getDefinitionByName", HintKind::Function, "(name:String):Object"),
    ("getQualifiedClassName", HintKind::Function, "(value:*):String"),
    ("getQualifiedSuperclassName", HintKind::Function, "(value:*):String"),
    ("describeType", HintKind::Function, "(value:*):XML"),
    ("setInterval", HintKind::Function, "(closure:Function, delay:Number, ...args):uint"),
    ("clearInterval", HintKind::Function, "(id:uint):void"),
    ("setTimeout", HintKind::Function, "(closure:Function, delay:Number, ...args):uint"),
    ("clearTimeout", HintKind::Function, "(id:uint):void"),
    ("parseInt", HintKind::Function, "(str:String, radix:int = 0):Number"),
    ("parseFloat", HintKind::Function, "(str:String):Number"),
    ("isNaN", HintKind::Function, "(num:Number):Boolean"),
    ("isFinite", HintKind::Function, "(num:Number):Boolean"),
    ("escape", HintKind::Function, "(str:String):String"),
    ("unescape", HintKind::Function, "(str:String):String"),
    ("navigateToURL", HintKind::Function, "(request:URLRequest, window:String = null):void"),
    ("fscommand", HintKind::Function, "(command:String, args:String = \"\"):void"),
    ("stage", HintKind::Global, "Stage"),
    ("root", HintKind::Global, "MovieClip"),
    ("this", HintKind::Global, "MovieClip"),
];

const KEYWORDS: &[&str] = &[
    "as",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "default",
    "delete",
    "do",
    "dynamic",
    "else",
    "extends",
    "false",
    "final",
    "finally",
    "for",
    "function",
    "if",
    "implements",
    "import",
    "in",
    "instanceof",
    "interface",
    "internal",
    "is",
    "native",
    "new",
    "null",
    "override",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "static",
    "super",
    "switch",
    "throw",
    "true",
    "try",
    "typeof",
    "use",
    "var",
    "void",
    "while",
    "with",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(items: &[Hint]) -> Vec<&str> {
        items.iter().map(|h| h.label.as_str()).collect()
    }

    fn has(items: &[Hint], label: &str) -> bool {
        items.iter().any(|h| h.label == label)
    }

    #[test]
    fn a_type_annotation_offers_the_classes_and_their_packages() {
        let c = complete("var x:", 6, &Context::default());
        assert_eq!((c.kind, c.replace_from, c.replace_to), (CompletionKind::Type, 6, 6));
        let movie = c.items.iter().find(|h| h.label == "MovieClip").expect("MovieClip");
        assert_eq!((movie.kind, movie.detail.as_str()), (HintKind::Class, "flash.display"));
        assert!(c.items.iter().any(|h| h.label == "int" && h.detail == "top level"), "{:?}", labels(&c.items));
        assert!(has(&c.items, "String") && has(&c.items, "Stage") && has(&c.items, "void"));
    }

    #[test]
    fn a_member_after_a_stage_or_a_class_lists_its_members() {
        let stage = complete("stage.", 6, &Context::default());
        assert_eq!(stage.kind, CompletionKind::Member);
        assert!(
            has(&stage.items, "mouseX") && has(&stage.items, "stageWidth") && has(&stage.items, "addEventListener"),
            "{:?}",
            labels(&stage.items)
        );
        let mouse = complete("MouseEvent.", 11, &Context::default());
        let click = mouse.items.iter().find(|h| h.label == "CLICK").expect("CLICK");
        assert_eq!((click.kind, click.detail.as_str()), (HintKind::Constant, "String"));
        let math = complete("Math.", 5, &Context::default());
        assert!(has(&math.items, "PI") && has(&math.items, "random") && has(&math.items, "max"), "{:?}", labels(&math.items));
        let keys = complete("Keyboard.", 9, &Context::default());
        assert!(has(&keys.items, "RIGHT") && has(&keys.items, "SPACE") && has(&keys.items, "isDown"), "{:?}", labels(&keys.items));
    }

    #[test]
    fn a_typed_variable_and_a_named_instance_are_members_of_their_type() {
        let typed = complete("var mc:MovieClip;\nmc.", 21, &Context::default());
        assert_eq!(typed.kind, CompletionKind::Member);
        assert!(
            has(&typed.items, "gotoAndPlay") && has(&typed.items, "currentFrame") && has(&typed.items, "totalFrames"),
            "{:?}",
            labels(&typed.items)
        );
        let instances = vec![("hero".to_string(), "MovieClip".to_string()), ("play_btn".to_string(), "SimpleButton".to_string())];
        let cx = Context { instances: &instances };
        let hero = complete("hero.", 5, &cx);
        assert!(has(&hero.items, "currentFrame"), "{:?}", labels(&hero.items));
        let button = complete("play_btn.", 9, &cx);
        assert!(has(&button.items, "enabled") && has(&button.items, "upState"), "{:?}", labels(&button.items));
    }

    #[test]
    fn member_hints_follow_a_dotted_chain_and_ignore_a_decimal_point() {
        let chained = complete("var mc:MovieClip;\nmc.transform.", 31, &Context::default());
        assert!(has(&chained.items, "colorTransform") && has(&chained.items, "matrix"), "{:?}", labels(&chained.items));
        let decimal = complete("var n:Number = 1.", 17, &Context::default());
        assert_ne!(decimal.kind, CompletionKind::Member, "a number's point isn't a member access");
        let spaced = complete("stage.  ", 8, &Context::default());
        assert_eq!(spaced.kind, CompletionKind::Member);
    }

    #[test]
    fn an_identifier_offers_the_scripts_own_names_and_ignores_comments_and_strings() {
        let src = "// var fake:int\nvar score:int;\nfunction onPlay(e:MouseEvent):void { var local:String; }\nvar s:String = \"var hidden:int\";\n ";
        let c = complete(src, src.chars().count(), &Context::default());
        assert_eq!(c.kind, CompletionKind::Identifier);
        assert!(has(&c.items, "score") && has(&c.items, "onPlay") && has(&c.items, "e") && has(&c.items, "local"), "{:?}", labels(&c.items));
        assert!(!has(&c.items, "fake") && !has(&c.items, "hidden"), "{:?}", labels(&c.items));
        assert!(c.items.iter().any(|h| h.label == "score" && h.kind == HintKind::Variable && h.detail == "int"));
        assert!(c.items.iter().any(|h| h.label == "onPlay" && h.kind == HintKind::Function && h.detail == "():void"));
        assert!(c.items.iter().any(|h| h.label == "e" && h.kind == HintKind::Parameter && h.detail == "MouseEvent"));
        assert!(has(&c.items, "trace") && has(&c.items, "stage") && has(&c.items, "if"));
    }

    #[test]
    fn filtering_ranks_prefixes_before_matches_inside_a_name() {
        let c = complete("var mc:MovieClip;\nmc.pl", 23, &Context::default());
        let at = |label: &str| c.items.iter().position(|h| h.label == label).unwrap_or_else(|| panic!("{label} in {:?}", labels(&c.items)));
        assert!(at("play") < at("gotoAndPlay"), "a prefix comes first: {:?}", labels(&c.items));
        assert!(!has(&c.items, "stop"), "non-matches are left out");
    }

    #[test]
    fn the_trigger_opens_only_after_code_colons_and_dots() {
        assert_eq!(auto_trigger("var x:", 6), Some(CompletionKind::Type));
        assert_eq!(auto_trigger("stage.", 6), Some(CompletionKind::Member));
        assert_eq!(auto_trigger("stage.mo", 8), Some(CompletionKind::Member));
        assert_eq!(auto_trigger("// stage.", 9), None, "a comment isn't code");
        assert_eq!(auto_trigger("var s:String = \"a:\"", 20), None, "a string isn't code");
        assert_eq!(auto_trigger("var n:Number = 1.", 17), None, "a decimal point isn't a member");
        assert_eq!(auto_trigger("a::b", 3), None);
        assert_eq!(auto_trigger("a...b", 4), None);
    }

    #[test]
    fn utf8_and_hostile_input_never_panic() {
        const PIECES: &[&str] = &[
            "var",
            " ",
            "x",
            ":",
            "Mo",
            ".",
            "stage",
            "(",
            ")",
            "{",
            "}",
            "'",
            "\"",
            "//",
            "/*",
            "*/",
            "\n",
            "é",
            "😀",
            "€",
            "var y",
            "function f",
            "e",
            ",",
            ";",
            "&&",
            "?",
            "a",
            "\\",
            "\u{2028}",
        ];
        let mut seed = 0x9e37_79b9_u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..400 {
            let n = (next() as usize) % 60;
            let src: String = (0..n).map(|_| PIECES[(next() as usize) % PIECES.len()]).collect();
            let total = src.chars().count();
            for at in 0..=total {
                let c = complete(&src, at, &Context::default());
                assert!(c.replace_from <= c.replace_to && c.replace_to <= total, "{src:?} at {at}: {c:?}");
                assert!(c.items.iter().all(|h| !h.label.is_empty()), "{src:?} at {at}");
                let _ = auto_trigger(&src, at);
                let _ = filter(&c.items, "e");
            }
        }
        for (src, at) in [("😀", 0), ("é€", 2), ("a\u{2028}b:", 5), ("\u{feff}var x:", 9)] {
            let c = complete(src, at, &Context::default());
            assert!(c.replace_to <= src.chars().count());
        }
    }
}
