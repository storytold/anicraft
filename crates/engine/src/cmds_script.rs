//! Kept scripts (ADR 0013): frame scripts written in another language (ActionScript, as
//! Animate documents bring them), symbol linkage classes and the document class, kept verbatim
//! with the document. Scripts in the ActionScript 3.0 subset run in Test Movie and the HTML
//! canvas export (tier 2); the rest are kept and not run, with the problems that say why.
//! Rendering and the other exports never run scripts.
//!
//! `script.set / clear / list` edit and list a keyframe's kept script; `script.check` says
//! whether a text would run; `script.set_class` sets a symbol's linkage class or the document
//! class. A keyframe holds actions, a plug-in
//! frame script *or* a kept script (one `Keyframe.script`), so setting one replaces the other,
//! as one undo step.

use crate::cmds_actions::{Scope, keyframe_in};
use crate::params::*;
use crate::script_settings::{BraceStyle, COLOUR_ROLES, FONT_SIZE_RANGE, ScriptSettings, TAB_WIDTH_RANGE, parse_hex};
use crate::{CommandSpec, EngineError, Result, Session};
use anicraft_doc::actions::as3::Problem;
use anicraft_doc::actions::{self, CompileResult, FrameScript, Language, SourceScript};
use anicraft_doc::player::{TimelineRef, link_problems};
use anicraft_doc::{Document, Linkage, SymbolId, SymbolKind};
use serde_json::{Value, json};
use std::sync::Arc;

pub fn specs() -> Vec<CommandSpec> {
    let c = |id, label, menu, shortcut, params, mutates, run| CommandSpec { id, label, menu, shortcut, params, mutates, run };
    vec![
        c("script.set", "Set Frame Script", "", None, "{text?: the script, verbatim (\"\" clears; at most 1 MiB), language?: must match the document's script_language if passed, symbol?: id, layer?, frame?} keeps a script on the keyframe at the frame in the document's script language (it replaces actions there); ActionScript 3.0 in the subset runs in Test Movie and the HTML export, the rest is kept and not run (`runs`, `problems` say which)", true, set as crate::RunFn),
        c("script.set_language", "Set Script Language", "", None, "{language: actionscript3|actionscript1or2|other} sets the document's script language and updates all kept frame scripts in one undo step", true, set_language),
        c("script.clear", "Clear Frame Script", "", None, "{symbol?, layer?, frame?} removes the keyframe's kept script (actions are left alone: actions.clear)", true, clear),
        c("script.list", "List Frame Scripts", "", None, "{text?: bool (default true)} every kept script in every scene and symbol, with its text, whether it runs and its problems, plus the document's script language, symbol linkage classes and the document class", false, list),
        c("script.check", "Check Frame Script", "", None, "{text: the script, language?: actionscript3|actionscript1or2|other (default: the document's script language)} whether it would run (the ActionScript 3.0 subset, ADR 0013), its problems with line and column, what is ignored, the names it takes from other frames of its timeline (`uses`), and what it compiles to (`steps`, `program`); changes nothing", false, check),
        c("script.set_class", "Set Script Class", "", None, "{symbol?: id (default: the document), class: dotted class name (\"\" clears), base?: the class it extends} sets a symbol's linkage class, or the document class; kept as text, not run", true, set_class),
        c(
            "script.settings_get",
            "Script Editor Settings",
            "",
            None,
            "{} how the script editor looks and types: font (null: the bundled monospace), font_size (points), tab_width (spaces), colours (text, background, keywords, comments, builtins and strings: \"#rrggbb\" or null for the theme's), auto_close, auto_indent, code_hints, brace_style (same_line | new_line), break_chained_calls, keep_array_indentation and space_after_keywords; the reader's preferences, not the document's",
            false,
            settings_get,
        ),
        c(
            "script.settings_set",
            "Set Script Editor Settings",
            "",
            None,
            "{font? (a monospace family installed on this computer, null or \"\" for the bundled one), font_size? (8–32 points), tab_width? (1–16 spaces), colours? ({text, background, keywords, comments, builtins, strings}: \"#rrggbb\", or null or \"\" for the theme's), auto_close?, auto_indent?, code_hints?, brace_style? (same_line | new_line), break_chained_calls?, keep_array_indentation?, space_after_keywords?, reset? (true: every script editor setting back to its default)} changes the script editor's settings (view preferences, not the document) and returns them all, as script.settings_get does",
            false,
            settings_set,
        ),
    ]
}

fn language(p: &Value) -> Result<Option<Language>> {
    match opt_str(p, "language")? {
        None => Ok(None),
        Some(k) => Language::from_key(k).map(Some).ok_or_else(|| EngineError::Param("param 'language' must be actionscript3, actionscript1or2 or other".into())),
    }
}

/// What a keyframe held before a kept script replaced it.
fn what(script: &Option<FrameScript>) -> Value {
    match script {
        Some(FrameScript::Actions(_)) => json!("actions"),
        Some(FrameScript::Plugin(_)) => json!("plugin"),
        Some(FrameScript::Source(_)) => json!("script"),
        None => Value::Null,
    }
}

/// Whether a script runs, its problems and notes (each `{line, column, message}`; line 0 is
/// the whole script). `links`: why it doesn't run on its timeline although it compiles (a
/// name from another frame that isn't there, ADR 0052).
fn status(c: &CompileResult, links: &[Problem]) -> Value {
    match c {
        Ok(c) if links.is_empty() => json!({"runs": true, "problems": [], "notes": c.notes}),
        Ok(c) => json!({"runs": false, "problems": links, "notes": c.notes}),
        Err(p) => json!({"runs": false, "problems": p, "notes": []}),
    }
}

/// The timeline a keyframe's script belongs to, for linking (graphic and button timelines
/// don't run scripts: `None`).
fn timeline_of(doc: &Document, symbol: Option<SymbolId>) -> Option<TimelineRef> {
    match symbol {
        None => Some(TimelineRef::Root),
        Some(id) => doc.symbol(id).filter(|s| s.kind == SymbolKind::MovieClip).map(|_| TimelineRef::Symbol(id)),
    }
}

/// Why a compiled script doesn't link on its timeline.
fn links(doc: &Document, which: Option<TimelineRef>, c: &CompileResult) -> Vec<Problem> {
    match (which, c) {
        (Some(w), Ok(c)) => link_problems(doc, w, c),
        _ => Vec::new(),
    }
}

fn check(s: &mut Session, p: &Value) -> Result<Value> {
    let text = str_req(p, "text")?;
    if text.len() > actions::MAX_SOURCE_BYTES {
        return Err(EngineError::Param(format!("a script is at most {} KiB", actions::MAX_SOURCE_BYTES / 1024)));
    }
    let script = SourceScript::new(language(p)?.unwrap_or(s.doc.script_language), text);
    let c = script.compiled();
    let mut v = status(c, &[]);
    if let Ok(c) = c {
        v["steps"] = json!(c.steps);
        v["uses"] = json!(c.free);
        v["program"] = json!(c);
    }
    Ok(v)
}

fn set_language(s: &mut Session, p: &Value) -> Result<Value> {
    let lang = language(p)?.ok_or_else(|| EngineError::Param("param 'language' is required".into()))?;
    let updated = s.doc.set_script_language(lang);
    Ok(json!({"language": lang.key(), "updated_scripts": updated}))
}

fn set(s: &mut Session, p: &Value) -> Result<Value> {
    let lang = language(p)?;
    if let Some(l) = lang
        && l != s.doc.script_language
    {
        return Err(EngineError::Param(format!(
            "frame scripts use the document's script language ({}); call script.set_language to change the document",
            s.doc.script_language.key()
        )));
    }
    let text = match p.get("text") {
        None | Some(Value::Null) => None,
        Some(Value::String(t)) => Some(t.clone()),
        Some(_) => return Err(EngineError::Param("param 'text' must be a string".into())),
    };
    if text.is_none() && lang.is_none() {
        return Err(EngineError::Param("pass 'text' (the script)".into()));
    }
    if let Some(t) = &text
        && t.len() > actions::MAX_SOURCE_BYTES
    {
        return Err(EngineError::Param(format!("a script is at most {} KiB", actions::MAX_SOURCE_BYTES / 1024)));
    }
    let doc_lang = s.doc.script_language;
    let (lid, k) = keyframe_in(s, p, Scope::Keeps)?;
    let before = what(&k.script);
    let old = k.script.as_ref().and_then(FrameScript::source).cloned();
    let text = match text {
        Some(t) => t,
        None => old.as_ref().map(|o| o.text.clone()).ok_or_else(|| EngineError::State(format!("the keyframe at frame {} keeps no script", k.start + 1)))?,
    };
    if text.trim().is_empty() {
        // An empty script clears it (not actions that are there).
        let cleared = old.is_some();
        if cleared {
            k.script = None;
        }
        return Ok(json!({"layer": lid.0, "keyframe": k.start, "cleared": u32::from(cleared)}));
    }
    let script = SourceScript::new(doc_lang, text);
    script.check().map_err(EngineError::Param)?;
    let mut out = json!({"layer": lid.0, "keyframe": k.start, "language": script.language.key(), "lines": script.lines(), "bytes": script.text.len(), "replaced": if before == json!("script") { Value::Null } else { before }});
    let script = Arc::new(script);
    k.script = Some(FrameScript::Source(script.clone()));
    let which = timeline_of(&s.doc, opt_u64(p, "symbol")?.map(SymbolId));
    if let (Some(o), Value::Object(st)) = (out.as_object_mut(), status(script.compiled(), &links(&s.doc, which, script.compiled()))) {
        o.extend(st);
    }
    Ok(out)
}

fn clear(s: &mut Session, p: &Value) -> Result<Value> {
    let (lid, k) = keyframe_in(s, p, Scope::Keeps)?;
    let had = matches!(k.script, Some(FrameScript::Source(_)));
    if had {
        k.script = None;
    }
    Ok(json!({"layer": lid.0, "keyframe": k.start, "cleared": u32::from(had)}))
}

fn list(s: &mut Session, p: &Value) -> Result<Value> {
    let with_text = opt_bool(p, "text")?.unwrap_or(true);
    let mut frames = Vec::new();
    let doc = &s.doc;
    let timelines = doc.scenes.iter().enumerate().map(|(i, sc)| (json!({"scene": i}), sc.name.as_str(), &sc.timeline, Some(TimelineRef::Root))).chain(doc.library.iter().map(|sym| (json!({"symbol": sym.id.0}), sym.name.as_str(), &sym.timeline, timeline_of(doc, Some(sym.id)))));
    for (at, name, tl, which) in timelines {
        for l in &tl.layers {
            for k in &l.keyframes {
                let Some(src) = k.script.as_ref().and_then(FrameScript::source) else { continue };
                let mut v = json!({"timeline": name, "layer": l.id.0, "layer_name": l.name, "frame": k.start, "label": k.label, "language": src.language.key(), "lines": src.lines(), "bytes": src.text.len()});
                if let (Some(o), Value::Object(st)) = (v.as_object_mut(), status(src.compiled(), &links(doc, which, src.compiled()))) {
                    o.extend(st);
                }
                if with_text {
                    v["text"] = json!(src.text);
                }
                if let (Some(o), Some(e)) = (v.as_object_mut(), at.as_object()) {
                    o.extend(e.clone());
                }
                frames.push(v);
            }
        }
    }
    let classes: Vec<Value> = s.doc.library.iter().filter_map(|sym| sym.linkage.as_ref().map(|l| json!({"symbol": sym.id.0, "name": sym.name, "class": l.class, "base": l.base}))).collect();
    Ok(json!({"script_language": s.doc.script_language.key(), "frames": frames, "classes": classes, "document_class": s.doc.document_class}))
}

fn set_class(s: &mut Session, p: &Value) -> Result<Value> {
    let class = str_req(p, "class")?.trim().to_string();
    let base = opt_str(p, "base")?.unwrap_or("").trim().to_string();
    let linkage = (!class.is_empty()).then(|| Linkage { class: class.clone(), base: base.clone() });
    if let Some(l) = &linkage {
        l.check().map_err(EngineError::Param)?;
    } else if !base.is_empty() {
        return Err(EngineError::Param("a base class needs a class: pass 'class' too".into()));
    }
    match opt_u64(p, "symbol")?.map(SymbolId) {
        None => {
            if !base.is_empty() {
                return Err(EngineError::Param("the document class has no base class here: pass 'symbol' for a symbol's linkage".into()));
            }
            s.doc.document_class = class.clone();
            Ok(json!({"document_class": class}))
        }
        Some(id) => {
            let sym = s.doc.library.iter_mut().find(|x| x.id == id).ok_or_else(|| EngineError::State(format!("no symbol with id {}", id.0)))?;
            if sym.linkage != linkage {
                Arc::make_mut(sym).linkage = linkage;
            }
            Ok(json!({"symbol": id.0, "class": class, "base": base}))
        }
    }
}

// ----- script editor settings (#731) ---------------------------------------------------------

fn settings_get(s: &mut Session, _: &Value) -> Result<Value> {
    Ok(s.script_editor.to_json())
}

/// A settings value the caller means to reset: `null` or the empty string.
fn is_reset(v: &Value) -> bool {
    v.is_null() || v.as_str().is_some_and(str::is_empty)
}

/// `#rrggbb`, with a message naming the role when it isn't one.
fn colour_value(role: &str, v: &Value) -> Result<Option<[u8; 3]>> {
    if is_reset(v) {
        return Ok(None);
    }
    v.as_str().and_then(parse_hex).map(Some).ok_or_else(|| EngineError::Param(format!("param 'colours.{role}' must be a colour like \"#ff8800\", or null for the theme's")))
}

fn settings_set(s: &mut Session, p: &Value) -> Result<Value> {
    if !p.is_object() {
        return Err(EngineError::Param("params must be an object of settings".into()));
    }
    // Everything is checked into a copy: a refused setting changes none of the others.
    let mut next = if opt_bool(p, "reset")?.unwrap_or(false) { ScriptSettings::default() } else { s.script_editor.clone() };
    if p.get("font").is_some() {
        let name = opt_str(p, "font")?.map(str::trim);
        next.font = ScriptSettings::font_from(name);
        if name.is_some_and(|n| !n.is_empty()) && next.font.is_none() {
            return Err(EngineError::Param("param 'font' must be a font family name of at most 128 characters, or null for the bundled one".into()));
        }
    }
    if let Some(size) = opt_f32(p, "font_size")? {
        next.font_size = size.clamp(*FONT_SIZE_RANGE.start(), *FONT_SIZE_RANGE.end());
    }
    if let Some(width) = opt_u32(p, "tab_width")? {
        next.tab_width = width.clamp(*TAB_WIDTH_RANGE.start(), *TAB_WIDTH_RANGE.end());
    }
    if let Some(colours) = p.get("colours") {
        let map = colours.as_object().ok_or_else(|| EngineError::Param("param 'colours' must be an object of role colours".into()))?;
        for (role, value) in map {
            let colour = colour_value(role, value)?;
            if !next.colours.set(role, colour) {
                return Err(EngineError::Param(format!("param 'colours' has no role '{role}': use one of {}", COLOUR_ROLES.join(", "))));
            }
        }
    }
    for (key, field) in [("auto_close", &mut next.auto_close), ("auto_indent", &mut next.auto_indent), ("code_hints", &mut next.code_hints)] {
        if let Some(on) = opt_bool(p, key)? {
            *field = on;
        }
    }
    for (key, field) in [("break_chained_calls", &mut next.break_chained_calls), ("keep_array_indentation", &mut next.keep_array_indentation), ("space_after_keywords", &mut next.space_after_keywords)] {
        if let Some(on) = opt_bool(p, key)? {
            *field = on;
        }
    }
    if let Some(style) = opt_str(p, "brace_style")? {
        next.brace_style = BraceStyle::from_key(style.trim()).ok_or_else(|| EngineError::Param("param 'brace_style' must be same_line or new_line".into()))?;
    }
    s.script_editor = next.sanitized();
    Ok(s.script_editor.to_json())
}
