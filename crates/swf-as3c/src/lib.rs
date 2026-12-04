#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo)]

//! Building blocks for an external AS3 compiler. The caller supplies the SWC catalog and
//! linked SWF produced by the SWF exporter; this crate does not fabricate AVM2 definitions.

pub mod catalog;
pub mod stubs;
pub mod swf;

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub use catalog::{CatalogScript, LinkageEntry, catalog_xml, parse_catalog_scripts, script_path, swc_multiname};
pub use stubs::{DocumentAs3, FrameScript, LinkedSymbol, SkippedScript, extract_document_as3, symbol_source, symbol_source_with, timeline_source};
pub use swf::{SwcContents, SymbolClassEntry, inject_symbol_classes, package_swc, package_swc_with_linkage, read_symbol_classes, verify_swc, verify_symbol_classes};

const MAX_INPUT: usize = 64 * 1024 * 1024;
const MAX_OUTPUT: u64 = 64 * 1024 * 1024;
const MAX_MESSAGES: usize = 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Invalid(String),
    #[error("compiler or temporary file: {0}")]
    Io(#[from] io::Error),
    #[error("SWC packaging: {0}")]
    Zip(#[from] craft_zip::Error),
}

/// The trust boundary must be chosen by the command dispatcher, never by a remote caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Local,
    Automation,
}

/// Resolve the compiler in the same order as video export. Automation cannot select a binary.
pub fn compiler_program(origin: Origin, requested: Option<&OsStr>) -> Result<OsString, Error> {
    if let Some(path) = requested.filter(|p| !p.is_empty()) {
        if origin == Origin::Automation {
            return Err(Error::Invalid("automation cannot select a compiler executable".into()));
        }
        return Ok(path.to_owned());
    }
    Ok(std::env::var_os("ANICRAFT_AS3C").filter(|p| !p.is_empty()).unwrap_or_else(|| "mxmlc".into()))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    Info,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub file: Option<String>,
    pub line: Option<u32>,
    pub column: Option<u32>,
    pub severity: Severity,
    pub message: String,
}

/// Parse mxmlc's `file(line): col: Error: message` and `file:line:column: error: message` forms.
/// Unrecognized output is retained as an informational diagnostic.
pub fn parse_diagnostic(text: &str) -> Diagnostic {
    let lower = text.to_ascii_lowercase();
    let (prefix, severity, message) = if let Some(i) = lower.find("error:") {
        (&text[..i], Severity::Error, text[i + 6..].trim())
    } else if let Some(i) = lower.find("warning:") {
        (&text[..i], Severity::Warning, text[i + 8..].trim())
    } else {
        return Diagnostic { file: None, line: None, column: None, severity: Severity::Info, message: text.to_owned() };
    };
    let prefix = prefix.trim().trim_end_matches(':').trim();
    let (file, line, column) = if let Some((file, rest)) = prefix.rsplit_once('(') {
        if let Some((line, col)) = rest.split_once(')') {
            let file = file.trim();
            let col_num = col.trim().trim_start_matches(':').trim().trim_start_matches("col:").trim().parse().ok();
            ((!file.is_empty()).then(|| file.to_owned()), line.trim().parse().ok(), col_num)
        } else {
            (None, None, None)
        }
    } else {
        parse_colon_location(prefix)
    };
    Diagnostic { file, line, column, severity, message: message.to_owned() }
}

fn parse_colon_location(prefix: &str) -> (Option<String>, Option<u32>, Option<u32>) {
    if prefix.is_empty() {
        return (None, None, None);
    }
    if let Some((rest, last)) = prefix.rsplit_once(':')
        && let Ok(last_num) = last.trim().parse::<u32>()
    {
        if let Some((file, mid)) = rest.rsplit_once(':')
            && let Ok(line_num) = mid.trim().parse::<u32>()
        {
            let file = file.trim();
            return ((!file.is_empty()).then(|| file.to_owned()), Some(line_num), Some(last_num));
        }
        let file = rest.trim();
        return ((!file.is_empty()).then(|| file.to_owned()), Some(last_num), None);
    }
    (None, None, None)
}

/// Compiler output is returned as bytes for the engine to write via its VFS and access checks.
#[derive(Debug)]
pub struct CompileResult {
    pub success: bool,
    pub swf: Option<Vec<u8>>,
    pub diagnostics: Vec<Diagnostic>,
    pub messages_truncated: bool,
}

/// Source files use validated relative paths; generated inputs are bounded and removed on drop.
pub fn compile(
    origin: Origin,
    requested_program: Option<&OsStr>,
    swc: &[u8],
    sources: &[(PathBuf, String)],
    main: &Path,
    classpaths: &[PathBuf],
    swf_version: u8,
) -> Result<CompileResult, Error> {
    if swf_version < 10 {
        return Err(Error::Invalid("SWF version must be at least 10".into()));
    }
    // Enforce the compiler trust boundary before allocating a temp directory.
    let program = compiler_program(origin, requested_program)?;
    let mut total = swc.len();
    let mut paths = std::collections::HashSet::new();
    for (path, content) in sources {
        if !paths.insert(path) || path == Path::new("assets.swc") || path == Path::new("output.swf") {
            return Err(Error::Invalid("duplicate or reserved source path".into()));
        }
        if path.as_os_str().is_empty() || !path.components().all(|c| matches!(c, std::path::Component::Normal(_))) {
            return Err(Error::Invalid("source path must be relative and contain no traversal".into()));
        }
        total = total.checked_add(content.len()).ok_or_else(|| Error::Invalid("input size overflow".into()))?;
    }
    if total > MAX_INPUT || sources.len() > 4096 {
        return Err(Error::Invalid("compiler input exceeds the size limit".into()));
    }
    if !sources.iter().any(|(path, _)| path == main) {
        return Err(Error::Invalid("main source is missing".into()));
    }
    let dir = tempfile::Builder::new().prefix("anicraft-as3c-").tempdir()?;
    let library = dir.path().join("assets.swc");
    fs::write(&library, swc)?;
    for (path, content) in sources {
        let target = dir.path().join(path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(target, content)?;
    }
    let output = dir.path().join("output.swf");
    let mut command = Command::new(program);
    command
        .arg(format!("-library-path+={}", library.display()))
        .arg(format!("-source-path+={}", dir.path().display()))
        .arg("-target-player=11.1")
        .arg(format!("-swf-version={swf_version}"))
        .arg(format!("-output={}", output.display()));
    for path in classpaths {
        command.arg(format!("-source-path+={}", path.display()));
    }
    command.arg(dir.path().join(main)).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn()?;
    let stdout = child.stdout.take().ok_or_else(|| io::Error::other("missing stdout"))?;
    let stderr = child.stderr.take().ok_or_else(|| io::Error::other("missing stderr"))?;
    let out_thread = std::thread::spawn(move || read_bounded(stdout));
    let err_thread = std::thread::spawn(move || read_bounded(stderr));
    let status = child.wait()?;
    let (out, out_truncated) = out_thread.join().map_err(|_| io::Error::other("stdout reader failed"))??;
    let (err, err_truncated) = err_thread.join().map_err(|_| io::Error::other("stderr reader failed"))??;
    let diagnostics = out.lines().chain(err.lines()).map(parse_diagnostic).collect();
    let swf = if status.success() {
        let mut file = fs::File::open(output)?;
        let mut data = Vec::new();
        file.by_ref().take(MAX_OUTPUT + 1).read_to_end(&mut data)?;
        if data.len() as u64 > MAX_OUTPUT {
            return Err(Error::Invalid("compiler output exceeds the size limit".into()));
        }
        Some(data)
    } else {
        None
    };
    Ok(CompileResult { success: status.success(), swf, diagnostics, messages_truncated: out_truncated || err_truncated })
}

fn read_bounded(mut input: impl Read) -> io::Result<(String, bool)> {
    let mut bytes = Vec::new();
    let mut buffer = [0; 8192];
    let mut truncated = false;
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        let keep = n.min(MAX_MESSAGES.saturating_sub(bytes.len()));
        bytes.extend_from_slice(&buffer[..keep]);
        truncated |= keep < n;
    }
    Ok((String::from_utf8_lossy(&bytes).into_owned(), truncated))
}

pub(crate) fn valid_class(class: &str) -> bool {
    !class.is_empty()
        && class.len() <= 256
        && class.split('.').all(|part| {
            let mut chars = part.chars();
            chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
                && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use anicraft_doc::actions::{Action, FrameRef, Language, SourceScript, Target};
    use anicraft_doc::{Document, FrameScript as DocFrameScript, Keyframe, Layer, LayerId, LayerKind, Linkage, Scene, Symbol, SymbolId, SymbolKind, Timeline};
    use std::sync::Arc;

    /// Minimal valid uncompressed SWF (FWS) with 1 frame (`ShowFrame` + `End`).
    fn minimal_swf(version: u8, compressed: bool) -> Vec<u8> {
        let mut body = Vec::new();
        // RECT: 1 byte (nbits = 0 -> 5 bits = 0, padded to 1 byte)
        body.push(0x00);
        // FrameRate: 24.0 (0x1800 in 8.8 LE -> [0x00, 0x18])
        body.extend_from_slice(&[0x00, 0x18]);
        // FrameCount: 1
        body.extend_from_slice(&1u16.to_le_bytes());
        // ShowFrame (tag 1, len 0 -> 0x0040 LE)
        body.extend_from_slice(&(1u16 << 6).to_le_bytes());
        // End (tag 0, len 0)
        body.extend_from_slice(&[0x00, 0x00]);

        let file_len = (8 + body.len()) as u32;
        let mut out = Vec::new();
        out.extend_from_slice(if compressed { b"CWS" } else { b"FWS" });
        out.push(version);
        out.extend_from_slice(&file_len.to_le_bytes());
        if compressed {
            out.extend_from_slice(&miniz_oxide::deflate::compress_to_vec_zlib(&body, 6));
        } else {
            out.extend_from_slice(&body);
        }
        out
    }

    #[test]
    fn catalog_xml_well_formed_with_versions_and_linkage() {
        let entries = vec![
            LinkageEntry::new("com.example.Hero"),
            LinkageEntry::with_base("ui.PlayButton", "flash.display.SimpleButton"),
            LinkageEntry::new("TopLevelBadge"),
        ];
        let xml = catalog_xml(&entries).expect("catalog");
        let parsed = craft_xml::parse(&xml).expect("valid XML");
        assert_eq!(parsed.local(), "swc");
        assert!(parsed.child(craft_xml::Local("versions")).is_some());
        let scripts = parse_catalog_scripts(&xml).expect("parse scripts");
        assert_eq!(scripts.len(), 3);
        assert_eq!(scripts[0].name, "com/example/Hero");
        assert_eq!(scripts[0].defs, vec!["com.example:Hero"]);
        assert_eq!(scripts[0].inherits, vec!["flash.display:MovieClip"]);
        assert_eq!(scripts[1].name, "ui/PlayButton");
        assert_eq!(scripts[1].defs, vec!["ui:PlayButton"]);
        assert_eq!(scripts[1].inherits, vec!["flash.display:SimpleButton"]);
        assert_eq!(scripts[2].name, "TopLevelBadge");
        assert_eq!(scripts[2].defs, vec!["TopLevelBadge"]);

        // Rejects duplicate or invalid class names.
        assert!(catalog_xml(&[LinkageEntry::new("a.B"), LinkageEntry::new("a.B")]).is_err());
        assert!(catalog_xml(&[LinkageEntry::new("bad..Class")]).is_err());
        assert!(catalog_xml(&[LinkageEntry::with_base("a.B", "1bad")]).is_err());
    }

    #[test]
    fn symbol_class_injection_and_swc_verification_round_trip() {
        let linkage = vec![LinkageEntry::new("com.example.Hero"), LinkageEntry::with_base("ui.Panel", "com.base.PanelBase")];
        let symbol_classes = vec![SymbolClassEntry::new(0, "MainTimeline"), SymbolClassEntry::new(1, "com.example.Hero"), SymbolClassEntry::new(2, "ui.Panel")];

        for compressed in [false, true] {
            let swf = minimal_swf(10, compressed);
            let swc = package_swc_with_linkage(&swf, &linkage, &symbol_classes).expect("swc");
            let contents = verify_swc(&swc, &linkage, &symbol_classes).expect("verify swc");
            assert_eq!(contents.catalog_scripts.len(), 2);
            assert_eq!(contents.symbol_classes, symbol_classes);

            // Inspect ZIP entries directly via craft_zip::Archive.
            let mut archive = craft_zip::Archive::open(&swc, craft_zip::Limits { max_entries: 16, max_total_bytes: 1024 * 1024 }).expect("zip");
            let names: Vec<String> = archive.names().map(|n| n.into_owned()).collect();
            assert_eq!(names, vec!["catalog.xml", "library.swf"]);
            let lib = archive.read("library.swf", 1024 * 1024).expect("library.swf").expect("present");
            assert_eq!(lib.starts_with(b"CWS"), compressed);
            assert_eq!(lib.starts_with(b"FWS"), !compressed);
        }

        // Injecting onto an already-linked SWF preserves disjoint entries and updates matching ones.
        let swf = minimal_swf(10, false);
        let first = inject_symbol_classes(&swf, &[SymbolClassEntry::new(1, "OldHero"), SymbolClassEntry::new(2, "KeepMe")]).expect("inject 1");
        let second = inject_symbol_classes(&first, &[SymbolClassEntry::new(1, "NewHero"), SymbolClassEntry::new(3, "Added")]).expect("inject 2");
        let read_back = read_symbol_classes(&second).expect("read");
        assert_eq!(read_back, vec![SymbolClassEntry::new(2, "KeepMe"), SymbolClassEntry::new(1, "NewHero"), SymbolClassEntry::new(3, "Added")]);

        // Mismatched expectations fail loudly.
        let bad_swc = package_swc_with_linkage(&minimal_swf(10, false), &linkage, &[SymbolClassEntry::new(1, "com.example.Hero")]).expect("swc");
        assert!(verify_swc(&bad_swc, &linkage, &symbol_classes).is_err());
        assert!(inject_symbol_classes(&minimal_swf(8, false), &symbol_classes).is_err());
    }

    #[test]
    fn document_extraction_and_stub_generation() {
        let mut doc = Document { document_class: "app.GameDocument".into(), ..Document::default() };
        // Scene 1: 10 frames with an AS3 script on frame 0 and Actions on frame 4.
        let mut kf0 = Keyframe::new(0, 4);
        kf0.script = Some(DocFrameScript::Source(Arc::new(SourceScript::new(Language::ActionScript3, "stop();"))));
        let mut kf4 = Keyframe::new(4, 6);
        kf4.script = Some(DocFrameScript::Actions(vec![
            Action::Trace { message: "hello \"world\"".into() },
            Action::GotoAndPlay { target: Target::new("hero"), frame: FrameRef::Number(2), scene: None },
        ]));
        let mut layer1 = Layer::new(LayerId(1), "Actions");
        layer1.keyframes = vec![Arc::new(kf0), Arc::new(kf4)];
        // Second layer also has a script on frame 0 (must merge rather than overwrite in addFrameScript).
        let mut kf0_b = Keyframe::new(0, 10);
        kf0_b.script = Some(DocFrameScript::Source(Arc::new(SourceScript::new(Language::ActionScript3, "var ready:Boolean = true;"))));
        let mut layer2 = Layer::new(LayerId(2), "Vars");
        layer2.keyframes = vec![Arc::new(kf0_b)];
        // Guide layer scripts are authoring-only and ignored; AS1/2 scripts are recorded as skipped.
        let mut guide_kf = Keyframe::new(0, 1);
        guide_kf.script = Some(DocFrameScript::Source(Arc::new(SourceScript::new(Language::ActionScript3, "ignored();"))));
        let mut guide = Layer::new(LayerId(3), "Guide");
        guide.kind = LayerKind::Guide;
        guide.keyframes = vec![Arc::new(guide_kf)];
        let mut as1_kf = Keyframe::new(1, 1);
        as1_kf.script = Some(DocFrameScript::Source(Arc::new(SourceScript::new(Language::ActionScript1or2, "stop();"))));
        let mut as1_layer = Layer::new(LayerId(4), "Legacy");
        as1_layer.keyframes = vec![Arc::new(as1_kf)];
        Arc::make_mut(&mut doc.scenes[0]).timeline = Timeline {
            layers: vec![Arc::new(layer1), Arc::new(layer2), Arc::new(guide), Arc::new(as1_layer)],
        };

        // Scene 2 starts at frame 10; script on scene frame 2 becomes movie frame 12.
        let mut s2_kf = Keyframe::new(2, 3);
        s2_kf.script = Some(DocFrameScript::Actions(vec![Action::Stop { target: Target::this() }]));
        let mut s2_layer = Layer::new(LayerId(5), "L");
        s2_layer.keyframes = vec![Arc::new(s2_kf)];
        let mut scene2 = Scene::new("Scene 2");
        scene2.timeline = Timeline { layers: vec![Arc::new(s2_layer)] };
        doc.scenes.push(Arc::new(scene2));

        // Linked symbols in library (one with frame script, one with custom base, one unlinked).
        let mut sym_kf = Keyframe::new(0, 1);
        sym_kf.script = Some(DocFrameScript::Source(Arc::new(SourceScript::new(Language::ActionScript3, "stop();"))));
        let mut sym_layer = Layer::new(LayerId(6), "SymL");
        sym_layer.keyframes = vec![Arc::new(sym_kf)];
        doc.library.push(Arc::new(Symbol {
            id: SymbolId(10),
            name: "Hero".into(),
            kind: SymbolKind::MovieClip,
            linkage: Some(Linkage { class: "game.Hero".into(), base: String::new() }),
            scale_grid_kept: None,
            scale_grid: None,
            timeline: Timeline { layers: vec![Arc::new(sym_layer)] },
        }));
        doc.library.push(Arc::new(Symbol {
            id: SymbolId(11),
            name: "StartBtn".into(),
            kind: SymbolKind::Button,
            linkage: Some(Linkage { class: "StartButton".into(), base: "flash.display.SimpleButton".into() }),
            scale_grid_kept: None,
            scale_grid: None,
            timeline: Timeline::default(),
        }));
        doc.library.push(Arc::new(Symbol {
            id: SymbolId(12),
            name: "Unlinked".into(),
            kind: SymbolKind::Graphic,
            linkage: None,
            scale_grid_kept: None,
            scale_grid: None,
            timeline: Timeline::default(),
        }));

        let meta = extract_document_as3(&doc).expect("extract");
        assert_eq!(meta.document_class.as_deref(), Some("app.GameDocument"));
        assert_eq!(meta.symbols.len(), 2);
        assert_eq!(meta.skipped_scripts.len(), 1);
        assert!(meta.skipped_scripts[0].reason.contains("ActionScript 1.0"));

        let files = meta.source_files().expect("stubs");
        assert_eq!(files.len(), 3);
        assert_eq!(files[0].0, Path::new("MainTimeline.as"));
        let main = &files[0].1;
        assert!(main.contains("import app.GameDocument;"));
        assert!(main.contains("public class MainTimeline extends GameDocument"));
        // Merged frame 0 has only one addFrameScript(0, frame0) call containing both scripts.
        assert_eq!(main.matches("addFrameScript(0,").count(), 1);
        assert!(main.contains("stop();\nvar ready:Boolean = true;"));
        // Frame 4 converts 0-based FrameRef::Number(2) to 1-based AS3 gotoAndPlay(3).
        assert!(main.contains("addFrameScript(4, frame1);"));
        assert!(main.contains("trace(\"hello \\\"world\\\"\");"));
        assert!(main.contains("hero.gotoAndPlay(3);"));
        // Scene 2 frame 2 -> movie frame 12.
        assert!(main.contains("addFrameScript(12, frame2);"));
        assert!(!main.contains("ignored();"));

        assert_eq!(files[1].0, Path::new("game/Hero.as"));
        assert!(files[1].1.contains("package game {"));
        assert!(files[1].1.contains("public class Hero extends MovieClip"));
        assert!(files[1].1.contains("addFrameScript(0, frame0);"));

        assert_eq!(files[2].0, Path::new("StartButton.as"));
        assert!(files[2].1.starts_with("package {\n"));
        assert!(files[2].1.contains("import flash.display.SimpleButton;"));
        assert!(files[2].1.contains("public class StartButton extends SimpleButton"));
    }

    #[test]
    fn diagnostic_locations_and_automation_boundary() {
        // mxmlc Windows/AIR format with col:
        let d = parse_diagnostic("C:\\work\\Main.as(12): col: 4 Error: bad expression");
        assert_eq!(d.file.as_deref(), Some("C:\\work\\Main.as"));
        assert_eq!(d.line, Some(12));
        assert_eq!(d.column, Some(4));
        assert_eq!(d.severity, Severity::Error);
        assert_eq!(d.message, "bad expression");

        // mxmlc format with col without "col:" label
        let d = parse_diagnostic("/tmp/Main.as(3): 7: Warning: deprecated method");
        assert_eq!(d.file.as_deref(), Some("/tmp/Main.as"));
        assert_eq!(d.line, Some(3));
        assert_eq!(d.column, Some(7));
        assert_eq!(d.severity, Severity::Warning);

        // mxmlc format without column
        let d = parse_diagnostic("src/Hero.as(42): Error: unknown identifier");
        assert_eq!(d.file.as_deref(), Some("src/Hero.as"));
        assert_eq!(d.line, Some(42));
        assert_eq!(d.column, None);
        assert_eq!(d.severity, Severity::Error);

        // Royale / GCC colon format (with and without column)
        let d = parse_diagnostic("C:\\work\\Main.as:12:4: Warning: unused variable");
        assert_eq!(d.file.as_deref(), Some("C:\\work\\Main.as"));
        assert_eq!((d.line, d.column), (Some(12), Some(4)));
        assert_eq!(d.severity, Severity::Warning);

        let d = parse_diagnostic("src/Main.as:19: Error: syntax error");
        assert_eq!(d.file.as_deref(), Some("src/Main.as"));
        assert_eq!((d.line, d.column), (Some(19), None));
        assert_eq!(d.severity, Severity::Error);

        // Top-level compiler error & plain info line
        let d = parse_diagnostic("command line: Error: unable to open 'assets.swc'");
        assert_eq!((d.file.as_deref(), d.line, d.column), (None, None, None));
        assert_eq!(d.severity, Severity::Error);
        assert_eq!(d.message, "unable to open 'assets.swc'");

        let d = parse_diagnostic("Loading configuration: air-config.xml");
        assert_eq!(d.severity, Severity::Info);

        // Trust boundary: serve / mcp (Origin::Automation) cannot override compiler binary.
        assert!(compiler_program(Origin::Automation, Some(OsStr::new("/tmp/compiler"))).is_err());
        assert!(compiler_program(Origin::Automation, None).is_ok());
        assert!(compiler_program(Origin::Local, Some(OsStr::new("/tmp/compiler"))).is_ok());
    }

    #[test]
    fn stubs_and_path_validation() {
        let source = timeline_source(Some("app.Document"), &[FrameScript { frame: 0, source: "stop();".into() }]).expect("timeline");
        assert!(source.contains("extends Document"));
        assert!(source.contains("addFrameScript(0, frame0)"));
        assert!(source.contains("stop();"));
        assert_eq!(symbol_source("assets.Hero").expect("symbol").0, Path::new("assets/Hero.as"));
        assert!(symbol_source("../escape").is_err());
        assert!(timeline_source(Some("MainTimeline"), &[]).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn mock_compiler_receives_files_and_temporary_directory_is_removed() {
        use std::os::unix::fs::PermissionsExt;
        let fixture = tempfile::tempdir().expect("fixture");
        let compiler = fixture.path().join("mock compiler");
        fs::write(
            &compiler,
            r##"#!/bin/sh
for arg in "$@"; do
 case "$arg" in
  -library-path+=*) lib=${arg#-library-path+=} ;;
  -output=*) out=${arg#-output=} ;;
  *.as) main=$arg ;;
 esac
done
[ -f "$lib" ] && [ -f "$main" ] || exit 2
printf '%s\n' "$main(3): 7: Warning: example" >&2
printf 'FWSmock' > "$out"
"##,
        )
        .expect("script");
        fs::set_permissions(&compiler, fs::Permissions::from_mode(0o700)).expect("permissions");

        let linkage = vec![LinkageEntry::new("assets.Hero")];
        let symbols = vec![SymbolClassEntry::new(0, "MainTimeline"), SymbolClassEntry::new(1, "assets.Hero")];
        let swc = package_swc_with_linkage(&minimal_swf(10, false), &linkage, &symbols).expect("swc");
        verify_swc(&swc, &linkage, &symbols).expect("valid swc");

        let source = timeline_source(None, &[FrameScript { frame: 0, source: "stop();".into() }]).expect("source");
        let result = compile(Origin::Local, Some(compiler.as_os_str()), &swc, &[(PathBuf::from("MainTimeline.as"), source.clone())], Path::new("MainTimeline.as"), &[], 10).expect("compile");
        assert!(result.success);
        assert_eq!(result.swf.as_deref(), Some(b"FWSmock".as_slice()));
        assert_eq!(result.diagnostics[0].severity, Severity::Warning);
        let source_path = PathBuf::from(result.diagnostics[0].file.as_ref().expect("diagnostic path"));
        assert!(!source_path.exists());
        assert!(!source_path.parent().expect("parent").exists());

        // Automation boundary must refuse explicit compiler override without leaking temp files.
        assert!(compile(Origin::Automation, Some(compiler.as_os_str()), &swc, &[(PathBuf::from("MainTimeline.as"), source)], Path::new("MainTimeline.as"), &[], 10).is_err());

        // Failing compiler invocation also cleans up its temporary build directory.
        let failing = fixture.path().join("fail-mxmlc");
        fs::write(
            &failing,
            r##"#!/bin/sh
for arg in "$@"; do
 case "$arg" in
  *.as) main=$arg ;;
 esac
done
printf '%s\n' "$main(1): col: 2 Error: compile failed" >&2
exit 1
"##,
        )
        .expect("failing script");
        fs::set_permissions(&failing, fs::Permissions::from_mode(0o700)).expect("permissions");
        let fail_res = compile(Origin::Local, Some(failing.as_os_str()), &swc, &[(PathBuf::from("MainTimeline.as"), "bad".into())], Path::new("MainTimeline.as"), &[], 10).expect("fail compile");
        assert!(!fail_res.success);
        assert!(fail_res.swf.is_none());
        assert_eq!(fail_res.diagnostics[0].severity, Severity::Error);
        let failed_source_path = PathBuf::from(fail_res.diagnostics[0].file.as_ref().expect("failed path"));
        assert!(!failed_source_path.exists());
        assert!(!failed_source_path.parent().expect("parent").exists());
    }
}
