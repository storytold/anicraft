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
//! How the script editor shows its code is a view setting, like the rulers and grid:
//! `script.word_wrap`, `script.invisibles`, `script.line_numbers` and `script.folding_margin`
//! set [`ScriptView`] on the session, which the editor keeps in its preferences. These change
//! nothing in the document. `script.fold_toggle` and `script.fold_all` fold and unfold blocks in
//! that view: the folded regions are kept there too, never in the script, so a folded line is
//! only hidden on screen.

use crate::cmds_actions::{Scope, keyframe_in};
use crate::params::*;
use crate::{CommandSpec, EngineError, Result, Session};
use anicraft_doc::actions::as3::Problem;
use anicraft_doc::actions::as3::fold;
use anicraft_doc::actions::{self, CompileResult, FrameScript, Language, SourceScript};
use anicraft_doc::player::{TimelineRef, link_problems};
use anicraft_doc::{Document, Linkage, SymbolId, SymbolKind};
use serde_json::{Value, json};
use std::sync::Arc;

/// How the script editor shows its code (`View › Word Wrap` and the two beside it): the
/// editor's working setting, like [`crate::ViewAids`], never the document's or its undo history.
/// The desktop app keeps it in its preferences, so it comes back next session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptView {
    /// Long lines wrap at word boundaries inside the editor instead of running past its edge.
    pub word_wrap: bool,
    /// Spaces, tabs and line ends show as faint marks.
    pub invisibles: bool,
    /// The line-number gutter shows beside the code.
    pub line_numbers: bool,
    /// The folding margin shows beside the numbers.
    pub folding_margin: bool,
    /// The folded blocks, as 1-based `(first line, last line)` pairs. Only blocks that are still
    /// foldable in the script shown apply; an edit that moves them simply drops them.
    pub folds: std::collections::BTreeSet<(u32, u32)>,
}

impl Default for ScriptView {
    fn default() -> Self {
        // As the editor opens: line numbers and the folding margin show; wrapping and the marks
        // are off; nothing is folded.
        ScriptView { word_wrap: false, invisibles: false, line_numbers: true, folding_margin: true, folds: Default::default() }
    }
}

pub fn specs() -> Vec<CommandSpec> {
    let c = |id, label, menu, shortcut, params, mutates, run| CommandSpec { id, label, menu, shortcut, params, mutates, run };
    vec![
        c("script.set", "Set Frame Script", "", None, "{text?: the script, verbatim (\"\" clears; at most 1 MiB), language?: must match the document's script_language if passed, symbol?: id, layer?, frame?} keeps a script on the keyframe at the frame in the document's script language (it replaces actions there); ActionScript 3.0 in the subset runs in Test Movie and the HTML export, the rest is kept and not run (`runs`, `problems` say which)", true, set as crate::RunFn),
        c("script.set_language", "Set Script Language", "", None, "{language: actionscript3|actionscript1or2|other} sets the document's script language and updates all kept frame scripts in one undo step", true, set_language),
        c("script.clear", "Clear Frame Script", "", None, "{symbol?, layer?, frame?} removes the keyframe's kept script (actions are left alone: actions.clear)", true, clear),
        c("script.list", "List Frame Scripts", "", None, "{text?: bool (default true)} every kept script in every scene and symbol, with its text, whether it runs and its problems, plus the document's script language, symbol linkage classes and the document class", false, list),
        c("script.check", "Check Frame Script", "", None, "{text: the script, language?: actionscript3|actionscript1or2|other (default: the document's script language)} whether it would run (the ActionScript 3.0 subset, ADR 0013), its problems with line and column, what is ignored, the names it takes from other frames of its timeline (`uses`), and what it compiles to (`steps`, `program`); changes nothing", false, check),
        c("script.set_class", "Set Script Class", "", None, "{symbol?: id (default: the document), class: dotted class name (\"\" clears), base?: the class it extends} sets a symbol's linkage class, or the document class; kept as text, not run", true, set_class),
        c("script.find", "Find in Scripts", "Edit", None, "{text: what to find (plain text, not a pattern), match_case?: bool (default false), whole_word?: bool (default false)} → {matches: [{scene | symbol, layer, frame (the keyframe's first frame, from 0), line, column (both from 1, in characters), line_text}], total} every match in every kept frame script, scenes then symbols; action lists and plug-in entries are not scripts", false, find),
        c("script.replace_all", "Replace in Scripts", "", None, "{text, replacement (plain text; empty removes the match; a $ is kept as written), match_case?, whole_word?} replaces every match in every kept frame script, as one undo step (asks first above 100 matches) → {replaced, scripts, skipped, notes}; a script that would pass 1 MiB is left unchanged and counted in skipped; a script left blank is cleared", true, replace_all),
        c("script.goto_line", "Go to Line", "Edit", None, "{line: a 1-based line number, symbol?: id, layer?, frame?} → {line, column: 1, index (the line start's 0-based character offset), total_lines} where the caret goes for that line of the one kept frame script at that keyframe (default: the keyframe being edited); a line past the end clamps to the last line and a line below 1 to the first; an empty script is line 1, character 0; changes nothing", false, goto_line),
        c("script.find_in", "Find in Script", "Edit", None, "{text, match_case?: bool (default false), whole_word?: bool (default false), regex?: bool (default false; a pattern, run in linear time and size-limited), symbol?: id, layer?, frame?} → {matches: [{start, end (characters, from 0), line, column (from 1)}], total, truncated} every match in the one kept frame script at that keyframe (default: the keyframe being edited); changes nothing", false, find_in),
        c("script.find_next", "Find Next in Script", "", None, "{the script.find_in query, at?: the current match's character start (leave it out for the first)} → {index, start, end, line, column, total, wrapped} the match after `at`, wrapping round to the first; `index` is null when there is no match", false, find_next),
        c("script.find_prev", "Find Previous in Script", "", None, "{the script.find_in query, at?: the current match's character start (leave it out for the last)} → {index, start, end, line, column, total, wrapped} the match before `at`, wrapping round to the last; `index` is null when there is no match", false, find_prev),
        c("script.replace_in", "Replace in Script", "", None, "{text, replacement (with regex, $1 and ${name} put back a group; empty removes the match), match_case?, whole_word?, regex?, at?: the character start of the one match to replace (omit: every match), symbol?: id, layer?, frame?} → {replaced, cleared, text, after (the character just past the one replacement)} replaces matches in the one kept frame script as one undo step; a script left blank is cleared; a result past 1 MiB is refused whole", true, replace_in),
        c("script.word_wrap", "Word Wrap", "View", None, "{on?: bool} (default: toggle) long lines in the Actions panel's code wrap at word boundaries inside the editor instead of running past its edge; the gutter still numbers logical lines only; kept with the preferences, changes nothing in the document", false, |s, p| toggle_view(s, p, |v| &mut v.word_wrap)),
        c("script.invisibles", "Show Invisible Characters", "View", Some("Ctrl+Shift+8"), "{on?: bool} (default: toggle) spaces, tabs and line ends in the code shown as faint marks, without changing the script or where the caret and selection are; kept with the preferences", false, |s, p| toggle_view(s, p, |v| &mut v.invisibles)),
        c("script.line_numbers", "Line Numbers", "View", None, "{on?: bool} (default: toggle) the line-number gutter beside the code; off, the code takes its width; kept with the preferences", false, |s, p| toggle_view(s, p, |v| &mut v.line_numbers)),
        c("script.folding_margin", "Folding Margin", "View", None, "{on?: bool} (default: toggle) the narrow margin beside the line numbers with a box on the first line of every foldable block; off, the code takes its width; kept with the preferences", false, |s, p| toggle_view(s, p, |v| &mut v.folding_margin)),
        c("script.fold_toggle", "Toggle Fold", "View", None, "{line?: 1-based line (default: the first line)} folds or unfolds the innermost foldable block ({ } over more than one line, /* */, or [ ]) holding that line of the one kept frame script at that keyframe (default: the keyframe being edited), at the caret's line in the editor; changes the view only, never the script → {start, end, folded, folds}", false, fold_toggle),
        c("script.fold_all", "Toggle All Folds", "View", None, "{fold?: bool} folds every foldable block in the one kept frame script at that keyframe, or unfolds them all when false; left out, turns them all over; changes the view only, never the script → {folded, folded_blocks, folds}", false, fold_all),
    ]
}

/// The folded blocks as the fold commands return them: `[[first line, last line], …]`.
fn fold_list(folds: &std::collections::BTreeSet<(u32, u32)>) -> Value {
    Value::Array(folds.iter().map(|(start, end)| json!([start, end])).collect())
}

/// A script view option toggled or set: `on` given sets it, left out turns it over. Returns the
/// three options, as every one of them does.
fn toggle_view(s: &mut Session, p: &Value, field: fn(&mut ScriptView) -> &mut bool) -> Result<Value> {
    let f = field(&mut s.script_view);
    *f = opt_bool(p, "on")?.unwrap_or(!*f);
    Ok(script_view_json(s))
}

/// The script editor's view options, as its commands return them.
pub(crate) fn script_view_json(s: &Session) -> Value {
    let v = &s.script_view;
    json!({
        "word_wrap": v.word_wrap,
        "invisibles": v.invisibles,
        "line_numbers": v.line_numbers,
        "folding_margin": v.folding_margin,
        "folds": fold_list(&v.folds),
    })
}

/// The blocks of the kept script at a keyframe that can fold now, in line order.
fn foldable(s: &mut Session, p: &Value) -> Result<Vec<fold::Fold>> {
    let (_, k) = keyframe_in(s, p, Scope::Keeps)?;
    Ok(fold::folds(kept_text(k)))
}

/// `script.fold_toggle`: the innermost foldable block holding `line`, folded or unfolded.
fn fold_toggle(s: &mut Session, p: &Value) -> Result<Value> {
    let line = opt_u64(p, "line")?.unwrap_or(1);
    let line = u32::try_from(line).unwrap_or(u32::MAX).max(1);
    let regions = foldable(s, p)?;
    let region = fold::enclosing_in(&regions, line).ok_or_else(|| EngineError::State(format!("no multi-line block to fold at line {line}")))?;
    let key = (region.start, region.end);
    // A fold from another script stays only while it still names a block here.
    s.script_view.folds.retain(|f| regions.iter().any(|r| (r.start, r.end) == *f));
    let folded = if s.script_view.folds.remove(&key) {
        false
    } else {
        s.script_view.folds.insert(key);
        true
    };
    Ok(json!({"start": region.start, "end": region.end, "folded": folded, "folds": fold_list(&s.script_view.folds)}))
}

/// `script.fold_all`: every foldable block folded or unfolded. Left out, `fold` turns them over:
/// any block folded means unfold them all, none folded means fold them all.
fn fold_all(s: &mut Session, p: &Value) -> Result<Value> {
    let want = opt_bool(p, "fold")?;
    if want == Some(false) {
        s.script_view.folds.clear();
        return Ok(json!({"folded": false, "folded_blocks": 0, "folds": fold_list(&s.script_view.folds)}));
    }
    let regions = foldable(s, p)?;
    s.script_view.folds.retain(|f| regions.iter().any(|r| (r.start, r.end) == *f));
    let fold = want.unwrap_or(s.script_view.folds.is_empty());
    s.script_view.folds = if fold { regions.iter().map(|r| (r.start, r.end)).collect() } else { Default::default() };
    Ok(json!({"folded": fold, "folded_blocks": s.script_view.folds.len(), "folds": fold_list(&s.script_view.folds)}))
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

/// A byte offset snapped back to a character boundary, so a column is never read mid-character.
fn char_floor(text: &str, at: usize) -> usize {
    let at = at.min(text.len());
    if text.is_char_boundary(at) {
        return at;
    }
    let mut floor = 0usize;
    for (i, _) in text.char_indices() {
        if i >= at {
            break;
        }
        floor = i;
    }
    floor
}

/// 1-based line and character column of byte `at`, and that line with a trailing CR removed.
fn line_at(text: &str, at: usize) -> (u32, u32, String) {
    let at = char_floor(text, at);
    let mut line = 1u32;
    let mut start = 0usize;
    for (i, c) in text.char_indices() {
        if i >= at {
            break;
        }
        if c == '\n' {
            line = line.saturating_add(1);
            start = i + c.len_utf8();
        }
    }
    let tail = text.get(start..).unwrap_or("");
    let raw = tail.get(..tail.find('\n').unwrap_or(tail.len())).unwrap_or("");
    let line_text = raw.strip_suffix('\r').unwrap_or(raw).to_string();
    let column = u32::try_from(text.get(start..at).unwrap_or("").chars().count()).unwrap_or(u32::MAX).saturating_add(1);
    (line, column, line_text)
}

fn hit(at: &Value, layer: u64, frame: u32, line: u32, column: u32, line_text: String) -> Value {
    let mut v = json!({"layer": layer, "frame": frame, "line": line, "column": column, "line_text": line_text});
    if let (Some(o), Some(e)) = (v.as_object_mut(), at.as_object()) {
        o.extend(e.clone());
    }
    v
}

/// Every non-empty match in every kept script: scenes in order, then library symbols, layers
/// in stack order, keyframes in order. `at` is `{scene}` or `{symbol}`.
fn collect(doc: &Document, re: &regex::Regex) -> Vec<Value> {
    let mut out = Vec::new();
    let mut take = |at: Value, tl: &anicraft_doc::Timeline| {
        for l in &tl.layers {
            for k in &l.keyframes {
                let Some(src) = k.script.as_ref().and_then(FrameScript::source) else { continue };
                for m in re.find_iter(&src.text) {
                    if m.range().is_empty() {
                        continue;
                    }
                    let (line, column, line_text) = line_at(&src.text, m.start());
                    out.push(hit(&at, l.id.0, k.start, line, column, line_text));
                }
            }
        }
    };
    for (i, sc) in doc.scenes.iter().enumerate() {
        take(json!({"scene": i}), &sc.timeline);
    }
    for sym in &doc.library {
        take(json!({"symbol": sym.id.0}), &sym.timeline);
    }
    out
}

fn find(s: &mut Session, p: &Value) -> Result<Value> {
    let re = pattern(p)?;
    let matches = collect(&s.doc, &re);
    let total = matches.len();
    Ok(json!({"matches": matches, "total": total}))
}

/// How many matches `script.replace_all` would change. `None` when `p` is not that query, so a
/// confirmation is not asked for a command that would only report an error.
pub(crate) fn replace_count(s: &Session, p: &Value) -> Option<usize> {
    p.get("replacement")?.as_str()?;
    let re = pattern(p).ok()?;
    Some(collect(&s.doc, &re).len())
}

/// The text a replacement would write, when it actually changes the script. Hits are counted
/// on the original text: the replacement is not searched again.
fn rewrite(script: Option<&FrameScript>, re: &regex::Regex, replacement: &str) -> Option<(Language, String, usize)> {
    let src = script.and_then(FrameScript::source)?;
    let hits = re.find_iter(&src.text).filter(|m| !m.range().is_empty()).count();
    if hits == 0 {
        return None;
    }
    let next = re.replace_all(&src.text, regex::NoExpand(replacement)).into_owned();
    (next != src.text).then_some((src.language, next, hits))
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
            let layer = Arc::make_mut(layer);
            for key in &mut layer.keyframes {
                let Some((lang, next, hits)) = rewrite(key.script.as_ref(), &re, replacement) else { continue };
                if next.len() > actions::MAX_SOURCE_BYTES {
                    skipped += 1;
                    if !notes.iter().any(|n| n == "a script would be too long") {
                        notes.push("a script would be too long".into());
                    }
                    continue;
                }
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

/// The 0-based character offset where 1-based `line` starts (lines split at `\n`). `line` is
/// already within the script; an empty script has one line starting at 0.
fn line_start(text: &str, line: u64) -> usize {
    let mut at = 0usize;
    for (i, part) in text.split('\n').enumerate() {
        if i as u64 + 1 >= line {
            break;
        }
        at += part.chars().count() + 1;
    }
    at
}

/// `script.goto_line`: where the caret goes for a line in one kept script. A line past the end
/// clamps to the last and one below 1 to the first, so an editor never has to guess.
fn goto_line(s: &mut Session, p: &Value) -> Result<Value> {
    let want = opt_u64(p, "line")?.ok_or_else(|| EngineError::Param("param 'line' is required (a 1-based line number)".into()))?;
    let (_, k) = keyframe_in(s, p, Scope::Keeps)?;
    let text = kept_text(k);
    let total_lines = text.split('\n').count().max(1) as u64;
    let line = want.clamp(1, total_lines);
    Ok(json!({"line": line, "column": 1, "index": line_start(text, line), "total_lines": total_lines}))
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
