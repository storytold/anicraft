use super::*;

fn files(list: &[&str]) -> impl Fn(&Path) -> bool + use<> {
    let set: Vec<PathBuf> = list.iter().map(PathBuf::from).collect();
    move |p: &Path| set.iter().any(|f| f == p)
}

#[test]
fn a_marker_beside_the_program_makes_each_layout_portable() {
    let none = files(&[]);
    let zip = files(&["D:/Tools/AniCraft/anicraft-portable"]);
    assert_eq!(portable_root_for(Os::Windows, Path::new("D:/Tools/AniCraft/anicraft.exe"), None, &zip), Some(PathBuf::from("D:/Tools/AniCraft")));
    assert_eq!(portable_root_for(Os::Windows, Path::new("D:/Tools/AniCraft/anicraft.exe"), None, &none), None);
    let tar = files(&["/home/a b/anicraft-0.1.0-linux-x86_64/anicraft-portable"]);
    assert_eq!(
        portable_root_for(Os::Linux, Path::new("/home/a b/anicraft-0.1.0-linux-x86_64/bin/anicraft"), None, &tar),
        Some(PathBuf::from("/home/a b/anicraft-0.1.0-linux-x86_64"))
    );
    assert_eq!(portable_root_for(Os::Linux, Path::new("/usr/bin/anicraft"), None, &tar), None);
    let mac = files(&["/Volumes/Stick/anicraft-portable"]);
    assert_eq!(
        portable_root_for(Os::Mac, Path::new("/Volumes/Stick/AniCraft.app/Contents/MacOS/anicraft"), None, &mac),
        Some(PathBuf::from("/Volumes/Stick"))
    );
    let inside = files(&["/Volumes/Stick/AniCraft.app/Contents/MacOS/anicraft-portable"]);
    assert_eq!(portable_root_for(Os::Mac, Path::new("/Volumes/Stick/AniCraft.app/Contents/MacOS/anicraft"), None, &inside), None);
    let img = files(&["/home/ana/Apps/anicraft-portable", "/tmp/.mount_AniCrXYZ/usr/bin/anicraft-portable"]);
    let exe = Path::new("/tmp/.mount_AniCrXYZ/usr/bin/anicraft");
    assert_eq!(portable_root_for(Os::Linux, exe, Some(Path::new("/home/ana/Apps/AniCraft.AppImage")), &img), Some(PathBuf::from("/home/ana/Apps")));
    assert_eq!(portable_root_for(Os::Linux, exe, Some(Path::new("/elsewhere/AniCraft.AppImage")), &img), None);
    assert_eq!(portable_root_for(Os::Web, Path::new("/x/anicraft"), None, &files(&["/x/anicraft-portable"])), None);
}

#[test]
fn settings_dir_uses_portable_data_or_the_profile_folder() {
    let env = |k: &str| match k {
        "APPDATA" => Some(PathBuf::from("C:/Users/ana/AppData/Roaming")),
        "HOME" => Some(PathBuf::from("/home/ana")),
        _ => None,
    };
    let always_write = |_: &Path| Ok(());
    let never_write = |_: &Path| Err("read-only".into());

    // Installed Windows: no marker → profile.
    let exe = Path::new("C:/Program Files/AniCraft/anicraft.exe");
    assert_eq!(
        settings_dir_for(Os::Windows, exe, None, &env, &files(&[]), &always_write),
        Some(PathBuf::from("C:/Users/ana/AppData/Roaming/AniCraft"))
    );

    // Portable Windows zip: marker beside exe → data/.
    let zip = files(&["D:/Tools/AniCraft/anicraft-portable"]);
    let portable_exe = Path::new("D:/Tools/AniCraft/anicraft.exe");
    assert_eq!(settings_dir_for(Os::Windows, portable_exe, None, &env, &zip, &always_write), Some(PathBuf::from("D:/Tools/AniCraft/data")));

    // Linux tar.gz above bin/.
    let tar = files(&["/opt/anicraft-1/anicraft-portable"]);
    assert_eq!(
        settings_dir_for(Os::Linux, Path::new("/opt/anicraft-1/bin/anicraft-cli"), None, &env, &tar, &always_write),
        Some(PathBuf::from("/opt/anicraft-1/data"))
    );

    // macOS beside .app.
    let mac = files(&["/Volumes/USB/anicraft-portable"]);
    assert_eq!(
        settings_dir_for(Os::Mac, Path::new("/Volumes/USB/AniCraft.app/Contents/MacOS/anicraft"), None, &env, &mac, &always_write),
        Some(PathBuf::from("/Volumes/USB/data"))
    );

    // AppImage folder.
    let img = files(&["/home/ana/Apps/anicraft-portable"]);
    let mount_exe = Path::new("/tmp/.mount/foo/usr/bin/anicraft-cli");
    assert_eq!(
        settings_dir_for(Os::Linux, mount_exe, Some(Path::new("/home/ana/Apps/AniCraft.AppImage")), &env, &img, &always_write),
        Some(PathBuf::from("/home/ana/Apps/data"))
    );

    // Unwritable portable data falls back to profile.
    let ro_zip = files(&["E:/stick/anicraft-portable"]);
    assert_eq!(
        settings_dir_for(Os::Windows, Path::new("E:/stick/anicraft.exe"), None, &env, &ro_zip, &never_write),
        Some(PathBuf::from("C:/Users/ana/AppData/Roaming/AniCraft"))
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn write_probes_in_the_same_folder_use_distinct_paths() {
    let dir = std::env::temp_dir().join(format!("anicraft-write-probe-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let first = super::write_probe_path(&dir);
    let second = super::write_probe_path(&dir);
    assert_ne!(first, second);
    writable(&dir).unwrap();
    writable(&dir).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn writable_retries_when_a_stale_probe_file_blocks_the_first_name() {
    let dir = std::env::temp_dir().join(format!("anicraft-writable-retry-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let stale = dir.join(".anicraft-stale-probe");
    std::fs::OpenOptions::new().write(true).create_new(true).open(&stale).unwrap();
    let mut picks = 0usize;
    let ok = super::writable_inner(&dir, |d| {
        picks += 1;
        if picks == 1 { stale.clone() } else { d.join(format!(".anicraft-write-ok-{picks}")) }
    });
    assert!(ok.is_ok(), "{ok:?}");
    assert!(picks >= 2, "expected a retry after AlreadyExists, got {picks} picks");
    let _ = std::fs::remove_file(&stale);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn writable_succeeds_when_an_old_probe_file_is_left_in_the_folder() {
    let dir = std::env::temp_dir().join(format!("anicraft-writable-stale-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let leftover = super::write_probe_path(&dir);
    std::fs::OpenOptions::new().write(true).create_new(true).open(&leftover).unwrap();
    writable(&dir).unwrap();
    assert!(leftover.exists(), "writable must not delete unrelated probe files");
    let _ = std::fs::remove_file(&leftover);
    let _ = std::fs::remove_dir_all(&dir);
}
