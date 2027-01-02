//! Real files of any Flash version, from a folder on this computer: `ANICRAFT_FLA_OLDER` names
//! it (nothing in it is ever committed; without it this test passes and does nothing). Every
//! timeline of every file must decode whole, and no keyframe may lose its actions. Prints what each file kept and left out.
//!
//!   ANICRAFT_FLA_OLDER=<folder> cargo test -p anicraft-fla --test older_files -- --nocapture

#[test]
fn every_timeline_of_the_local_files_decodes() {
    let Some(dir) = std::env::var_os("ANICRAFT_FLA_OLDER") else { return };
    let mut failed = Vec::new();
    let mut paths: Vec<_> = std::fs::read_dir(dir).expect("the folder opens").flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "fla")).collect();
    paths.sort();
    assert!(!paths.is_empty(), "no .fla in the folder");
    for path in paths {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let data = std::fs::read(&path).expect("the file reads");
        if !anicraft_fla::is_legacy(&data) {
            continue;
        }
        match anicraft_fla::import(&data) {
            Ok((doc, report)) => {
                println!("{name}: {}x{} {} fps, {} scenes\n  kept {:?}\n  left out {:?} {:?}", doc.stage.width, doc.stage.height, doc.stage.fps, doc.scenes.len(), report.kept, report.skipped, report.names);
                if report.skipped.keys().any(|k| k.contains("didn't decode") || k.contains("frame actions") || k.contains("not found") || k.contains("stream")) {
                    failed.push(name);
                }
            }
            Err(e) => failed.push(format!("{name}: {e}")),
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}
