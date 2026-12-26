// File › Import › Import Image Sequence through the window: the menu's command (only the
// picked file) reads on another thread and then imports in one undo step.

use crate::app::App;
use crate::sequence_import;
use egui::{Pos2, Rect, vec2};
use serde_json::json;
use std::path::PathBuf;

fn frames(ctx: &egui::Context, app: &mut App, n: usize) {
    for _ in 0..n {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 940.0))), ..Default::default() };
        ctx.run_ui(input, |ui| app.frame(ui)).textures_delta.clear();
    }
}

#[test]
fn a_picked_picture_brings_its_sequence_in_behind_a_progress_window() {
    let ctx = egui::Context::default();
    let mut app = App::with_context(&ctx, anicraft_engine::Session::new(anicraft_engine::doc::sample::demo()), Some(PathBuf::from("unused.png")));
    frames(&ctx, &mut app, 3);
    let dir = std::env::temp_dir().join(format!("anicraft-sequence-ui-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let png = anicraft_engine::doc::Bitmap::from_rgba(anicraft_engine::doc::BitmapId(1), "p", 4, 4, vec![128; 64]).unwrap();
    for n in 1..=3 {
        std::fs::write(dir.join(format!("s{n}.png")), png.png.as_slice()).unwrap();
    }
    let layers = app.s.timeline().layers.len();
    crate::start::open(&mut app);
    app.perform_here("file.import_image_sequence", json!({"path": dir.join("s2.png").display().to_string()}));
    assert!(app.sequence_import.is_some() && app.modal_open(), "the progress window is up");
    assert_eq!(app.s.timeline().layers.len(), layers, "nothing changes while it reads");
    let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while app.sequence_import.is_some() && std::time::Instant::now() < end {
        frames(&ctx, &mut app, 1);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(app.s.timeline().layers.len(), layers + 1);
    assert!(app.start.is_none(), "the document is shown, not the start screen");
    app.perform_here("edit.undo", json!({}));
    assert_eq!(app.s.timeline().layers.len(), layers);
    crate::start::open(&mut app);
    // Cancel wins, also when every picture was already read.
    app.perform_here("file.import_image_sequence", json!({"path": dir.join("s2.png").display().to_string()}));
    std::thread::sleep(std::time::Duration::from_secs(2));
    sequence_import::cancel(&mut app);
    frames(&ctx, &mut app, 2);
    assert!(app.sequence_import.is_none());
    assert_eq!(app.s.timeline().layers.len(), layers);
    assert!(!app.s.can_undo());
    assert!(app.start.is_some(), "nothing came in: the start screen stays");
    let _ = std::fs::remove_dir_all(&dir);
}
