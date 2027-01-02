//! Where a desktop copy keeps its settings folder (ADR 0094): portable `data/` beside the marker,
//! or the user's profile folder. Shared by the shell (`platform::config_dir`) and the CLI
//! (`anicraft_cli::control::settings_dir`).

use std::path::{Path, PathBuf};

#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(not(target_arch = "wasm32"))]
static WRITE_PROBE_SEQ: AtomicU64 = AtomicU64::new(0);

/// The file that makes a copy of AniCraft portable (ADR 0094).
pub const PORTABLE_MARKER: &str = "anicraft-portable";
/// The folder beside the marker where a portable copy keeps its settings.
pub const PORTABLE_DATA: &str = "data";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Mac,
    Windows,
    Linux,
    Web,
    Other,
}

impl Os {
    pub const CURRENT: Os = if cfg!(target_os = "macos") {
        Os::Mac
    } else if cfg!(target_os = "windows") {
        Os::Windows
    } else if cfg!(target_arch = "wasm32") {
        Os::Web
    } else if cfg!(any(target_os = "linux", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd", target_os = "dragonfly")) {
        Os::Linux
    } else {
        Os::Other
    };
}

/// Absolute on this system, or `/…` (a Linux path, so the Linux rules are tested on any OS).
fn unix_absolute(p: &Path) -> bool {
    p.is_absolute() || p.has_root()
}

/// The folder holding the portable marker for a program at `exe`, if this copy is portable (ADR
/// 0094). Pure, so each layout is tested with made-up paths.
pub fn portable_root_for(os: Os, exe: &Path, appimage: Option<&Path>, is_file: &dyn Fn(&Path) -> bool) -> Option<PathBuf> {
    if os == Os::Web {
        return None;
    }
    let mut candidates: Vec<&Path> = Vec::new();
    match appimage.filter(|a| unix_absolute(a) && matches!(os, Os::Linux | Os::Other)) {
        Some(a) => candidates.extend(a.parent()),
        None => {
            let dir = exe.parent()?;
            let bundle = (os == Os::Mac && dir.ends_with("Contents/MacOS")).then(|| dir.parent().and_then(Path::parent)).flatten();
            match bundle.filter(|b| b.extension().is_some_and(|e| e.eq_ignore_ascii_case("app"))) {
                Some(app) => candidates.extend(app.parent()),
                None => {
                    candidates.push(dir);
                    if dir.file_name().is_some_and(|n| n == "bin") {
                        candidates.extend(dir.parent());
                    }
                }
            }
        }
    }
    candidates.into_iter().find(|d| is_file(&d.join(PORTABLE_MARKER))).map(Path::to_path_buf)
}

/// Where this copy keeps its data, given a marker folder (`root`, from [`portable_root_for`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Placement {
    /// The portable data folder when it can be written.
    pub portable: Option<PathBuf>,
    /// A portable copy whose data folder can't be written: the folder and why.
    pub unwritable: Option<(PathBuf, String)>,
}

/// The placement for `root`, given whether its `data` folder can be written.
pub fn placement_for(root: Option<&Path>, can_write: &dyn Fn(&Path) -> Result<(), String>) -> Placement {
    let Some(data) = root.map(|r| r.join(PORTABLE_DATA)) else { return Placement::default() };
    match can_write(&data) {
        Ok(()) => Placement { portable: Some(data), unwritable: None },
        Err(e) => Placement { portable: None, unwritable: Some((data, e)) },
    }
}

/// The user's settings folder on `os`, from `env`. A portable data folder (`portable`) wins.
pub fn config_dir_for(os: Os, portable: Option<&Path>, env: &dyn Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    if let Some(p) = portable {
        return Some(p.to_path_buf());
    }
    match os {
        Os::Windows => env("APPDATA").map(|p| p.join("AniCraft")),
        Os::Mac => env("HOME").map(|p| p.join("Library").join("Application Support").join("AniCraft")),
        Os::Web => None,
        Os::Linux | Os::Other => env("XDG_CONFIG_HOME").or_else(|| env("HOME").map(|h| h.join(".config"))).map(|p| p.join("anicraft")),
    }
}

/// Settings folder for a binary at `exe`: portable `data` when the marker is found and writable,
/// else the profile folder.
pub fn settings_dir_for(
    os: Os,
    exe: &Path,
    appimage: Option<&Path>,
    env: &dyn Fn(&str) -> Option<PathBuf>,
    is_file: &dyn Fn(&Path) -> bool,
    can_write: &dyn Fn(&Path) -> Result<(), String>,
) -> Option<PathBuf> {
    let root = portable_root_for(os, exe, appimage, is_file);
    let placement = placement_for(root.as_deref(), can_write);
    config_dir_for(os, placement.portable.as_deref(), env)
}

/// `$APPIMAGE` when it is an absolute path to a file that exists (Linux AppImage).
pub fn appimage_from_env(is_file: &dyn Fn(&Path) -> bool) -> Option<PathBuf> {
    if !matches!(Os::CURRENT, Os::Linux | Os::Other) {
        return None;
    }
    std::env::var_os("APPIMAGE").filter(|v| !v.is_empty()).map(PathBuf::from).filter(|p| p.is_absolute() && is_file(p))
}

/// A fresh probe path in `dir` so concurrent portable lookups do not share one file name
/// (Windows can leave a deleted name pending while another process still has it open).
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn write_probe_path(dir: &Path) -> PathBuf {
    let seq = WRITE_PROBE_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    dir.join(format!(".anicraft-write-probe-{}-{seq}-{nanos}", std::process::id()))
}

/// Whether `dir` can be made and written to (an exclusive probe file, removed again).
#[cfg(not(target_arch = "wasm32"))]
pub fn writable(dir: &Path) -> Result<(), String> {
    writable_inner(dir, |d| write_probe_path(d))
}

/// [`writable`], with a custom probe path for each attempt (tests simulate stale files).
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn writable_inner(dir: &Path, mut next_probe: impl FnMut(&Path) -> PathBuf) -> Result<(), String> {
    use std::io::ErrorKind;
    const TRIES: usize = 16;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    for _ in 0..TRIES {
        let probe = next_probe(dir);
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&probe) {
            Ok(file) => {
                drop(file);
                let _ = std::fs::remove_file(&probe);
                return Ok(());
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Err(format!("could not create a write probe in {}", dir.display()))
}

/// This process's settings folder, using the same rule as the shell's `platform::config_dir`.
#[cfg(not(target_arch = "wasm32"))]
pub fn settings_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let appimage = appimage_from_env(&|p| p.is_file());
    settings_dir_for(Os::CURRENT, &exe, appimage.as_deref(), &env, &|p| p.is_file(), &writable)
}

#[cfg(test)]
mod tests;
