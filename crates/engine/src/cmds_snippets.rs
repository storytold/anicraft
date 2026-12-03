//! The Code Snippets library's commands (#732): list the tree, insert a snippet into the current
//! frame script as one undo step, and add, change, delete, import and export snippets of the
//! user's own. The built-ins are in [`crate::snippets`] and are read-only.

use crate::cmds_actions::{Scope, keyframe_in};
use crate::params::*;
use crate::snippets::{self, PLACEHOLDER, SnippetLibrary, UserSnippet};
use crate::{CommandSpec, EngineError, Result, Session, vfs};
use anicraft_doc::actions::FrameScript;
use serde_json::{Value, json};
use std::path::Path;

pub fn specs() -> Vec<CommandSpec> {
    let c = |id, label, menu, params, mutates, run| CommandSpec { id, label, menu, shortcut: None, params, mutates, run };
    vec![
        c("snippets.list", "Code Snippets", "Window", "{language? (actionscript3; default: every language)} → {languages: [{key, name, topics: [{name, snippets: [{id, name, description, language, topic, code, needs_instance, builtin}]}]}], yours}: every snippet built in and yours, grouped by language and topic; the app opens the Code Snippets window", false, list),
        c("snippets.insert", "Insert Snippet", "", "{snippet (a built-in's key or name, or one of yours), instance? (the instance name for a snippet that names one: letters, digits, _ or $, not starting with a digit), at? (character index in the frame script, where the caret is; default: the end), symbol?, layer?, frame?} inserts the snippet's code into the keyframe's script at the caret, on lines of its own, as one undo step → {snippet, name, layer, keyframe, at (the caret after the code), runs, problems}", true, insert),
        c("snippets.save", "Save Snippet", "", "{name, code, from? (a snippet of yours to replace, perhaps renamed), description?, topic? (default “My snippets”), language? (actionscript3)} saves a snippet of yours (replacing yours of that name), with needs_instance read from the code: true when it holds {{instance}}. Built-in snippets are read-only", false, save),
        c("snippets.delete", "Delete Snippet", "", "{name} deletes a snippet of yours; built-in snippets are read-only and can't be deleted", false, delete),
        c("snippets.export", "Export Snippets", "", "{path, names? (default: all yours)} writes your snippets to a snippet file (JSON)", false, export),
        c("snippets.import", "Import Snippets", "", "{path} adds the snippets in a snippet file to yours (a name you have already gets a number)", false, import),
    ]
}

fn list(s: &mut Session, p: &Value) -> Result<Value> {
    let only = opt_str(p, "language")?;
    if let Some(key) = only
        && !snippets::is_language(key)
    {
        return Err(EngineError::Param("param 'language' must be actionscript3".into()));
    }
    let groups: Vec<Value> = snippets::tree(&s.snippets)
        .into_iter()
        .filter(|g| only.is_none_or(|k| g.key == k))
        .map(|g| {
            let topics: Vec<Value> = g.topics.into_iter().map(|t| json!({"name": t.name, "snippets": t.snippets.iter().map(|e| e.json()).collect::<Vec<_>>()})).collect();
            json!({"key": g.key, "name": g.name, "topics": topics})
        })
        .collect();
    Ok(json!({"languages": groups, "yours": s.snippets.user().len()}))
}

fn insert(s: &mut Session, p: &Value) -> Result<Value> {
    let name = str_req(p, "snippet")?;
    let entry = s.snippets.entry(name).ok_or_else(|| EngineError::State(format!("no snippet named “{name}” (snippets.list lists them)")))?;
    let instance = opt_str(p, "instance")?.map(str::trim).filter(|n| !n.is_empty());
    let code = if entry.needs_instance {
        let instance = instance.ok_or_else(|| EngineError::Param(format!("“{}” needs an instance name: pass 'instance' (letters, digits, _ or $, not starting with a digit)", entry.name)))?;
        if !anicraft_doc::actions::valid_instance_name(instance) {
            return Err(EngineError::Param(format!("“{instance}” can't be an instance name: use letters, digits, _ or $ (no spaces), not starting with a digit")));
        }
        entry.code.replace(PLACEHOLDER, instance)
    } else {
        entry.code.clone()
    };
    // The keyframe's script as it is, and where in it the caret is.
    let (current, keyframe) = {
        let (_, k) = keyframe_in(s, p, Scope::Keeps)?;
        let current = match &k.script {
            None => String::new(),
            Some(FrameScript::Source(src)) => src.text.clone(),
            Some(_) => return Err(EngineError::State("this keyframe runs an action list or a plug-in entry: switch it to code in Properties › Frame actions first".into())),
        };
        (current, k.start)
    };
    let at = opt_u64(p, "at")?.map_or_else(|| current.chars().count(), |n| usize::try_from(n).unwrap_or(usize::MAX));
    let (text, caret) = snippets::insert_at(&current, &code, at);
    if text.len() > anicraft_doc::actions::MAX_SOURCE_BYTES {
        return Err(EngineError::Param(format!("a script is at most {} KiB", anicraft_doc::actions::MAX_SOURCE_BYTES / 1024)));
    }
    let mut set = json!({"text": text});
    for key in ["symbol", "layer", "frame", "language"] {
        if let Some(v) = p.get(key) {
            set[key] = v.clone();
        }
    }
    let status = s.execute_nested("script.set", &set)?;
    let mut out = json!({"snippet": entry.id, "name": entry.name, "instance": instance, "keyframe": keyframe, "at": caret});
    if let (Some(o), Some(st)) = (out.as_object_mut(), status.as_object()) {
        o.extend(st.clone());
    }
    Ok(out)
}

fn save(s: &mut Session, p: &Value) -> Result<Value> {
    let code = str_req(p, "code")?;
    if code.trim().is_empty() {
        return Err(EngineError::Param("a snippet needs some code".into()));
    }
    if code.len() > snippets::MAX_CODE_BYTES {
        return Err(EngineError::Param(format!("snippet code is at most {} KiB", snippets::MAX_CODE_BYTES / 1024)));
    }
    let language = match opt_str(p, "language")? {
        None => snippets::DEFAULT_LANGUAGE.to_string(),
        Some(key) if snippets::is_language(key) => key.to_string(),
        Some(_) => return Err(EngineError::Param("param 'language' must be actionscript3".into())),
    };
    let snippet = UserSnippet {
        name: str_req(p, "name")?.to_string(),
        description: opt_str(p, "description")?.unwrap_or("").to_string(),
        language,
        topic: opt_str(p, "topic")?.unwrap_or(snippets::DEFAULT_TOPIC).to_string(),
        code: code.to_string(),
        needs_instance: code.contains(PLACEHOLDER),
    };
    let (name, replaced) = s.snippets.save(snippet, opt_str(p, "from")?)?;
    Ok(json!({"name": name, "replaced": replaced, "yours": s.snippets.user().len()}))
}

fn delete(s: &mut Session, p: &Value) -> Result<Value> {
    let gone = s.snippets.delete(str_req(p, "name")?)?;
    Ok(json!({"deleted": gone.name, "yours": s.snippets.user().len()}))
}

fn export(s: &mut Session, p: &Value) -> Result<Value> {
    let path = Path::new(str_req(p, "path")?);
    let chosen: Vec<UserSnippet> = match p.get("names") {
        None | Some(Value::Null) => s.snippets.user().to_vec(),
        Some(Value::Array(names)) => names
            .iter()
            .take(snippets::MAX_USER_SNIPPETS * 2)
            .map(|n| {
                let n = n.as_str().ok_or_else(|| EngineError::Param("param 'names' must be a list of snippet names".into()))?;
                s.snippets.find(n).cloned().ok_or_else(|| EngineError::Param(format!("you have no snippet named '{n}'")))
            })
            .collect::<Result<_>>()?,
        Some(_) => return Err(EngineError::Param("param 'names' must be a list of snippet names".into())),
    };
    if chosen.is_empty() {
        return Err(EngineError::State("there are no snippets of your own to export yet (save one first)".into()));
    }
    let text = SnippetLibrary::file_json(&chosen);
    vfs::write(path, text.as_bytes())?;
    Ok(json!({"path": path.display().to_string(), "snippets": chosen.len()}))
}

fn import(s: &mut Session, p: &Value) -> Result<Value> {
    let path = Path::new(str_req(p, "path")?);
    let len = vfs::len(path)?;
    if len > snippets::MAX_FILE_BYTES {
        return Err(EngineError::Format(format!("{} is larger than a snippet file can be ({} KiB at most)", path.display(), snippets::MAX_FILE_BYTES / 1024)));
    }
    let text = vfs::read_to_string(path)?;
    let snippets = SnippetLibrary::parse_file(&text)?;
    if snippets.is_empty() {
        return Err(EngineError::Format(format!("{} holds no snippets", path.display())));
    }
    let mut imported = Vec::with_capacity(snippets.len());
    for snippet in snippets {
        imported.push(s.snippets.add_unique(snippet)?);
    }
    Ok(json!({"path": path.display().to_string(), "imported": imported, "yours": s.snippets.user().len()}))
}
