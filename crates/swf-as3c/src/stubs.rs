//! Document metadata extraction and ActionScript 3.0 `.as` stub generation.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use anicraft_doc::actions::{Action, FrameRef, Language, Property, Seg};
use anicraft_doc::{Document, FrameScript as DocFrameScript, LayerKind, Timeline};

use crate::catalog::LinkageEntry;
use crate::{Error, MAX_INPUT, valid_class};

const MAX_SCRIPTS: usize = 4096;

/// A frame number is zero based, as required by `addFrameScript`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameScript {
    pub frame: u32,
    pub source: String,
}

/// A frame script that could not be lowered to ActionScript 3.0 source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkippedScript {
    pub location: String,
    pub reason: String,
}

/// A linked library symbol extracted from an AniCraft [`Document`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkedSymbol {
    pub class: String,
    pub base: Option<String>,
    pub scripts: Vec<FrameScript>,
}

/// ActionScript 3.0 metadata and frame scripts extracted from an AniCraft [`Document`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DocumentAs3 {
    pub document_class: Option<String>,
    pub main_scripts: Vec<FrameScript>,
    pub symbols: Vec<LinkedSymbol>,
    pub skipped_scripts: Vec<SkippedScript>,
}

impl DocumentAs3 {
    /// Extracts linkage classes, `document_class`, and AS3 frame scripts from `doc`.
    pub fn from_document(doc: &Document) -> Result<Self, Error> {
        extract_document_as3(doc)
    }

    /// Returns the catalog linkage entries for all linked symbols in the document.
    pub fn linkage_entries(&self) -> Vec<LinkageEntry> {
        self.symbols
            .iter()
            .map(|sym| match &sym.base {
                Some(base) => LinkageEntry::with_base(sym.class.clone(), base.clone()),
                None => LinkageEntry::new(sym.class.clone()),
            })
            .collect()
    }

    /// Generates `MainTimeline.as` and all linked symbol `.as` stubs as `(relative_path, source)` pairs.
    pub fn source_files(&self) -> Result<Vec<(PathBuf, String)>, Error> {
        let mut out = Vec::with_capacity(1 + self.symbols.len());
        let main_source = timeline_source(self.document_class.as_deref(), &self.main_scripts)?;
        let main_path = PathBuf::from("MainTimeline.as");
        let mut seen = HashSet::with_capacity(1 + self.symbols.len());
        seen.insert(main_path.clone());
        out.push((main_path, main_source));

        for sym in &self.symbols {
            let (path, source) = symbol_source_with(&sym.class, sym.base.as_deref(), &sym.scripts)?;
            if !seen.insert(path.clone()) {
                return Err(Error::Invalid(format!("duplicate generated AS3 source path: {}", path.display())));
            }
            out.push((path, source));
        }
        Ok(out)
    }
}

/// Extracts `document_class`, linked library symbols, and AS3 frame scripts from `doc`.
pub fn extract_document_as3(doc: &Document) -> Result<DocumentAs3, Error> {
    let doc_cls = doc.document_class.trim();
    let document_class = if doc_cls.is_empty() {
        None
    } else {
        if !valid_class(doc_cls) {
            return Err(Error::Invalid(format!("invalid Document Class name: {doc_cls}")));
        }
        if doc_cls == "MainTimeline" {
            return Err(Error::Invalid("Document Class cannot be named MainTimeline".into()));
        }
        Some(doc_cls.to_owned())
    };

    let mut skipped_scripts = Vec::new();
    let mut main_scripts = Vec::new();
    for (scene_idx, scene) in doc.scenes.iter().enumerate() {
        let base_frame = doc.scene_start(scene_idx);
        collect_timeline_scripts(&scene.timeline, base_frame, &format!("scene '{}'", scene.name), &mut main_scripts, &mut skipped_scripts);
    }

    let mut symbols = Vec::new();
    let mut seen_classes = HashSet::new();
    for sym in &doc.library {
        let Some(linkage) = &sym.linkage else { continue };
        let class = linkage.class.trim();
        if !valid_class(class) {
            return Err(Error::Invalid(format!("invalid symbol linkage class name: {class}")));
        }
        if !seen_classes.insert(class.to_owned()) {
            return Err(Error::Invalid(format!("duplicate symbol linkage class name: {class}")));
        }
        let base_trimmed = linkage.base.trim();
        let base = if base_trimmed.is_empty() {
            None
        } else {
            if !valid_class(base_trimmed) {
                return Err(Error::Invalid(format!("invalid symbol base class name: {base_trimmed}")));
            }
            Some(base_trimmed.to_owned())
        };
        let mut sym_scripts = Vec::new();
        collect_timeline_scripts(&sym.timeline, 0, &format!("symbol '{}'", sym.name), &mut sym_scripts, &mut skipped_scripts);
        symbols.push(LinkedSymbol { class: class.to_owned(), base, scripts: sym_scripts });
    }

    Ok(DocumentAs3 { document_class, main_scripts, symbols, skipped_scripts })
}

fn collect_timeline_scripts(
    tl: &Timeline,
    frame_offset: u32,
    scope_name: &str,
    out: &mut Vec<FrameScript>,
    skipped: &mut Vec<SkippedScript>,
) {
    for (idx, layer) in tl.layers.iter().enumerate() {
        if !layer.visible || matches!(layer.kind, LayerKind::Folder | LayerKind::Guide | LayerKind::Camera) || tl.hidden_by_folder(idx) {
            continue;
        }
        for kf in &layer.keyframes {
            let Some(script) = &kf.script else { continue };
            let movie_frame = frame_offset.saturating_add(kf.start);
            let location = format!("{scope_name}, layer '{}', frame {}", layer.name, kf.start + 1);
            match script {
                DocFrameScript::Source(src) => match src.language {
                    Language::ActionScript3 => {
                        out.push(FrameScript { frame: movie_frame, source: src.text.clone() });
                    }
                    Language::ActionScript1or2 | Language::Other => {
                        skipped.push(SkippedScript {
                            location,
                            reason: format!("{} scripts cannot be compiled as ActionScript 3.0", src.language.label()),
                        });
                    }
                },
                DocFrameScript::Actions(actions) => {
                    out.push(FrameScript { frame: movie_frame, source: actions_to_as3(actions) });
                }
                DocFrameScript::Plugin(plugin) => {
                    skipped.push(SkippedScript {
                        location,
                        reason: format!("plug-in frame script '{}' ({}) has no static AS3 source", plugin.id, plugin.entry),
                    });
                }
            }
        }
    }
}

fn actions_to_as3(actions: &[Action]) -> String {
    let mut lines = Vec::with_capacity(actions.len());
    for action in actions {
        let line = match action {
            Action::Stop { target } => format!("{}stop();", target_call_prefix(target)),
            Action::Play { target } => format!("{}play();", target_call_prefix(target)),
            Action::GotoAndPlay { target, frame, scene } => {
                format!("{}gotoAndPlay({});", target_call_prefix(target), format_frame_args(frame, scene.as_deref()))
            }
            Action::GotoAndStop { target, frame, scene } => {
                format!("{}gotoAndStop({});", target_call_prefix(target), format_frame_args(frame, scene.as_deref()))
            }
            Action::NextFrame { target } => format!("{}nextFrame();", target_call_prefix(target)),
            Action::PrevFrame { target } => format!("{}prevFrame();", target_call_prefix(target)),
            Action::NextScene => "nextScene();".to_owned(),
            Action::PrevScene => "prevScene();".to_owned(),
            Action::Trace { message } => format!("trace({});", as3_string_literal(message)),
            Action::SetProperty { target, property, value } => {
                let prefix = target_prop_prefix(target);
                let (prop, rhs) = match property {
                    Property::X => ("x", format_number(*value)),
                    Property::Y => ("y", format_number(*value)),
                    Property::Alpha => ("alpha", format_number(*value)),
                    Property::Visible => ("visible", if *value == 0.0 { "false".into() } else { "true".into() }),
                    Property::Rotation => ("rotation", format_number(*value)),
                    Property::ScaleX => ("scaleX", format_number(*value)),
                    Property::ScaleY => ("scaleY", format_number(*value)),
                };
                format!("{prefix}{prop} = {rhs};")
            }
        };
        lines.push(line);
    }
    lines.join("\n")
}

fn target_call_prefix(target: &anicraft_doc::actions::Target) -> String {
    if target.is_this() {
        return String::new();
    }
    let Ok(segs) = target.segments() else {
        return String::new();
    };
    if segs.is_empty() {
        return String::new();
    }
    let expr = target_expr(&segs, true);
    format!("{expr}.")
}

fn target_prop_prefix(target: &anicraft_doc::actions::Target) -> String {
    if target.is_this() {
        return "this.".to_owned();
    }
    let Ok(segs) = target.segments() else {
        return "this.".to_owned();
    };
    if segs.is_empty() {
        return "this.".to_owned();
    }
    let expr = target_expr(&segs, false);
    format!("{expr}.")
}

fn target_expr(segs: &[Seg<'_>], movieclip_cast_if_display_obj: bool) -> String {
    let mut parts = Vec::with_capacity(segs.len());
    for (i, seg) in segs.iter().enumerate() {
        let s = match seg {
            Seg::Root => "root",
            Seg::Parent => "parent",
            Seg::Child(name) => name,
        };
        if i == 0 && movieclip_cast_if_display_obj && segs.len() == 1 && matches!(seg, Seg::Root | Seg::Parent) {
            parts.push(format!("MovieClip({s})"));
        } else {
            parts.push((*s).to_owned());
        }
    }
    parts.join(".")
}

fn format_frame_args(frame: &FrameRef, scene: Option<&str>) -> String {
    let f = match frame {
        FrameRef::Number(n) => u64::from(*n).saturating_add(1).to_string(),
        FrameRef::Label(label) => as3_string_literal(label),
    };
    match scene {
        Some(s) => format!("{f}, {}", as3_string_literal(s)),
        None => f,
    }
}

fn format_number(v: f64) -> String {
    if v.is_finite() { format!("{v}") } else { "0".to_owned() }
}

fn as3_string_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Emit an AS3 timeline class which extends the user's Document Class, if supplied.
/// The document class must itself extend `flash.display.MovieClip`.
pub fn timeline_source(document_class: Option<&str>, scripts: &[FrameScript]) -> Result<String, Error> {
    let base = document_class.map(str::trim).filter(|s| !s.is_empty()).unwrap_or("flash.display.MovieClip");
    if !valid_class(base) {
        return Err(Error::Invalid("invalid Document Class name".into()));
    }
    if base == "MainTimeline" {
        return Err(Error::Invalid("Document Class cannot be named MainTimeline".into()));
    }
    emit_timeline_class("", "MainTimeline", base, scripts)
}

/// Generate a class declaration for a linked timeline symbol extending `flash.display.MovieClip`.
pub fn symbol_source(class: &str) -> Result<(PathBuf, String), Error> {
    symbol_source_with(class, None, &[])
}

/// Generate a class declaration for a linked timeline symbol with an optional base class and frame scripts.
pub fn symbol_source_with(class: &str, base: Option<&str>, scripts: &[FrameScript]) -> Result<(PathBuf, String), Error> {
    if !valid_class(class) {
        return Err(Error::Invalid("invalid symbol class name".into()));
    }
    let base = match base.map(str::trim).filter(|s| !s.is_empty()) {
        Some(b) => {
            if !valid_class(b) {
                return Err(Error::Invalid("invalid symbol base class name".into()));
            }
            b
        }
        None => "flash.display.MovieClip",
    };
    let (package, name) = class.rsplit_once('.').unwrap_or(("", class));
    let path = PathBuf::from(format!("{}.as", class.replace('.', "/")));
    let source = emit_timeline_class(package, name, base, scripts)?;
    Ok((path, source))
}

fn emit_timeline_class(package: &str, name: &str, base: &str, scripts: &[FrameScript]) -> Result<String, Error> {
    if scripts.len() > MAX_SCRIPTS || scripts.iter().try_fold(0usize, |n, s| n.checked_add(s.source.len())).is_none_or(|n| n > MAX_INPUT) {
        return Err(Error::Invalid("frame scripts exceed the size limit".into()));
    }
    // Group scripts by 0-based frame so multiple layers on one frame do not overwrite each other in addFrameScript.
    let mut grouped: BTreeMap<u32, Vec<&str>> = BTreeMap::new();
    for script in scripts {
        grouped.entry(script.frame).or_default().push(script.source.as_str());
    }

    let base_short = base.rsplit('.').next().unwrap_or(base);
    let needs_qualified_base = base_short == name && base.contains('.');
    let mut out = if package.is_empty() {
        String::from("package {\n")
    } else {
        format!("package {package} {{\n")
    };
    if !needs_qualified_base && base.contains('.') {
        out.push_str(&format!("  import {base};\n"));
    }
    let extends = if needs_qualified_base { base } else { base_short };
    out.push_str(&format!("  public class {name} extends {extends} {{\n"));
    out.push_str(&format!("    public function {name}() {{\n      super();\n"));
    for (i, (&frame, _)) in grouped.iter().enumerate() {
        out.push_str(&format!("      addFrameScript({frame}, frame{i});\n"));
    }
    out.push_str("    }\n");
    for (i, (_, bodies)) in grouped.iter().enumerate() {
        out.push_str(&format!("    private function frame{i}():void {{\n"));
        for body in bodies {
            if !body.is_empty() {
                out.push_str(body);
                if !body.ends_with('\n') {
                    out.push('\n');
                }
            }
        }
        out.push_str("    }\n");
    }
    out.push_str("  }\n}\n");
    Ok(out)
}
