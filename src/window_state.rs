//! Main window place, size and chrome state remembered between sessions (#862).

use egui::{Pos2, Rect, Vec2, ViewportInfo};

use crate::app::App;
use crate::platform;
use crate::platform::Os;
use crate::prefs::Prefs;

/// winit's maximized flag (macOS: egui does not refresh `ViewportInfo.maximized` after init).
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeChrome {
    pub maximized: bool,
}

/// One connected display in physical pixels (same space as winit monitor geometry).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MonitorLayout {
    rect_px: Rect,
    scale_factor: f32,
}

impl MonitorLayout {
    fn rect_points(self) -> Rect {
        let s = self.scale_factor;
        Rect::from_min_size(Pos2::new(self.rect_px.min.x / s, self.rect_px.min.y / s), self.rect_px.size() / s)
    }
}

/// What to do with a remembered launch position once monitors are known (egui-winit rules).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum LaunchPositionFix {
    Unchanged,
    Move([f32; 2]),
    /// Drop the saved corner and let the window manager place the window.
    Drop,
}

/// Decides whether a saved native-logical position is still on a connected monitor (testable).
pub(crate) fn launch_position_fix(
    os: Os,
    saved_pos_native: [f32; 2],
    inner_size_native: [f32; 2],
    window_scale: f32,
    monitors: &[MonitorLayout],
) -> LaunchPositionFix {
    if monitors.is_empty() || !saved_pos_native[0].is_finite() || !saved_pos_native[1].is_finite() {
        return LaunchPositionFix::Drop;
    }
    let pos_native = Pos2::new(saved_pos_native[0], saved_pos_native[1]);
    let size_native = Vec2::new(inner_size_native[0], inner_size_native[1]);
    match os {
        Os::Windows => {
            let scale = points_scale(window_scale);
            let before_px = Pos2::new(pos_native.x * scale, pos_native.y * scale);
            let mut pos_px = before_px;
            clamp_pos_to_monitors_native(size_native, monitors, &mut pos_px);
            if (before_px.x - pos_px.x).abs() < 0.5 && (before_px.y - pos_px.y).abs() < 0.5 {
                LaunchPositionFix::Unchanged
            } else {
                let p = Pos2::new(pos_px.x / scale, pos_px.y / scale);
                LaunchPositionFix::Move([p.x, p.y])
            }
        }
        Os::Mac | Os::Linux | Os::Other => {
            let on_screen = monitors.iter().any(|m| m.rect_points().contains(pos_native));
            if on_screen { LaunchPositionFix::Unchanged } else { LaunchPositionFix::Drop }
        }
        Os::Web => LaunchPositionFix::Unchanged,
    }
}

/// Mirrors `egui_winit::window_settings::clamp_pos_to_monitors` at interface zoom 1 (startup).
fn clamp_pos_to_monitors_native(window_size_native: Vec2, monitors: &[MonitorLayout], position_px: &mut Pos2) {
    let Some(active) = find_active_monitor_native(window_size_native, position_px, monitors) else {
        return;
    };
    let window_size_px =
        window_size_native * active.scale_factor + if cfg!(target_os = "windows") { Vec2::new(0.0, 32.0 * active.scale_factor) } else { Vec2::ZERO };
    let monitor_rect = active.rect_px;
    let max_pos = monitor_rect.min + (monitor_rect.size() - window_size_px).max(Vec2::ZERO);
    *position_px = position_px.clamp(monitor_rect.min, max_pos);
}

fn find_active_monitor_native(window_size_native: Vec2, position_px: &Pos2, monitors: &[MonitorLayout]) -> Option<MonitorLayout> {
    let mut active = *monitors.first()?;
    let mut best_overlap = 0.0_f32;
    for monitor in monitors {
        let window_size_px = window_size_native * monitor.scale_factor;
        let window_rect = Rect::from_min_size(*position_px, window_size_px);
        let overlap = window_rect.intersect(monitor.rect_px).area();
        if best_overlap < overlap {
            active = *monitor;
            best_overlap = overlap;
        }
    }
    Some(active)
}

/// Default inner size when nothing is remembered (`main.rs` used this before #862).
pub const DEFAULT_INNER: [f32; 2] = [1600.0, 940.0];
pub const MIN_INNER: [f32; 2] = [960.0, 600.0];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Snapshot {
    pos: Option<[f32; 2]>,
    size: [f32; 2],
    maximized: bool,
    fullscreen: bool,
}

fn points_scale(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0.0 { scale } else { 1.0 }
}

/// Viewport rectangles are in egui points (`physical / (zoom × native_ppp)`); prefs use values for `ViewportBuilder` at startup zoom 1 (`create_winit_window_attributes` multiplies by zoom again).
fn native_logical_from_viewport_points([x, y]: [f32; 2], zoom: f32) -> [f32; 2] {
    let z = points_scale(zoom);
    [x * z, y * z]
}

fn rect_size(rect: Rect, zoom: f32) -> [f32; 2] {
    let [w, h] = native_logical_from_viewport_points([rect.width(), rect.height()], zoom);
    [w.round(), h.round()]
}

fn rect_origin(rect: Rect, zoom: f32) -> [f32; 2] {
    let [x, y] = native_logical_from_viewport_points([rect.min.x, rect.min.y], zoom);
    [x.round(), y.round()]
}

/// Position and size to validate once winit reports connected monitors (not in screenshot runs).
#[cfg(not(target_arch = "wasm32"))]
pub fn launch_geometry_from_prefs(prefs: &Prefs, shot_mode: bool) -> Option<([f32; 2], [f32; 2])> {
    if shot_mode || !platform::window_positions() {
        return None;
    }
    let pos = prefs.main_window_pos?;
    let size = prefs.main_window_size.unwrap_or(DEFAULT_INNER);
    Some((pos, size))
}

/// Builds the root viewport from saved preferences (defaults when nothing usable is stored).
pub fn viewport_from_prefs(prefs: &Prefs, title: impl Into<String>) -> egui::ViewportBuilder {
    let size = prefs.main_window_size.unwrap_or(DEFAULT_INNER);
    let mut b = egui::ViewportBuilder::default().with_title(title.into()).with_inner_size(size).with_min_inner_size(MIN_INNER);
    if let Some(pos) = prefs.main_window_pos
        && platform::window_positions()
        && let Some(at) = platform::usable_position(pos, None)
    {
        b = b.with_position(at);
    }
    if prefs.main_window_fullscreen {
        b = b.with_fullscreen(true);
    } else if prefs.main_window_maximized {
        b = b.with_maximized(true);
    }
    b
}

/// Reads the main window from viewport info. `None` when minimized or the size is unknown.
///
/// While maximized or fullscreen, `normal_pos` and `normal_size` are kept as the remembered
/// normal window geometry (not the chrome-expanded rectangle).
///
/// `screen_rect` is the fallback content size when `inner_rect` is missing (Wayland).
/// It must be the batch `RawInput::screen_rect` from before `begin_pass` (same ppp as the viewport rects).
pub fn snapshot_from_viewport(
    vp: &ViewportInfo,
    screen_rect: Option<Rect>,
    keep_pos: bool,
    normal_pos: Option<[f32; 2]>,
    normal_size: Option<[f32; 2]>,
    measurement_zoom: f32,
    native_maximized: Option<bool>,
) -> Option<Snapshot> {
    if vp.minimized == Some(true) {
        return None;
    }
    let zoom = points_scale(measurement_zoom);
    let maximized = viewport_maximized(vp, native_maximized);
    let fullscreen = vp.fullscreen.unwrap_or(false);
    if maximized || fullscreen {
        return Some(Snapshot { pos: normal_pos, size: normal_size.unwrap_or(DEFAULT_INNER), maximized, fullscreen });
    }
    let size = if let Some(inner) = vp.inner_rect {
        if inner.width() <= 0.0 || inner.height() <= 0.0 {
            return None;
        }
        rect_size(inner, zoom)
    } else {
        let screen = screen_rect?;
        if screen.width() <= 0.0 || screen.height() <= 0.0 {
            return None;
        }
        rect_size(screen, zoom)
    };
    // `screen_rect` is window-local with min (0, 0); never treat it as a monitor-space corner.
    let pos = if keep_pos { vp.outer_rect.map(|r| rect_origin(r, zoom)).or(normal_pos) } else { normal_pos };
    Some(Snapshot { pos, size, maximized: false, fullscreen: false })
}

fn viewport_maximized(vp: &ViewportInfo, native_maximized: Option<bool>) -> bool {
    if let Some(native) = native_maximized {
        return native;
    }
    let from_viewport = vp.maximized.unwrap_or(false);
    #[cfg(target_os = "macos")]
    {
        if !from_viewport && macos_window_fills_monitor(vp) {
            // Native zoom when egui never refreshed `maximized` (fork deadlock avoidance).
            return true;
        }
    }
    from_viewport
}

#[cfg(target_os = "macos")]
fn macos_window_fills_monitor(vp: &ViewportInfo) -> bool {
    let Some(inner) = vp.inner_rect else {
        return false;
    };
    let Some(mon) = vp.monitor_size.filter(|m| m.x > 1.0 && m.y > 1.0) else {
        return false;
    };
    inner.width() >= mon.x - 2.0 && inner.height() >= mon.y - 2.0
}

fn monitor_layout(min_x: f32, min_y: f32, width: f32, height: f32, scale_factor: f32) -> MonitorLayout {
    MonitorLayout { rect_px: Rect::from_min_size(Pos2::new(min_x, min_y), Vec2::new(width, height)), scale_factor }
}

/// Each connected display and the window scale factor, for launch-time position clamping.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn monitor_layouts(frame: &eframe::Frame) -> Option<(Vec<MonitorLayout>, f32)> {
    let window = frame.winit_window()?;
    let monitors: Vec<MonitorLayout> = window
        .available_monitors()
        .map(|m| {
            let p = m.position();
            let s = m.size();
            monitor_layout(p.x as f32, p.y as f32, s.width as f32, s.height as f32, m.scale_factor() as f32)
        })
        .collect();
    Some((monitors, window.scale_factor() as f32))
}

/// After the native window exists: clamp a remembered corner to connected monitors (egui-winit).
#[cfg(not(target_arch = "wasm32"))]
pub fn apply_launch_position_fix(app: &mut App, ctx: &egui::Context, monitors: &[MonitorLayout], window_scale: f32) {
    let Some((saved_pos, inner_size)) = app.main_window_launch_geometry.take() else {
        return;
    };
    let fix = launch_position_fix(platform::OS, saved_pos, inner_size, window_scale, monitors);
    let interface_zoom = points_scale(ctx.zoom_factor());
    match fix {
        LaunchPositionFix::Unchanged => {}
        LaunchPositionFix::Move(native_pos) => {
            // `ViewportCommand::OuterPosition` is in egui points (`egui-winit` multiplies by pixels_per_point).
            let cmd = Pos2::new(native_pos[0] / interface_zoom, native_pos[1] / interface_zoom);
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(cmd));
            app.prefs.main_window_pos = Some(native_pos);
        }
        LaunchPositionFix::Drop => {
            if let Some(cmd) = egui::ViewportCommand::center_on_screen(ctx) {
                ctx.send_viewport_cmd(cmd);
            }
            app.prefs.main_window_pos = None;
        }
    }
}

/// Writes a snapshot into preferences when it differs from what is already stored (memory only).
pub fn apply_snapshot(prefs: &mut Prefs, snap: Snapshot) -> bool {
    let same = prefs.main_window_pos == snap.pos
        && prefs.main_window_size == Some(snap.size)
        && prefs.main_window_maximized == snap.maximized
        && prefs.main_window_fullscreen == snap.fullscreen;
    if same {
        return false;
    }
    prefs.main_window_pos = snap.pos;
    prefs.main_window_size = Some(snap.size);
    prefs.main_window_maximized = snap.maximized;
    prefs.main_window_fullscreen = snap.fullscreen;
    true
}

/// Once per integration input batch, before any `begin_pass` (including multi-pass discard reruns).
pub fn on_raw_input_batch(app: &mut App, ctx: &egui::Context, raw: &egui::RawInput) {
    app.main_window_batch_measurement_zoom = ctx.zoom_factor();
    app.main_window_batch_screen_rect = raw.screen_rect;
}

/// Updates the in-memory snapshot each frame; prefs are written on exit (`remember_cached`).
#[cfg(not(target_arch = "wasm32"))]
pub fn remember(app: &mut App, ctx: &egui::Context, native: Option<NativeChrome>) {
    if app.shot.is_some() {
        return;
    }
    let keep_pos = platform::window_positions();
    let normal_pos = app.prefs.main_window_pos;
    let normal_size = app.prefs.main_window_size;
    let zoom = points_scale(app.main_window_batch_measurement_zoom);
    let screen = app.main_window_batch_screen_rect;
    let native_maximized = native.map(|n| n.maximized);
    let Some(snap) = ctx.input(|i| snapshot_from_viewport(i.viewport(), screen, keep_pos, normal_pos, normal_size, zoom, native_maximized)) else {
        return;
    };
    if app.main_window_snap == Some(snap) {
        return;
    }
    app.main_window_snap = Some(snap);
    apply_snapshot(&mut app.prefs, snap);
}

#[cfg(target_arch = "wasm32")]
pub fn remember(app: &mut App, ctx: &egui::Context) {
    if app.shot.is_some() {
        return;
    }
    let keep_pos = platform::window_positions();
    let normal_pos = app.prefs.main_window_pos;
    let normal_size = app.prefs.main_window_size;
    let zoom = points_scale(app.main_window_batch_measurement_zoom);
    let screen = app.main_window_batch_screen_rect;
    let Some(snap) = ctx.input(|i| snapshot_from_viewport(i.viewport(), screen, keep_pos, normal_pos, normal_size, zoom, None)) else {
        return;
    };
    if app.main_window_snap == Some(snap) {
        return;
    }
    app.main_window_snap = Some(snap);
    apply_snapshot(&mut app.prefs, snap);
}

/// When AniCraft quits: persist the main window state (not in screenshot runs).
pub fn remember_cached(app: &mut App) {
    if app.shot.is_some() {
        return;
    }
    let Some(snap) = app.main_window_snap else { return };
    apply_snapshot(&mut app.prefs, snap);
    if let Err(e) = app.prefs.save() {
        app.status_err(tr!("Could not save preferences: {e}", e = e));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Pos2, Rect, Vec2};

    fn vp(inner: [f32; 2], outer_min: [f32; 2], maximized: Option<bool>, fullscreen: Option<bool>, minimized: Option<bool>) -> ViewportInfo {
        ViewportInfo {
            inner_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(inner[0], inner[1]))),
            outer_rect: Some(Rect::from_min_size(Pos2::new(outer_min[0], outer_min[1]), Vec2::new(inner[0], inner[1]))),
            maximized,
            fullscreen,
            minimized,
            ..Default::default()
        }
    }

    #[test]
    fn prefs_round_trip_main_window_fields() {
        let json = r#"{"main_window_pos": [40.0, 32.0], "main_window_size": [1280.0, 800.0], "main_window_maximized": true, "main_window_fullscreen": false}"#;
        let p = Prefs::from_json(json);
        assert_eq!(p.main_window_pos, Some([40.0, 32.0]));
        assert_eq!(p.main_window_size, Some([1280.0, 800.0]));
        assert!(p.main_window_maximized);
        assert!(!p.main_window_fullscreen);
        let back = Prefs::from_json(&serde_json::to_string(&p).unwrap());
        assert_eq!(back.main_window_pos, p.main_window_pos);
        assert_eq!(back.main_window_size, p.main_window_size);
        assert_eq!(back.main_window_maximized, p.main_window_maximized);
        assert_eq!(back.main_window_fullscreen, p.main_window_fullscreen);
    }

    #[test]
    fn corrupt_and_off_screen_prefs_are_dropped() {
        assert_eq!(Prefs::from_json(r#"{"main_window_pos": [1e9, 0]}"#).main_window_pos, None);
        assert_eq!(Prefs::from_json(r#"{"main_window_size": [100.0, 100.0]}"#).main_window_size, None, "below minimum inner size");
        assert_eq!(Prefs::from_json(r#"{"main_window_size": [NaN, 800.0]}"#).main_window_size, None);
    }

    #[test]
    fn launch_applies_normal_geometry_before_maximized() {
        let p =
            Prefs { main_window_size: Some([1200.0, 700.0]), main_window_pos: Some([80.0, 60.0]), main_window_maximized: true, ..Default::default() };
        let b = viewport_from_prefs(&p, "AniCraft");
        assert_eq!(b.inner_size, Some(Vec2::new(1200.0, 700.0)));
        if platform::window_positions() {
            assert_eq!(b.position, Some(Pos2::new(80.0, 60.0)));
        } else {
            assert!(b.position.is_none());
        }
        assert_eq!(b.maximized, Some(true));
    }

    #[test]
    fn launch_applies_normal_geometry_before_fullscreen() {
        let p = Prefs { main_window_size: Some([1100.0, 650.0]), main_window_fullscreen: true, ..Default::default() };
        let b = viewport_from_prefs(&p, "AniCraft");
        assert_eq!(b.inner_size, Some(Vec2::new(1100.0, 650.0)));
        assert_eq!(b.fullscreen, Some(true));
    }

    #[test]
    fn launch_falls_back_when_place_is_off_screen() {
        let p = Prefs { main_window_size: Some([1200.0, 700.0]), main_window_pos: Some([90_000.0, 0.0]), ..Default::default() };
        let b = viewport_from_prefs(&p, "AniCraft");
        assert_eq!(b.inner_size, Some(Vec2::new(1200.0, 700.0)));
        assert!(b.position.is_none());
    }

    #[test]
    fn launch_geometry_default_size_when_pos_without_size() {
        let p = Prefs { main_window_pos: Some([80.0, 60.0]), main_window_size: None, ..Default::default() };
        assert_eq!(launch_geometry_from_prefs(&p, false), Some(([80.0, 60.0], DEFAULT_INNER)));
        let p = Prefs::from_json(r#"{"main_window_pos": [80.0, 60.0], "main_window_size": [100.0, 100.0]}"#);
        assert_eq!(p.main_window_size, None, "sanitized below minimum");
        assert_eq!(launch_geometry_from_prefs(&p, false), Some(([80.0, 60.0], DEFAULT_INNER)));
    }

    #[test]
    fn multipass_snapshot_keeps_batch_measurement_on_zoom_transition() {
        let v = &vp([1200.0, 700.0], [500.0, 100.0], Some(false), Some(false), None);
        let batch = 1.0_f32;
        let pass1 = snapshot_from_viewport(v, None, true, None, None, batch, None).unwrap();
        let wrong_pass2 = snapshot_from_viewport(v, None, true, None, None, 1.25, None).unwrap();
        let right_pass2 = snapshot_from_viewport(v, None, true, None, None, batch, None).unwrap();
        assert_eq!(pass1.size, [1200.0, 700.0]);
        assert_eq!(pass1.pos, Some([500.0, 100.0]));
        assert_eq!(wrong_pass2.size, [1500.0, 875.0]);
        assert_eq!(right_pass2, pass1);
    }

    #[test]
    fn snapshot_stores_viewport_times_zoom_for_viewport_builder() {
        let snap =
            snapshot_from_viewport(&vp([1280.0, 752.0], [40.0, 24.0], Some(false), Some(false), None), None, true, None, None, 0.8, None).unwrap();
        assert_eq!(snap.size, [1024.0, 602.0]);
        assert_eq!(snap.pos, Some([32.0, 19.0]));
    }

    #[test]
    fn snapshot_on_zoom_transition_uses_measurement_zoom_not_context_zoom() {
        let snap =
            snapshot_from_viewport(&vp([1200.0, 700.0], [500.0, 100.0], Some(false), Some(false), None), None, true, None, None, 1.0, None).unwrap();
        assert_eq!(snap.size, [1200.0, 700.0]);
        assert_eq!(snap.pos, Some([500.0, 100.0]));
    }

    #[test]
    fn snapshot_after_zoom_stable_uses_current_zoom() {
        let snap =
            snapshot_from_viewport(&vp([960.0, 560.0], [400.0, 80.0], Some(false), Some(false), None), None, true, None, None, 1.25, None).unwrap();
        assert_eq!(snap.size, [1200.0, 700.0]);
        assert_eq!(snap.pos, Some([500.0, 100.0]));
    }

    #[test]
    fn snapshot_uses_screen_rect_when_inner_is_missing() {
        let vp = ViewportInfo { maximized: Some(false), fullscreen: Some(false), ..Default::default() };
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0));
        let snap = snapshot_from_viewport(&vp, Some(screen), false, None, None, 1.0, None).unwrap();
        assert_eq!(snap.size, [1400.0, 900.0]);
        assert_eq!(snap.pos, None);
    }

    #[test]
    fn screen_rect_fallback_uses_measurement_zoom_across_passes() {
        let vp = ViewportInfo { maximized: Some(false), fullscreen: Some(false), ..Default::default() };
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 700.0));
        let pass1 = snapshot_from_viewport(&vp, Some(screen), true, Some([80.0, 60.0]), None, 1.0, None).unwrap();
        let pass2 = snapshot_from_viewport(&vp, Some(screen), true, Some([80.0, 60.0]), None, 1.0, None).unwrap();
        assert_eq!(pass1.size, [1200.0, 700.0]);
        assert_eq!(pass2, pass1);
        let scaled_with_interface = snapshot_from_viewport(&vp, Some(screen), true, Some([80.0, 60.0]), None, 1.25, None).unwrap();
        assert_eq!(scaled_with_interface.size, [1500.0, 875.0]);
    }

    #[test]
    fn screen_rect_fallback_keeps_saved_position() {
        let vp = ViewportInfo { maximized: Some(false), fullscreen: Some(false), ..Default::default() };
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0));
        let snap = snapshot_from_viewport(&vp, Some(screen), true, Some([12.0, 8.0]), Some([1200.0, 700.0]), 1.0, None).unwrap();
        assert_eq!(snap.size, [1400.0, 900.0]);
        assert_eq!(snap.pos, Some([12.0, 8.0]));
    }

    #[test]
    fn snapshot_skips_minimized() {
        let vp = ViewportInfo { minimized: Some(true), ..Default::default() };
        assert!(snapshot_from_viewport(&vp, None, true, None, None, 1.0, None).is_none());
    }

    #[test]
    fn maximized_viewport_keeps_prior_normal_size() {
        let snap = snapshot_from_viewport(
            &vp([1920.0, 1080.0], [0.0, 0.0], Some(true), Some(false), None),
            None,
            true,
            Some([40.0, 30.0]),
            Some([1280.0, 800.0]),
            1.0,
            None,
        )
        .unwrap();
        assert_eq!(snap.size, [1280.0, 800.0]);
        assert_eq!(snap.pos, Some([40.0, 30.0]));
        assert!(snap.maximized);
    }

    #[test]
    fn fullscreen_viewport_keeps_prior_normal_place() {
        let snap = snapshot_from_viewport(
            &vp([2560.0, 1440.0], [0.0, 0.0], Some(false), Some(true), None),
            None,
            true,
            Some([12.0, 8.0]),
            Some([1000.0, 640.0]),
            1.0,
            None,
        )
        .unwrap();
        assert!(snap.fullscreen);
        assert_eq!(snap.pos, Some([12.0, 8.0]));
        assert_eq!(snap.size, [1000.0, 640.0]);
    }

    #[test]
    fn snapshot_keeps_prior_pos_on_wayland() {
        let snap = snapshot_from_viewport(
            &vp([1400.0, 900.0], [0.0, 0.0], Some(false), Some(false), None),
            None,
            false,
            Some([12.0, 8.0]),
            Some([1200.0, 700.0]),
            1.0,
            None,
        )
        .unwrap();
        assert_eq!(snap.pos, Some([12.0, 8.0]));
    }

    #[test]
    fn snapshot_reads_outer_place_when_positions_are_known() {
        let snap =
            snapshot_from_viewport(&vp([1400.0, 900.0], [50.0, 40.0], Some(false), Some(false), None), None, true, None, None, 1.0, None).unwrap();
        assert_eq!(snap.pos, Some([50.0, 40.0]));
        assert_eq!(snap.size, [1400.0, 900.0]);
    }

    #[test]
    fn apply_snapshot_detects_changes() {
        let mut p = Prefs::default();
        let snap = Snapshot { pos: Some([1.0, 2.0]), size: [1000.0, 640.0], maximized: false, fullscreen: false };
        assert!(apply_snapshot(&mut p, snap));
        assert!(!apply_snapshot(&mut p, snap));
    }

    #[test]
    fn native_maximized_overrides_stale_viewport_flag() {
        let snap = snapshot_from_viewport(
            &vp([1920.0, 1080.0], [0.0, 0.0], Some(false), Some(false), None),
            None,
            true,
            Some([40.0, 30.0]),
            Some([1280.0, 800.0]),
            1.0,
            Some(true),
        )
        .unwrap();
        assert!(snap.maximized);
        assert_eq!(snap.size, [1280.0, 800.0]);
        assert_eq!(snap.pos, Some([40.0, 30.0]));
    }

    #[test]
    fn macos_zoom_fill_treated_as_maximized_when_native_unknown() {
        let vp = ViewportInfo {
            inner_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1918.0, 1078.0))),
            maximized: Some(false),
            fullscreen: Some(false),
            monitor_size: Some(Vec2::new(1920.0, 1080.0)),
            ..Default::default()
        };
        let snap = snapshot_from_viewport(&vp, None, true, Some([10.0, 8.0]), Some([1200.0, 700.0]), 1.0, None).unwrap();
        #[cfg(target_os = "macos")]
        assert!(snap.maximized);
        #[cfg(not(target_os = "macos"))]
        assert!(!snap.maximized);
    }

    #[test]
    fn launch_drops_corner_on_disconnected_monitor_mac_style() {
        let monitors = [MonitorLayout { rect_px: Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(1920.0, 1080.0)), scale_factor: 1.0 }];
        assert_eq!(launch_position_fix(Os::Mac, [3000.0, 100.0], [1200.0, 800.0], 1.0, &monitors), LaunchPositionFix::Drop);
        assert_eq!(launch_position_fix(Os::Mac, [100.0, 80.0], [1200.0, 800.0], 1.0, &monitors), LaunchPositionFix::Unchanged);
    }

    #[test]
    fn launch_leaves_on_screen_position_unchanged_on_linux_x11() {
        let monitors = [MonitorLayout { rect_px: Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(1920.0, 1080.0)), scale_factor: 1.0 }];
        assert_eq!(launch_position_fix(Os::Linux, [100.0, 80.0], [1200.0, 800.0], 1.0, &monitors), LaunchPositionFix::Unchanged);
    }

    #[test]
    fn launch_clamps_disconnected_monitor_on_windows() {
        let monitors = [
            MonitorLayout { rect_px: Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(1920.0, 1080.0)), scale_factor: 1.0 },
            MonitorLayout { rect_px: Rect::from_min_size(Pos2::new(1920.0, 0.0), Vec2::new(1920.0, 1080.0)), scale_factor: 1.0 },
        ];
        // A corner that belonged to a monitor to the right of the pair, now disconnected.
        let fix = launch_position_fix(Os::Windows, [4200.0, 40.0], [1200.0, 800.0], 1.0, &monitors);
        assert!(matches!(fix, LaunchPositionFix::Move(_)));
        if let LaunchPositionFix::Move(pos) = fix {
            assert!(pos[0] < 3000.0, "clamped onto a connected display");
        }
    }

    #[test]
    fn windows_launch_unchanged_when_saved_geometry_fits_native_scale() {
        let monitors = [MonitorLayout { rect_px: Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(1920.0, 1080.0)), scale_factor: 1.0 }];
        // 1920×1080 @ scale 1; saved native-logical [500, 100] + 1200×700 (session may use interface zoom 1.25).
        assert_eq!(launch_position_fix(Os::Windows, [500.0, 100.0], [1200.0, 700.0], 1.0, &monitors), LaunchPositionFix::Unchanged,);
    }
}
