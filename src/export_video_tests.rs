//! File > Export > Export Video (#827): when the export cannot run, the status
//! line says why - the app never stays silent.

use crate::app::App;
use serde_json::json;
use std::path::PathBuf;

fn app() -> (egui::Context, App) {
    let ctx = egui::Context::default();
    let app = App::with_context(
        &ctx,
        anicraft_engine::Session::new(anicraft_engine::doc::Document::default()),
        Some(PathBuf::from("unused.png")),
    );
    (ctx, app)
}

#[test]
fn a_video_export_without_ffmpeg_says_why() {
    let (_ctx, mut app) = app();
    // Point at a program that cannot be ffmpeg, wherever the test runs.
    app.run(
        "file.export_video",
        json!({ "path": "movie.webm", "ffmpeg": "/definitely/not/ffmpeg" }),
    );
    let status = app.status.as_ref().expect("the failure reaches the status line");
    assert!(status.error);
    assert!(
        status.text.contains("ffmpeg"),
        "status says: {}",
        status.text
    );
}

#[test]
fn a_video_export_to_an_unknown_extension_says_why() {
    let (_ctx, mut app) = app();
    app.run("file.export_video", json!({ "path": "movie.avi" }));
    let status = app.status.as_ref().expect("the failure reaches the status line");
    assert!(status.error);
    assert!(
        status.text.contains(".mp4 or .webm"),
        "status says: {}",
        status.text
    );
}
