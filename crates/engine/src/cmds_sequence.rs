//! Importing a numbered image sequence as frames (P-037): the pictures of a run become bitmaps
//! on a new layer, one keyframe each from the playhead.
//!
//! As for video, the slow part ([`prepare`]) does not touch the document, so the editor runs
//! it on another thread with progress and Cancel and hands the result to the command.

use crate::cmds_file::{MAX_IMPORT_BYTES, is_image};
use crate::editing::Opened;
use crate::params::*;
use crate::publish::Control;
use crate::video::{EMBED_BUDGET, MAX_EMBED_FRAMES, MAX_STEP};
use crate::{CommandSpec, EngineError, MAX_FRAME, Result, Session};
use anicraft_doc::{Bitmap, BitmapId, ElementId, LayerId};
use anicraft_geom::Affine;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const ID: &str = "file.import_image_sequence";

/// Most folder entries looked at to find a run; a fuller folder is refused.
const MAX_LISTED: usize = 200_000;

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: ID,
        label: "Import Image Sequence…",
        menu: "File/Import",
        shortcut: None,
        params: "{path? (any one picture of a numbered sequence, such as walk0007.png: the files beside it with the same name and extension and other numbers come with it, in number order) or paths? (the pictures themselves, taken in natural number order), step? (one picture every 1–60 document frames; default 1)} → {layer, frames, step, from, width, height, missing, truncated, note}. PNG, JPEG, BMP, WebP or GIF pictures (first frame only) become bitmaps on a new layer from the playhead, one keyframe each, each at its own size in the middle of the stage. Numbers missing from a run are counted (missing), not filled; at most 2000 pictures and 1 GB of decoded pixels are taken, and the rest is left out (truncated)",
        mutates: true,
        run: import_image_sequence,
    }]
}

/// One import, as asked for. Equal requests give equal results,
/// which is how the editor hands the command a result it prepared on another thread.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    /// The pictures, in order; none while `picked` waits for [`find`].
    pub files: Vec<PathBuf>,
    /// The picture whose run is still to be found in its folder.
    picked: Option<PathBuf>,
    /// The layer's and the Library folder's name.
    pub name: String,
    pub step: u32,
    /// Most pictures taken: the cap, and the timeline's room from the playhead.
    pub max_frames: u32,
    /// Numbers of the run that have no file.
    pub missing: u64,
    /// Most decoded pixels taken, in bytes.
    pub budget: u64,
    /// The params, the playhead, the document and the timeline it was asked for: a result
    /// read on another thread goes there or nowhere.
    asked: Value,
    frame: u32,
    origin: u64,
    /// The layers of the scene it was asked in. Scenes have no id of their own, and their
    /// index is taken over by another scene when one is deleted; layer ids are the scene's.
    scene: Vec<LayerId>,
    opened: Vec<(Opened, Option<(LayerId, ElementId)>)>,
}

/// The layers of the open scene's timeline.
fn scene_layers(s: &Session) -> Vec<LayerId> {
    s.doc.scenes.get(s.scene).map_or_else(Vec::new, |sc| sc.timeline.layers.iter().map(|l| l.id).collect())
}

/// What is open for editing above the scene.
fn opened(s: &Session) -> Vec<(Opened, Option<(LayerId, ElementId)>)> {
    s.editing.iter().map(|l| (l.open, l.instance)).collect()
}

/// The slow part of an import, done: ready to go into a document.
pub struct Prepared {
    pub request: Request,
    /// The pictures (ids not yet given).
    pub bitmaps: Vec<Bitmap>,
}

/// A file name as a sequence sees it: what comes before the number, and the number without its
/// leading zeros (empty when the name doesn't end in one).
struct Numbered {
    prefix: String,
    number: Option<String>,
}

fn numbered(path: &Path) -> Numbered {
    let stem = path.file_stem().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let prefix = stem.trim_end_matches(|c: char| c.is_ascii_digit()).to_string();
    let digits = stem.get(prefix.len()..).unwrap_or("");
    let number = (!digits.is_empty()).then(|| digits.trim_start_matches('0').to_string());
    Numbered { prefix, number }
}

/// Natural order: by name, then by the number's value ("2" before "10", however padded).
fn order(path: &Path) -> (PathBuf, String, usize, String, PathBuf) {
    let n = numbered(path);
    let number = n.number.unwrap_or_default();
    (path.parent().map(Path::to_path_buf).unwrap_or_default(), n.prefix, number.len(), number, path.to_path_buf())
}

fn extension(path: &Path) -> String {
    path.extension().map_or_else(String::new, |e| e.to_string_lossy().to_ascii_lowercase())
}

fn not_a_picture(path: &Path) -> EngineError {
    EngineError::Param(format!("{}: an image sequence is made of PNG, JPEG, BMP, WebP or GIF pictures", path.display()))
}

/// The run `picked` belongs to, in order, and how many of its numbers have no file.
pub(crate) fn run_of(picked: &Path, limit: usize, job: Option<&Control>) -> Result<(Vec<PathBuf>, u64)> {
    if !is_image(picked) {
        return Err(not_a_picture(picked));
    }
    if !crate::vfs::is_file(picked) {
        return Err(EngineError::Param(format!("{} is not a file", picked.display())));
    }
    let want = numbered(picked);
    if want.number.is_none() {
        return Err(EngineError::Param(format!("{} has no number before its extension: a sequence is pictures such as walk0001.png and walk0002.png", picked.display())));
    }
    let folder = picked.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let ext = extension(picked);
    let listed = crate::vfs::list_all(folder, limit.saturating_add(1)).map_err(|e| {
        EngineError::Param(format!("{}: the folder could not be read in full ({e}), so the sequence may be incomplete: give the pictures as 'paths'", folder.display()))
    })?;
    if listed.len() > limit {
        return Err(EngineError::Param(format!("{} holds more than {limit} files, too many to be sure of finding the whole sequence: give the pictures as 'paths'", folder.display())));
    }
    let mut files: Vec<PathBuf> = Vec::new();
    for f in listed {
        if job.is_some_and(Control::cancelled) {
            return Err(EngineError::Cancelled);
        }
        let n = numbered(&f);
        if n.number.is_some() && n.prefix == want.prefix && extension(&f) == ext && crate::vfs::is_file(&f) {
            files.push(f);
        }
    }
    files.sort_by_cached_key(|f| order(f));
    if files.len() < 2 {
        return Err(EngineError::Param(format!(
            "{} is the only picture of its sequence: a sequence needs files in one folder with the same name and different numbers before the extension, such as walk0001.png and walk0002.png",
            picked.display()
        )));
    }
    let mut numbers: Vec<u64> = Vec::with_capacity(files.len());
    for f in &files {
        // No digits left: the number was all zeros.
        let digits = numbered(f).number.unwrap_or_default();
        let value = if digits.is_empty() { Ok(0) } else { digits.parse() };
        numbers.push(value.map_err(|_| EngineError::Param(format!("{}: its number is too large for a picture of a sequence", f.display())))?);
    }
    let missing = numbers.windows(2).fold(0u64, |sum, w| match w {
        [a, b] => sum.saturating_add(b.saturating_sub(*a).saturating_sub(1)),
        _ => sum,
    });
    Ok((files, missing))
}

fn layer_room(s: &Session) -> Result<()> {
    if s.timeline().layers.len() + 1 > 1000 {
        return Err(EngineError::State("too many layers (limit 1000)".into()));
    }
    Ok(())
}

/// The import the params ask for, checked: the run is found, no picture is read.
pub fn request(s: &Session, p: &Value) -> Result<Request> {
    find(ask(s, p)?, s.job.as_deref())
}

/// The slow half of [`request`]: lists the folder of the picked picture and finds its run there.
/// The document is not involved, so the editor does it on the thread that reads the pictures.
pub fn find(mut req: Request, job: Option<&Control>) -> Result<Request> {
    if let Some(picked) = req.picked.take() {
        (req.files, req.missing) = run_of(&picked, MAX_LISTED, job)?;
    }
    Ok(req)
}

/// The quick half of [`request`]: the params and the timeline are checked, no file is looked at.
pub fn ask(s: &Session, p: &Value) -> Result<Request> {
    // The editor reads the pictures before the command runs: refused here, before that.
    if let Some(spec) = crate::find_command(ID) {
        s.group_allows(&spec)?;
    }
    let step = opt_u32(p, "step")?.unwrap_or(1);
    if !(1..=MAX_STEP).contains(&step) {
        return Err(EngineError::Param(format!("param 'step' must be between 1 and {MAX_STEP}")));
    }
    let (files, picked) = match (opt_str(p, "path")?, p.get("paths").filter(|v| !v.is_null())) {
        (Some(path), None) => (Vec::new(), Some(PathBuf::from(path))),
        (None, Some(list)) => {
            let bad = || EngineError::Param("param 'paths' must be a list of picture files".into());
            let list = list.as_array().filter(|a| !a.is_empty()).ok_or_else(bad)?;
            let mut files = list.iter().map(|v| v.as_str().map(PathBuf::from).ok_or_else(bad)).collect::<Result<Vec<_>>>()?;
            if let Some(f) = files.iter().find(|f| !is_image(f)) {
                return Err(not_a_picture(f));
            }
            files.sort_by_cached_key(|f| order(f));
            (files, None)
        }
        _ => return Err(EngineError::Param("give 'path' (one picture of a sequence) or 'paths' (the pictures), one of the two".into())),
    };
    // `MAX_FRAME` is the last frame, not one past it.
    let room = (MAX_FRAME + 1).saturating_sub(s.frame) / step;
    if room == 0 {
        return Err(EngineError::State("the playhead is at the end of the timeline: there is no room for a sequence".into()));
    }
    layer_room(s)?;
    // Every picture of a run has the name of the one picked, up to the number.
    let first = picked.as_deref().or(files.first().map(PathBuf::as_path)).unwrap_or(Path::new(""));
    let name: String = numbered(first).prefix.trim_end_matches([' ', '_', '-', '.', '(']).trim().chars().take(96).collect();
    let name = if name.is_empty() { "Sequence".into() } else { name };
    Ok(Request { files, picked, name, step, max_frames: room.min(MAX_EMBED_FRAMES), missing: 0, budget: EMBED_BUDGET, asked: p.clone(), frame: s.frame, origin: s.origin, scene: scene_layers(s), opened: opened(s) })
}

/// One picture, checked from its header before it is decoded. `None`: it does not fit in what
/// is left of the memory budget.
fn picture(path: &Path, left: u64) -> Result<Option<(Bitmap, u64)>> {
    let failed = |why: &dyn std::fmt::Display| EngineError::Format(format!("{}: {why}", path.display()));
    let too_large = || EngineError::Format(format!("{} is too large to import", path.display()));
    if crate::vfs::len(path).map_err(|e| failed(&e))? > MAX_IMPORT_BYTES {
        return Err(too_large());
    }
    let bytes = crate::vfs::read_bounded(path, MAX_IMPORT_BYTES).map_err(|e| failed(&e))?;
    if bytes.len() as u64 > MAX_IMPORT_BYTES {
        return Err(too_large());
    }
    let (w, h) = craft_image_codecs::probe_size(&bytes).map_err(|_| failed(&"a damaged or unsupported image"))?;
    let decoded = u64::from(w).saturating_mul(u64::from(h)).saturating_mul(4);
    if decoded > left {
        return Ok(None);
    }
    let name: String = path.file_name().map_or_else(|| "image".into(), |n| n.to_string_lossy().chars().take(128).collect());
    let bitmap = Bitmap::from_image_stored(BitmapId(0), name, bytes).map_err(|e| failed(&e))?;
    Ok(Some((bitmap, decoded)))
}

/// Reads and decodes the pictures. `job` counts them and cancels. The document is not involved.
pub fn prepare(req: &Request, job: Option<&Control>) -> Result<Prepared> {
    let count = req.files.len().min(req.max_frames as usize);
    if let Some(j) = job {
        j.begin(count as u64);
    }
    let mut bitmaps = Vec::with_capacity(count);
    let mut left = req.budget;
    for path in req.files.iter().take(count) {
        if job.is_some_and(Control::cancelled) {
            return Err(EngineError::Cancelled);
        }
        let Some((bitmap, used)) = picture(path, left)? else {
            if bitmaps.is_empty() {
                return Err(EngineError::Format(format!("{} is too large to import", path.display())));
            }
            break;
        };
        left -= used;
        bitmaps.push(bitmap);
        crate::publish::tick(job, 1)?;
    }
    Ok(Prepared { request: req.clone(), bitmaps })
}

fn import_image_sequence(s: &mut Session, p: &Value) -> Result<Value> {
    let prepared = match s.staged_sequence.take() {
        // Read on another thread: used as it is, or refused. Never read again here.
        Some(x) => {
            land(s, &x.request, p)?;
            x
        }
        None => {
            let req = request(s, p)?;
            prepare(&req, s.job.as_deref())?
        }
    };
    apply(s, prepared)
}

/// Whether pictures read earlier still have their place; the playhead goes back to the frame
/// the import started at.
fn land(s: &mut Session, req: &Request, p: &Value) -> Result<()> {
    let gone = if s.origin != req.origin {
        Some("another document was opened while the pictures were being read: import them again")
    } else if !scene_layers(s).iter().any(|id| req.scene.contains(id)) || opened(s) != req.opened {
        Some("another timeline was opened while the pictures were being read: import them again")
    } else if *p != req.asked {
        Some("the pictures that were read are for another import: import them again")
    } else {
        None
    };
    if let Some(why) = gone {
        return Err(EngineError::State(why.into()));
    }
    layer_room(s)?;
    s.frame = req.frame;
    Ok(())
}

/// Puts a prepared sequence in the document.
fn apply(s: &mut Session, prepared: Prepared) -> Result<Value> {
    let Prepared { request: req, bitmaps } = prepared;
    let (at, stage) = (s.frame, s.doc.stage);
    let frames = bitmaps.len();
    let left_out = req.files.len().saturating_sub(frames);
    let (width, height) = bitmaps.first().map_or((0, 0), |b| (b.width, b.height));
    // The Library keeps the pictures together in a folder.
    let folder = s.doc.ensure_folder_path(&s.doc.unique_name(None, &req.name));
    let layer = crate::cmds_video::place_pictures(s, &req.name, folder, bitmaps, req.step, |b| {
        Affine::translate((stage.width as f32 - b.width as f32) * 0.5, (stage.height as f32 - b.height as f32) * 0.5)
    })?;
    let mut notes = Vec::new();
    if req.missing > 0 {
        notes.push(format!("numbers missing from the sequence: {}", req.missing));
    }
    if left_out > 0 {
        notes.push(format!("pictures left out (the limit of pictures, memory or timeline): {left_out}"));
    }
    let note = (!notes.is_empty()).then(|| notes.join("; "));
    Ok(json!({"layer": layer.0, "frames": frames, "step": req.step, "from": at, "width": width, "height": height, "missing": req.missing, "truncated": left_out > 0, "note": note}))
}
