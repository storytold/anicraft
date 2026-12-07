//! Kept scripts (ADR 0013): frame scripts written in another language (ActionScript, as
//! Animate documents bring them), symbol linkage classes and the document class, kept verbatim
//! with the document. Scripts in the ActionScript 3.0 subset run in Test Movie and the HTML
//! canvas export (tier 2); the rest are kept and not run, with the problems that say why.
//! Rendering and the other exports never run scripts.
//!
//! `script.set / clear / list` edit and list a keyframe's kept script; `script.check` says
//! whether a text would run; `script.set_class` sets a symbol's linkage class or the document
//! class. `script.find` and `script.replace_all` search every kept script in the document.
//! A keyframe holds actions, a plug-in
//! frame script *or* a kept script (one `Keyframe.script`), so setting one replaces the other,
//! as one undo step.
//!
//! `script.pin / unpin / unpin_all` keep scripts open in the Actions panel as tabs while the
//! timeline selection moves. Pinned scripts are view state: they stay with this session, are
//! not saved in the document, and are not undo steps.

use crate::cmds_actions::{Scope, keyframe_in};
use crate::editing::EditLevel;
use crate::params::*;
use crate::script_aids::{self, Edit};
use crate::{CommandSpec, EngineError, Result, Session};
use anicraft_doc::actions::as3;
use anicraft_doc::actions::as3::Problem;
use anicraft_doc::actions::{self, CompileResult, FrameScript, Language, SourceScript};
use anicraft_doc::player::{TimelineRef, link_problems};
use anicraft_doc::{Document, ElementId, ElementKind, LayerId, LayerKind, Linkage, SymbolId, SymbolKind, Timeline};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::Arc;

/// Most scripts the Actions panel keeps pinned at once.
pub const MAX_SCRIPT_PINS: usize = 32;

/// A script kept open in the Actions panel as a tab: the timeline (a scene or a symbol), the
/// layer and the keyframe it stays on. View state, never saved in the document or undone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptPin {
    /// The scene whose main timeline it is, or the scene it was pinned from for a symbol.
    pub scene: usize,
    /// The symbol whose timeline it is, for a script inside a symbol.
    pub symbol: Option<SymbolId>,
    pub layer: LayerId,
    /// The keyframe's first frame (0-based).
    pub frame: u32,
    /// The owner's and layer's names when pinned, so a tab still says where it was after a
    /// scene, symbol or layer is deleted.
    pub owner_name: String,
    pub layer_name: String,
}

impl ScriptPin {
    /// Whether two pins name the same script (a symbol pin's scene is only where it was pinned).
    pub fn same_place(&self, other: &Self) -> bool {
        match (self.symbol, other.symbol) {
            (Some(a), Some(b)) => a == b && self.layer == other.layer && self.frame == other.frame,
            (None, None) => self.scene == other.scene && self.layer == other.layer && self.frame == other.frame,
            _ => false,
        }
    }

    /// The pin's params, as `script.pin` and `script.unpin` take them.
    pub fn params(&self) -> Value {
        let mut p = json!({"layer": self.layer.0, "frame": self.frame});
        match self.symbol {
            Some(id) => p["symbol"] = json!(id.0),
            None => p["scene"] = json!(self.scene),
        }
        p
    }
}

/// Where a pin is, ready to be made.
struct PinAt {
    scene: usize,
    symbol: Option<SymbolId>,
    layer: LayerId,
    frame: u32,
    owner_name: String,
    layer_name: String,
}

impl PinAt {
    fn pin(&self) -> ScriptPin {
        ScriptPin { scene: self.scene, symbol: self.symbol, layer: self.layer, frame: self.frame, owner_name: self.owner_name.clone(), layer_name: self.layer_name.clone() }
    }
}

/// The script pinning and unpinning address (the current one unless params name another).
fn pin_at(s: &Session, p: &Value) -> Result<PinAt> {
    let explicit_symbol = opt_u64(p, "symbol")?.map(SymbolId);
    let explicit_scene = match opt_u64(p, "scene")? {
        Some(i) => Some(usize::try_from(i).ok().filter(|i| *i < s.doc.scenes.len()).ok_or_else(|| EngineError::State(format!("there is no scene {i}")))?),
        None => None,
    };
    let symbol = match (explicit_symbol, explicit_scene) {
        (Some(id), _) => Some(id),
        (None, None) => s.editing_symbol(),
        (None, Some(_)) => None,
    };
    if let Some(id) = symbol
        && s.doc.symbol(id).is_none()
    {
        return Err(EngineError::State(format!("no symbol with id {}", id.0)));
    }
    let scene = match symbol {
        Some(_) => s.scene,
        None => explicit_scene.unwrap_or(s.scene),
    };
    let same_timeline = match (symbol, explicit_scene) {
        (Some(id), _) => s.editing_symbol() == Some(id),
        (None, Some(i)) => s.editing.is_empty() && s.scene == i,
        (None, None) => true,
    };
    let (owner_name, tl) = match symbol {
        Some(id) => {
            let sym = s.doc.symbol(id).ok_or_else(|| EngineError::State(format!("no symbol with id {}", id.0)))?;
            (sym.name.clone(), &sym.timeline)
        }
        None => (s.doc.scenes.get(scene).map_or_else(String::new, |x| x.name.clone()), s.doc.timeline(scene)),
    };
    let layer_param = opt_u64(p, "layer")?.map(LayerId);
    let layer_id = match layer_param {
        Some(id) => id,
        None if same_timeline => s.layer,
        None => tl.layers.iter().find(|l| l.kind != LayerKind::Folder).map(|l| l.id).ok_or_else(|| EngineError::State("the timeline has no layers".into()))?,
    };
    let layer = tl.layer(layer_id).ok_or_else(|| EngineError::State(format!("no layer with id {}", layer_id.0)))?;
    if layer.kind == LayerKind::Folder {
        return Err(EngineError::State(format!("'{}' is a folder layer: it keeps no frames", layer.name)));
    }
    let frame = opt_u32(p, "frame")?.unwrap_or(if same_timeline { s.frame } else { 0 });
    if frame > crate::MAX_FRAME {
        return Err(EngineError::Param(format!("param 'frame' must be at most {}", crate::MAX_FRAME)));
    }
    let keyframe = layer.keyframe_at(frame).ok_or_else(|| EngineError::State(format!("frame {} is empty on '{}': there is no script to pin there", frame + 1, layer.name)))?;
    Ok(PinAt { scene, symbol, layer: layer.id, frame: keyframe.start, owner_name, layer_name: layer.name.clone() })
}

fn pin_json(pin: &ScriptPin) -> Value {
    let mut v = json!({
        "owner": pin.owner_name,
        "layer": pin.layer.0,
        "layer_name": pin.layer_name,
        "frame": pin.frame,
        "scene": Value::Null,
        "symbol": Value::Null,
    });
    match pin.symbol {
        Some(id) => v["symbol"] = json!(id.0),
        None => v["scene"] = json!(pin.scene),
    }
    v
}

fn active_json(s: &Session) -> Value {
    s.script_pin_active.as_ref().map_or(Value::Null, pin_json)
}

pub fn specs() -> Vec<CommandSpec> {
    let c = |id, label, menu, shortcut, params, mutates, run| CommandSpec { id, label, menu, shortcut, params, mutates, run };
    vec![
        c("script.set", "Set Frame Script", "", None, "{text?: the script, verbatim (\"\" clears; at most 1 MiB), language?: must match the document's script_language if passed, symbol?: id, scene?, layer?, frame?} keeps a script on the keyframe at the frame in the document's script language (it replaces actions there); ActionScript 3.0 in the subset runs in Test Movie and the HTML export, the rest is kept and not run (`runs`, `problems` say which)", true, set as crate::RunFn),
        c("script.set_language", "Set Script Language", "", None, "{language: actionscript3|actionscript1or2|other} sets the document's script language and updates all kept frame scripts in one undo step", true, set_language),
        c("script.clear", "Clear Frame Script", "", None, "{symbol?, scene?, layer?, frame?} removes the keyframe's kept script (actions are left alone: actions.clear)", true, clear),
        c("script.list", "List Frame Scripts", "", None, "{text?: bool (default true)} every kept script in every scene and symbol, with its text, whether it runs and its problems, plus the document's script language, symbol linkage classes and the document class", false, list),
        c("script.check", "Check Frame Script", "", None, "{text: the script, language?: actionscript3|actionscript1or2|other (default: the document's script language)} whether it would run (the ActionScript 3.0 subset, ADR 0013), its problems with line and column, what is ignored, the names it takes from other frames of its timeline (`uses`), and what it compiles to (`steps`, `program`); changes nothing", false, check),
        c("script.format", "Format Frame Script", "", None, "{symbol?, layer?, frame?, brace_next_line?, break_chained_calls?, keep_array_indentation?, space_after_keywords? (default true)} reformats the keyframe's ActionScript 3.0 script in place, one undo step: block indentation, spaces around operators and after `if` and `for`, one statement per line, multi-line arrays laid out, comments kept; what the script does is unchanged", true, format),
        c("script.set_class", "Set Script Class", "", None, "{symbol?: id (default: the document), class: dotted class name (\"\" clears), base?: the class it extends} sets a symbol's linkage class, or the document class; kept as text, not run", true, set_class),
        c(
            "script.indent",
            "Indent Lines",
            "Edit",
            Some("Ctrl+]"),
            "{from?: character index, to?: character index, symbol?, layer?, frame?} indents each whole line the selection covers. from and to are character indices (not bytes); omitted, the whole script. A selection that ends on the first character of a line does not include that line. Returns anchor and primary, the selection afterwards",
            true,
            indent_lines,
        ),
        c(
            "script.outdent",
            "Outdent Lines",
            "Edit",
            Some("Ctrl+["),
            "{from?: character index, to?: character index, symbol?, layer?, frame?} removes one indent level from each whole line the selection covers (a run of spaces, or one tab). Same selection rules as script.indent. Returns anchor and primary",
            true,
            outdent_lines,
        ),
        c(
            "script.toggle_comment",
            "Toggle Comment",
            "Edit",
            Some("Ctrl+/"),
            "{from?: character index, to?: character index, symbol?, layer?, frame?} puts // at the start of each non-blank line in the selection, or removes it when every such line already starts with //. A blank line is left unchanged. Returns anchor and primary",
            true,
            toggle_comment,
        ),
        c(
            "script.duplicate_line",
            "Duplicate Line",
            "Edit",
            Some("Ctrl+Alt+D"),
            "{from?: character index, to?: character index (the caret; from when to is omitted; 0 when both are), symbol?, layer?, frame?} copies the caret's line below it and moves the caret onto the copy, in the same column. Returns anchor and primary",
            true,
            duplicate_line,
        ),
        c("script.find", "Find in Scripts", "Edit", None, "{text: what to find (plain text, not a pattern), match_case?: bool (default false), whole_word?: bool (default false)} → {matches: [{scene | symbol, layer, frame (the keyframe's first frame, from 0), line, column (both from 1, in characters), line_text}], total} every match in every kept frame script, scenes then symbols; action lists and plug-in entries are not scripts", false, find),
        c("script.replace_all", "Replace in Scripts", "", None, "{text, replacement (plain text; empty removes the match; a $ is kept as written), match_case?, whole_word?} replaces every match in every kept frame script, as one undo step (asks first above 100 matches) → {replaced, scripts, skipped, notes}; a script that would pass 1 MiB is left unchanged and counted in skipped; a script left blank is cleared", true, replace_all),
        c("script.find_in", "Find in Script", "Edit", None, "{text, match_case?: bool (default false), whole_word?: bool (default false), regex?: bool (default false; a pattern, run in linear time and size-limited), symbol?: id, layer?, frame?} → {matches: [{start, end (characters, from 0), line, column (from 1)}], total, truncated} every match in the one kept frame script at that keyframe (default: the keyframe being edited); changes nothing", false, find_in),
        c("script.find_next", "Find Next in Script", "", None, "{the script.find_in query, at?: the current match's character start (leave it out for the first)} → {index, start, end, line, column, total, wrapped} the match after `at`, wrapping round to the first; `index` is null when there is no match", false, find_next),
        c("script.find_prev", "Find Previous in Script", "", None, "{the script.find_in query, at?: the current match's character start (leave it out for the last)} → {index, start, end, line, column, total, wrapped} the match before `at`, wrapping round to the last; `index` is null when there is no match", false, find_prev),
        c("script.replace_in", "Replace in Script", "", None, "{text, replacement (with regex, $1 and ${name} put back a group; empty removes the match), match_case?, whole_word?, regex?, at?: the character start of the one match to replace (omit: every match), symbol?: id, layer?, frame?} → {replaced, cleared, text, after (the character just past the one replacement)} replaces matches in the one kept frame script as one undo step; a script left blank is cleared; a result past 1 MiB is refused whole", true, replace_in),
        c(
            "script.insert_instance_path",
            "Insert Instance Path",
            "",
            None,
            "{symbol?: id of a symbol whose timeline to list (default: the timeline being edited)} → a tree of named movie clips and buttons reachable from it. Each node has name; kind; relative (the names from that timeline joined with dots); absolute (from the main timeline starting at root); and children inside a movie clip. from_main is the named chain from the main timeline when every step was a named instance and null when it is not (from_main_known says which). Changes nothing",
            false,
            insert_instance_path,
        ),
        c("script.pin", "Pin Script", "View", Some("Ctrl+Shift+="), "{scene?, symbol?, layer?, frame?} keeps the script at that keyframe open in the Actions panel as a tab (default: the script shown), so it stays there while the timeline selection moves; pinning one already pinned switches to its tab", false, pin),
        c("script.unpin", "Unpin Script", "View", Some("Ctrl+Shift+-"), "{scene?, symbol?, layer?, frame? (default: the pinned script in front); layer? and frame? narrow the search} removes a pinned script's tab; nothing pinned is not an error", false, unpin),
        c("script.unpin_all", "Unpin All Scripts", "View", None, "{} removes every pinned script's tab; nothing pinned is not an error", false, unpin_all),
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

/// Reformats the keyframe's kept ActionScript 3.0 script in place, in one undo step. The
/// formatter only changes white space, so what the script does is unchanged; a script it can't
/// read (an unclosed string or comment) is refused rather than half-formatted.
fn format(s: &mut Session, p: &Value) -> Result<Value> {
    let opts = as3::format::Options {
        brace_next_line: opt_bool(p, "brace_next_line")?.unwrap_or(false),
        break_chained_calls: opt_bool(p, "break_chained_calls")?.unwrap_or(false),
        keep_array_indentation: opt_bool(p, "keep_array_indentation")?.unwrap_or(false),
        space_after_keywords: opt_bool(p, "space_after_keywords")?.unwrap_or(true),
    };
    let symbol = opt_u64(p, "symbol")?.map(SymbolId);
    let (lid, k) = keyframe_in(s, p, Scope::Keeps)?;
    let start = k.start;
    let old = match k.script.as_ref() {
        Some(FrameScript::Source(a)) => a.clone(),
        _ => return Err(EngineError::State(format!("the keyframe at frame {} keeps no script", start + 1))),
    };
    if old.language != Language::ActionScript3 {
        return Err(EngineError::State(format!("formatting is for ActionScript 3.0 scripts; this one is {}", old.language.label())));
    }
    let text = as3::format::try_format(&old.text, &opts).map_err(|e| EngineError::State(e.message))?;
    let changed = text != old.text;
    // A formatter must never change what a script does (ADR 0144). The layout is checked
    // against the compiler, not trusted: the script is rewritten only when the text before
    // and after compile to the same program.
    if changed {
        let Some(before) = meaning(&old.text) else {
            return Err(EngineError::State("formatting needs a script without problems, so that the result can be checked against it: fix what script.check lists first".into()));
        };
        if meaning(&text) != Some(before) {
            return Err(EngineError::State("the script was left as it is: laid out again it would not compile to the same program".into()));
        }
    }
    let after = if changed {
        let script = Arc::new(SourceScript::new(old.language, text));
        k.script = Some(FrameScript::Source(script.clone()));
        script
    } else {
        old
    };
    let which = timeline_of(&s.doc, symbol);
    let mut out = json!({"layer": lid.0, "keyframe": start, "changed": u32::from(changed), "language": after.language.key(), "lines": after.lines(), "bytes": after.text.len()});
    if let (Some(o), Value::Object(st)) = (out.as_object_mut(), status(after.compiled(), &links(&s.doc, which, after.compiled()))) {
        o.extend(st);
    }
    Ok(out)
}

/// What a script does: its compiled program with every source position taken out, or `None`
/// when it doesn't compile. Two texts with the same meaning run the same.
pub(crate) fn meaning(text: &str) -> Option<Value> {
    fn scrub(v: Value) -> Value {
        match v {
            Value::Object(m) => Value::Object(m.into_iter().filter(|(k, _)| !matches!(k.as_str(), "l" | "line" | "column")).map(|(k, x)| (k, scrub(x))).collect()),
            Value::Array(a) => Value::Array(a.into_iter().map(scrub).collect()),
            other => other,
        }
    }
    let compiled = as3::compile(text).ok()?;
    serde_json::to_value(compiled).ok().map(scrub)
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

fn pin(s: &mut Session, p: &Value) -> Result<Value> {
    let at = pin_at(s, p)?.pin();
    let existing = s.script_pins.iter().position(|x| x.same_place(&at));
    let (index, already) = match existing {
        Some(i) => {
            if let Some(pin) = s.script_pins.get_mut(i) {
                pin.owner_name = at.owner_name.clone();
                pin.layer_name = at.layer_name.clone();
            }
            (i, true)
        }
        None => {
            if s.script_pins.len() >= MAX_SCRIPT_PINS {
                return Err(EngineError::State(format!("the Actions panel keeps at most {MAX_SCRIPT_PINS} scripts pinned; unpin one first")));
            }
            s.script_pins.push(at.clone());
            (s.script_pins.len() - 1, false)
        }
    };
    s.script_pin_active = s.script_pins.get(index).cloned();
    Ok(json!({"pinned": pin_json(&at), "index": index, "already_pinned": already, "count": s.script_pins.len()}))
}

fn unpin(s: &mut Session, p: &Value) -> Result<Value> {
    let named = ["scene", "symbol", "layer", "frame"].iter().any(|k| p.get(*k).is_some());
    let index = if named {
        let symbol = opt_u64(p, "symbol")?.map(SymbolId);
        let scene = opt_u64(p, "scene")?.map_or(s.scene, |i| usize::try_from(i).unwrap_or(usize::MAX));
        let layer = opt_u64(p, "layer")?.map(LayerId);
        let frame = opt_u32(p, "frame")?;
        s.script_pins.iter().position(|x| {
            let same_owner = match (symbol, x.symbol) {
                (Some(a), Some(b)) => a == b,
                (None, None) => x.scene == scene,
                _ => false,
            };
            same_owner && layer.is_none_or(|l| x.layer == l) && frame.is_none_or(|f| x.frame == f)
        })
    } else {
        s.script_pin_active.as_ref().and_then(|a| s.script_pins.iter().position(|x| x.same_place(a)))
    };
    let Some(i) = index else {
        return Ok(json!({"unpinned": false, "count": s.script_pins.len(), "active": active_json(s)}));
    };
    let removed = s.script_pins.remove(i);
    if s.script_pin_active.as_ref().is_some_and(|a| a.same_place(&removed)) {
        // The neighbouring tab to the left comes forward, as a closed tab does.
        s.script_pin_active = i.checked_sub(1).and_then(|j| s.script_pins.get(j)).cloned();
    }
    Ok(json!({"unpinned": true, "removed": pin_json(&removed), "count": s.script_pins.len(), "active": active_json(s)}))
}

fn unpin_all(s: &mut Session, _: &Value) -> Result<Value> {
    let n = s.script_pins.len();
    s.script_pins.clear();
    s.script_pin_active = None;
    Ok(json!({"unpinned": n, "count": 0, "active": Value::Null}))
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

/// The script as the editor shows it (a CR LF pair is one break), or an error when the
/// keyframe runs an action list or a plug-in entry instead of code.
fn editor_text(s: &mut Session, p: &Value) -> Result<String> {
    let (_, k) = keyframe_in(s, p, Scope::Keeps)?;
    let raw = match &k.script {
        Some(FrameScript::Actions(_)) => return Err(EngineError::State("this keyframe runs an action list, not code".into())),
        Some(FrameScript::Plugin(_)) => return Err(EngineError::State("this keyframe runs a plug-in entry, not code".into())),
        Some(FrameScript::Source(src)) => src.text.clone(),
        None => String::new(),
    };
    Ok(if raw.contains('\r') { raw.replace("\r\n", "\n") } else { raw })
}

fn char_at(p: &Value, key: &str, default: usize, len: usize) -> Result<usize> {
    match opt_u64(p, key)? {
        None => Ok(default.min(len)),
        Some(n) => Ok(usize::try_from(n).map_or(len, |n| n.min(len))),
    }
}

/// `to` when the caller sent a caret, otherwise `from`, otherwise the start.
fn caret_at(p: &Value, len: usize) -> Result<usize> {
    if p.get("to").is_some_and(|v| !v.is_null()) { char_at(p, "to", 0, len) } else { char_at(p, "from", 0, len) }
}

fn write_edit(s: &mut Session, p: &Value, text: &str, edit: Edit) -> Result<Value> {
    let mut out = if edit.text == text {
        json!({})
    } else {
        // Indexing a non-object panics; hostile params are an error instead.
        let Some(mut q) = p.as_object().cloned() else {
            return Err(EngineError::Param("params must be an object".into()));
        };
        q.insert("text".into(), json!(edit.text));
        set(s, &Value::Object(q))?
    };
    if let Some(o) = out.as_object_mut() {
        o.insert("anchor".into(), json!(edit.anchor));
        o.insert("primary".into(), json!(edit.primary));
    }
    Ok(out)
}

fn indent_lines(s: &mut Session, p: &Value) -> Result<Value> {
    let text = editor_text(s, p)?;
    let len = text.chars().count();
    let edit = script_aids::indent_lines(&text, char_at(p, "from", 0, len)?, char_at(p, "to", len, len)?);
    write_edit(s, p, &text, edit)
}

fn outdent_lines(s: &mut Session, p: &Value) -> Result<Value> {
    let text = editor_text(s, p)?;
    let len = text.chars().count();
    let edit = script_aids::outdent_lines(&text, char_at(p, "from", 0, len)?, char_at(p, "to", len, len)?);
    write_edit(s, p, &text, edit)
}

fn toggle_comment(s: &mut Session, p: &Value) -> Result<Value> {
    let text = editor_text(s, p)?;
    let len = text.chars().count();
    let edit = script_aids::toggle_comment(&text, char_at(p, "from", 0, len)?, char_at(p, "to", len, len)?);
    write_edit(s, p, &text, edit)
}

fn duplicate_line(s: &mut Session, p: &Value) -> Result<Value> {
    let text = editor_text(s, p)?;
    let edit = script_aids::duplicate_line(&text, caret_at(p, text.chars().count())?);
    write_edit(s, p, &text, edit)
}

/// The plain-text pattern `script.find` and `script.replace_all` share. Patterns are not
/// accepted: the text is escaped, so a character such as `.` matches itself.
fn pattern(p: &Value) -> Result<regex::Regex> {
    let opts = crate::find::TextOptions {
        match_case: opt_bool(p, "match_case")?.unwrap_or(false),
        whole_word: opt_bool(p, "whole_word")?.unwrap_or(false),
        regex: false,
    };
    match crate::find::text_needle(str_req(p, "text")?, opts)? {
        crate::find::Needle::Text { re, .. } => Ok(re),
        crate::find::Needle::Font(_) | crate::find::Needle::Color(_) | crate::find::Needle::Symbol(_) | crate::find::Needle::Sound(_) | crate::find::Needle::Bitmap(_) => Err(EngineError::Param("type something to find".into())),
    }
}

/// The most characters of a line a hit carries: a script kept on one long line would otherwise
/// be copied once for every match in it.
const LINE_TEXT_CHARS: usize = 240;

/// Walks one script's matches in order, keeping the line and column as it goes, so a script
/// costs one pass however many matches it has. Lines and columns start at 1; columns count
/// characters.
struct Lines<'a> {
    text: &'a str,
    /// Bytes of `text` already counted.
    at: usize,
    line: u32,
    /// Byte where the current line starts.
    start: usize,
    column: u32,
}

impl<'a> Lines<'a> {
    fn new(text: &'a str) -> Self {
        Lines { text, at: 0, line: 1, start: 0, column: 1 }
    }

    /// The line, column and (shortened) line text of byte `to`, which is never before the last
    /// one asked for.
    fn advance(&mut self, to: usize) -> (u32, u32, String) {
        let to = to.min(self.text.len());
        for (i, c) in self.text.get(self.at..to).unwrap_or("").char_indices() {
            if c == '\n' {
                self.line = self.line.saturating_add(1);
                self.start = self.at + i + 1;
                self.column = 1;
            } else {
                self.column = self.column.saturating_add(1);
            }
        }
        self.at = self.at.max(to);
        let tail = self.text.get(self.start..).unwrap_or("");
        let raw = tail.split('\n').next().unwrap_or("");
        let line_text: String = raw.strip_suffix('\r').unwrap_or(raw).chars().take(LINE_TEXT_CHARS).collect();
        (self.line, self.column, line_text)
    }
}

fn hit(at: &Value, layer: u64, frame: u32, line: u32, column: u32, line_text: String) -> Value {
    let mut v = json!({"layer": layer, "frame": frame, "line": line, "column": column, "line_text": line_text});
    if let (Some(o), Some(e)) = (v.as_object_mut(), at.as_object()) {
        o.extend(e.clone());
    }
    v
}

/// Every kept script, scenes in order, then library symbols, layers in stack order, keyframes
/// in order, with where it is (`{scene}` or `{symbol}`).
fn each_script(doc: &Document, mut f: impl FnMut(Value, u64, u32, &str) -> bool) {
    let timelines = doc.scenes.iter().enumerate().map(|(i, sc)| (json!({"scene": i}), &sc.timeline)).chain(doc.library.iter().map(|sym| (json!({"symbol": sym.id.0}), &sym.timeline)));
    for (at, tl) in timelines {
        for l in &tl.layers {
            for k in &l.keyframes {
                let Some(src) = k.script.as_ref().and_then(FrameScript::source) else { continue };
                if !f(at.clone(), l.id.0, k.start, &src.text) {
                    return;
                }
            }
        }
    }
}

/// Every non-empty match in every kept script, at most [`crate::find::MAX_HITS`] of them, and
/// whether there were more.
fn collect(doc: &Document, re: &regex::Regex) -> (Vec<Value>, bool) {
    let mut out = Vec::new();
    let mut more = false;
    each_script(doc, |at, layer, frame, text| {
        let mut lines = Lines::new(text);
        for m in re.find_iter(text).filter(|m| !m.range().is_empty()) {
            if out.len() >= crate::find::MAX_HITS {
                more = true;
                return false;
            }
            let (line, column, line_text) = lines.advance(m.start());
            out.push(hit(&at, layer, frame, line, column, line_text));
        }
        true
    });
    (out, more)
}

fn find(s: &mut Session, p: &Value) -> Result<Value> {
    let re = pattern(p)?;
    let (matches, more) = collect(&s.doc, &re);
    let total = matches.len();
    Ok(json!({"matches": matches, "total": total, "more": more}))
}

/// How many matches `script.replace_all` would change. `None` when `p` is not that query, so a
/// confirmation is not asked for a command that would only report an error.
pub(crate) fn replace_count(s: &Session, p: &Value) -> Option<usize> {
    p.get("replacement")?.as_str()?;
    let re = pattern(p).ok()?;
    let mut n = 0usize;
    each_script(&s.doc, |_, _, _, text| {
        n = n.saturating_add(re.find_iter(text).filter(|m| !m.range().is_empty()).count());
        true
    });
    Some(n)
}

/// The text a replacement would write, when it actually changes the script. Hits are counted
/// on the original text: the replacement is not searched again.
fn rewrite(script: Option<&FrameScript>, re: &regex::Regex, replacement: &str) -> Option<(Language, Option<String>, usize)> {
    let src = script.and_then(FrameScript::source)?;
    let hits = re.find_iter(&src.text).filter(|m| !m.range().is_empty()).count();
    if hits == 0 {
        return None;
    }
    // Too long is decided before the text is built: a long replacement times many matches is
    // never allocated.
    if hits.saturating_mul(replacement.len()).saturating_add(src.text.len()) > actions::MAX_SOURCE_BYTES.saturating_mul(2) {
        return Some((src.language, None, hits));
    }
    let next = re.replace_all(&src.text, regex::NoExpand(replacement)).into_owned();
    (next != src.text).then_some((src.language, Some(next), hits))
}

fn replace_all(s: &mut Session, p: &Value) -> Result<Value> {
    let re = pattern(p)?;
    let replacement = str_req(p, "replacement")?;
    let mut replaced = 0usize;
    let mut scripts = 0usize;
    let mut skipped = 0usize;
    let mut notes: Vec<String> = Vec::new();
    let mut one = |tl: &mut anicraft_doc::Timeline| {
        for layer in &mut tl.layers {
            // A layer with nothing to replace keeps sharing its frames with the undo history.
            if !layer.keyframes.iter().any(|k| k.script.as_ref().and_then(FrameScript::source).is_some_and(|src| re.find_iter(&src.text).any(|m| !m.range().is_empty()))) {
                continue;
            }
            let layer = Arc::make_mut(layer);
            for key in &mut layer.keyframes {
                let Some((lang, next, hits)) = rewrite(key.script.as_ref(), &re, replacement) else { continue };
                let Some(next) = next.filter(|n| n.len() <= actions::MAX_SOURCE_BYTES) else {
                    skipped += 1;
                    if !notes.iter().any(|n| n == "a script would be too long") {
                        notes.push("a script would be too long".into());
                    }
                    continue;
                };
                let key = Arc::make_mut(key);
                key.script = if next.trim().is_empty() { None } else { Some(FrameScript::Source(Arc::new(SourceScript::new(lang, next)))) };
                replaced += hits;
                scripts += 1;
            }
        }
    };
    for scene in &mut s.doc.scenes {
        one(&mut Arc::make_mut(scene).timeline);
    }
    for symbol in &mut s.doc.library {
        one(&mut Arc::make_mut(symbol).timeline);
    }
    Ok(json!({"replaced": replaced, "scripts": scripts, "skipped": skipped, "notes": notes}))
}

// ----- find and replace in one script --------------------------------------------------------

/// The pattern a find or replace in one script uses, and whether a replacement expands `$1`
/// groups. A pattern is taken only when `regex` is set; otherwise the text matches itself.
fn text_query(p: &Value) -> Result<(regex::Regex, bool)> {
    let opts = crate::find::TextOptions {
        match_case: opt_bool(p, "match_case")?.unwrap_or(false),
        whole_word: opt_bool(p, "whole_word")?.unwrap_or(false),
        regex: opt_bool(p, "regex")?.unwrap_or(false),
    };
    match crate::find::text_needle(str_req(p, "text")?, opts)? {
        crate::find::Needle::Text { re, expand } => Ok((re, expand)),
        _ => Err(EngineError::Param("type something to find".into())),
    }
}

/// One match in a script: its characters, and its 1-based line and column.
struct Found {
    start: usize,
    end: usize,
    line: u32,
    column: u32,
}

impl Found {
    fn to_json(&self) -> Value {
        json!({"start": self.start, "end": self.end, "line": self.line, "column": self.column})
    }
}

/// Every non-empty match of `re` in `text`, in order, and whether there were more than
/// [`crate::find::MAX_HITS`]. Line and column are counted in the same pass, so a long script with
/// many matches takes time in the length of the text, not its square.
fn matches_in(re: &regex::Regex, text: &str) -> (Vec<Found>, bool) {
    let mut out = Vec::new();
    let (mut at, mut line, mut column) = (0usize, 1u32, 1u32);
    for (start_byte, _, start, end) in crate::find::text_matches(re, text) {
        if out.len() >= crate::find::MAX_HITS {
            return (out, true);
        }
        for c in text.get(at..start_byte).unwrap_or("").chars() {
            if c == '\n' {
                line = line.saturating_add(1);
                column = 1;
            } else {
                column = column.saturating_add(1);
            }
        }
        at = start_byte;
        out.push(Found { start, end, line, column });
    }
    (out, false)
}

/// The script kept on the keyframe `p` names, or `""` when it keeps none.
fn kept_text(k: &anicraft_doc::Keyframe) -> &str {
    k.script.as_ref().and_then(FrameScript::source).map_or("", |src| src.text.as_str())
}

fn find_in(s: &mut Session, p: &Value) -> Result<Value> {
    let (re, _) = text_query(p)?;
    let (_, k) = keyframe_in(s, p, Scope::Keeps)?;
    let (found, truncated) = matches_in(&re, kept_text(k));
    Ok(json!({"matches": found.iter().map(Found::to_json).collect::<Vec<_>>(), "total": found.len(), "truncated": truncated}))
}

/// The match after (or before) the one at `at`; `None` when there is none. Leaving `at` out
/// starts at the first (or the last), and both wrap round.
fn next_index(found: &[Found], at: Option<usize>, forward: bool) -> Option<usize> {
    let n = found.len();
    if n == 0 {
        return None;
    }
    Some(match (at, forward) {
        (None, true) => 0,
        (None, false) => n - 1,
        (Some(a), true) => found.iter().position(|m| m.start > a).unwrap_or(0),
        (Some(a), false) => found.iter().rposition(|m| m.start < a).unwrap_or(n - 1),
    })
}

fn step_in(s: &mut Session, p: &Value, forward: bool) -> Result<Value> {
    let (re, _) = text_query(p)?;
    let at = opt_u64(p, "at")?.and_then(|n| usize::try_from(n).ok());
    let (_, k) = keyframe_in(s, p, Scope::Keeps)?;
    let (found, _) = matches_in(&re, kept_text(k));
    let Some(index) = next_index(&found, at, forward) else {
        return Ok(json!({"index": Value::Null, "total": 0, "wrapped": false}));
    };
    let wrapped = at.is_some_and(|a| if forward { !found.iter().any(|m| m.start > a) } else { !found.iter().any(|m| m.start < a) });
    let m = &found[index];
    let mut v = m.to_json();
    v["index"] = json!(index);
    v["total"] = json!(found.len());
    v["wrapped"] = json!(wrapped);
    Ok(v)
}

fn find_next(s: &mut Session, p: &Value) -> Result<Value> {
    step_in(s, p, true)
}

fn find_prev(s: &mut Session, p: &Value) -> Result<Value> {
    step_in(s, p, false)
}

fn replace_in(s: &mut Session, p: &Value) -> Result<Value> {
    let (re, expand) = text_query(p)?;
    let replacement = str_req(p, "replacement")?;
    let only = opt_u64(p, "at")?.and_then(|n| usize::try_from(n).ok());
    let (_, k) = keyframe_in(s, p, Scope::Keeps)?;
    let Some(src) = k.script.as_ref().and_then(FrameScript::source).cloned() else {
        return if only.is_some() {
            Err(EngineError::State("that match isn't there any more; search again".into()))
        } else {
            Ok(json!({"replaced": 0, "cleared": false, "text": ""}))
        };
    };
    // The count is over the whole script, not the list find caps: a replace changes them all.
    let (hits, at_end) = match only {
        Some(a) => match crate::find::text_matches(&re, &src.text).find(|(_, _, start, _)| *start == a) {
            Some((_, _, _, end)) => (1usize, end),
            None => (0, a),
        },
        None => (crate::find::text_matches(&re, &src.text).count(), 0),
    };
    let Some(next) = crate::find::replace_text(&re, expand, &src.text, replacement, only) else {
        return if only.is_some() {
            Err(EngineError::State("that match isn't there any more; search again".into()))
        } else {
            Ok(json!({"replaced": 0, "cleared": false, "text": src.text.as_str()}))
        };
    };
    if next.len() > actions::MAX_SOURCE_BYTES {
        return Err(EngineError::Param(format!("the script would be longer than {} KiB: make the replacement shorter", actions::MAX_SOURCE_BYTES / 1024)));
    }
    // Where the one replacement ends in the new text, so a Replace can go on to the next match.
    let delta = next.chars().count() as i64 - src.text.chars().count() as i64;
    let after = usize::try_from((at_end as i64 + delta).max(0)).unwrap_or(0);
    let cleared = next.trim().is_empty();
    k.script = if cleared { None } else { Some(FrameScript::Source(Arc::new(SourceScript::new(src.language, next.clone())))) };
    Ok(json!({"replaced": hits, "cleared": cleared, "text": next, "after": after}))
}

/// How far under a script's timeline named instances are listed, and how many. The same bounds
/// the action target list has always used: the timeline itself is level 0.
const NAMED_DEPTH: usize = 3;
const NAMED_CAP: usize = 200;

/// A named movie clip or button, and the named instances inside a movie clip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedInstance {
    pub name: String,
    pub kind: SymbolKind,
    pub children: Vec<NamedInstance>,
}

/// Named movie clips and buttons on `tl` and inside movie clips, outer first. Graphics, shapes
/// and instances with no name are left out. A button is listed and not opened. The first of a
/// repeated name on one timeline wins.
pub fn named_instances(doc: &Document, tl: &Timeline) -> Vec<NamedInstance> {
    let mut n = 0;
    let mut out = Vec::new();
    walk_named(doc, tl, 0, &mut n, &mut out);
    out
}

fn walk_named(doc: &Document, tl: &Timeline, depth: usize, n: &mut usize, out: &mut Vec<NamedInstance>) {
    if depth > NAMED_DEPTH || *n >= NAMED_CAP {
        return;
    }
    for hit in named_on(doc, tl) {
        if *n >= NAMED_CAP {
            return;
        }
        *n += 1;
        let mut children = Vec::new();
        if hit.kind == SymbolKind::MovieClip
            && let Some(sym) = doc.symbol(hit.symbol)
        {
            walk_named(doc, &sym.timeline, depth + 1, n, &mut children);
        }
        out.push(NamedInstance { name: hit.name, kind: hit.kind, children });
    }
}

struct Hit {
    name: String,
    kind: SymbolKind,
    symbol: SymbolId,
}

/// Named movie clips and buttons on `tl`, in document order, the first of each name.
fn named_on(doc: &Document, tl: &Timeline) -> Vec<Hit> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for e in tl.layers.iter().flat_map(|l| l.keyframes.iter()).flat_map(|k| k.elements.iter()) {
        let ElementKind::Symbol { symbol, .. } = &e.kind else { continue };
        let Some(sym) = doc.symbol(*symbol) else { continue };
        if e.name.is_empty() || sym.kind == SymbolKind::Graphic || !seen.insert(e.name.clone()) {
            continue;
        }
        out.push(Hit { name: e.name.clone(), kind: sym.kind, symbol: *symbol });
    }
    out
}

/// The instance names from the main timeline down to the timeline being edited, when every
/// symbol on the way was opened from a named instance. `Some([])` on the main timeline. `None`
/// when a symbol was opened from the Library or through an instance with no name. A group adds
/// no name.
pub fn path_from_main(doc: &Document, scene: usize, editing: &[EditLevel]) -> Option<Vec<String>> {
    let mut names = Vec::new();
    for (i, level) in editing.iter().enumerate() {
        let below = timeline_at(doc, scene, &editing[..i])?;
        match level.symbol() {
            Some(id) => {
                let (layer, eid) = level.instance?;
                names.push(instance_name(below, layer, level.frame, eid)?);
                doc.symbol(id)?;
            }
            None => {
                group_members(below, level)?;
            }
        }
    }
    Some(names)
}

/// The named chain [`path_from_main`] reports for the timeline the session is editing.
pub fn editing_path(s: &Session) -> Option<Vec<String>> {
    path_from_main(&s.doc, s.scene, &s.editing)
}

fn timeline_at<'a>(doc: &'a Document, scene: usize, editing: &[EditLevel]) -> Option<&'a Timeline> {
    let mut tl = doc.timeline(scene);
    for level in editing {
        tl = next_timeline(doc, tl, level)?;
    }
    Some(tl)
}

fn next_timeline<'a>(doc: &'a Document, tl: &'a Timeline, level: &EditLevel) -> Option<&'a Timeline> {
    match level.symbol() {
        Some(id) => doc.symbol(id).map(|s| &s.timeline),
        None => group_members(tl, level),
    }
}

fn group_members<'a>(tl: &'a Timeline, level: &EditLevel) -> Option<&'a Timeline> {
    let (layer, id) = level.instance?;
    let frame = tl.layer(layer)?.keyframe_at(level.frame)?;
    match &frame.elements.iter().find(|e| e.id == id)?.kind {
        ElementKind::Group { members } => Some(members),
        _ => None,
    }
}

fn instance_name(tl: &Timeline, layer: LayerId, frame: u32, id: ElementId) -> Option<String> {
    let name = tl.layer(layer)?.keyframe_at(frame)?.elements.iter().find(|e| e.id == id)?.name.clone();
    (!name.is_empty()).then_some(name)
}

fn insert_instance_path(s: &mut Session, p: &Value) -> Result<Value> {
    let symbol = opt_u64(p, "symbol")?.map(SymbolId);
    let (timeline, from_main) = match symbol {
        Some(id) => {
            let sym = s.doc.symbol(id).ok_or_else(|| EngineError::State(format!("no symbol with id {}", id.0)))?;
            (sym.timeline.clone(), None)
        }
        None => {
            let from_main = path_from_main(&s.doc, s.scene, &s.editing);
            (s.timeline().clone(), from_main)
        }
    };
    Ok(instances_json(&named_instances(&s.doc, &timeline), from_main))
}

fn instances_json(nodes: &[NamedInstance], from_main: Option<Vec<String>>) -> Value {
    let known = from_main.is_some();
    let mut down = Vec::new();
    let instances = {
        let prefix = from_main.as_deref().unwrap_or(&[]);
        nodes.iter().map(|n| node_json(n, prefix, &mut down)).collect::<Vec<_>>()
    };
    json!({
        "from_main": match &from_main {
            Some(p) => json!(p),
            None => Value::Null,
        },
        "from_main_known": known,
        "instances": instances,
    })
}

fn node_json(node: &NamedInstance, from_main: &[String], down: &mut Vec<String>) -> Value {
    down.push(node.name.clone());
    let path = path_text(&[], down, false);
    let absolute = path_text(from_main, down, true);
    let children: Vec<Value> = node.children.iter().map(|c| node_json(c, from_main, down)).collect();
    down.pop();
    json!({
        "name": node.name,
        "kind": crate::cmds_library::kind_key(node.kind),
        "relative": path,
        "absolute": absolute,
        "children": children,
    })
}

fn path_text(from_main: &[String], down: &[String], absolute: bool) -> String {
    let from: Vec<&str> = from_main.iter().map(String::as_str).collect();
    let names: Vec<&str> = down.iter().map(String::as_str).collect();
    let prefix: &[&str] = if absolute { &from } else { &[] };
    actions::instance_path(prefix, &names, absolute)
}
