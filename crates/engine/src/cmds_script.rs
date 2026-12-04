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
//!
//! `script.pin / unpin / unpin_all` keep scripts open in the Actions panel as tabs while the
//! timeline selection moves. Pinned scripts are view state: they stay with this session, are
//! not saved in the document, and are not undo steps.

use crate::cmds_actions::{Scope, keyframe_in};
use crate::params::*;
use crate::{CommandSpec, EngineError, Result, Session};
use anicraft_doc::actions::as3::Problem;
use anicraft_doc::actions::{self, CompileResult, FrameScript, Language, SourceScript};
use anicraft_doc::player::{TimelineRef, link_problems};
use anicraft_doc::{Document, LayerId, LayerKind, Linkage, SymbolId, SymbolKind};
use serde_json::{Value, json};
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
        c("script.set_class", "Set Script Class", "", None, "{symbol?: id (default: the document), class: dotted class name (\"\" clears), base?: the class it extends} sets a symbol's linkage class, or the document class; kept as text, not run", true, set_class),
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
