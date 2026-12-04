//! Place-object effects: colour transforms, blend modes, and the bitmap filter list.

use anicraft_doc::{BlendMode, Filter, FilterSide};
use crate::writer::Writer;

/// The SWF blend-mode byte (0..=14), or `None` for the normal (unset) case.
pub(crate) fn blend_code(blend: BlendMode) -> Option<u8> {
    match blend {
        BlendMode::Normal => None,
        BlendMode::Layer => Some(2),
        BlendMode::Multiply => Some(3),
        BlendMode::Screen => Some(4),
        BlendMode::Lighten => Some(5),
        BlendMode::Darken => Some(6),
        BlendMode::Difference => Some(7),
        BlendMode::Add => Some(8),
        BlendMode::Subtract => Some(9),
        BlendMode::Invert => Some(10),
        BlendMode::Alpha => Some(11),
        BlendMode::Erase => Some(12),
        BlendMode::Overlay => Some(13),
        BlendMode::HardLight => Some(14),
    }
}

/// The filters that actually draw, in order, encoded as a SWF `FILTERLIST` body (the byte
/// count and each filter). Adjust Color becomes a ColorMatrix filter.
pub(crate) fn filter_list_body(filters: &[Filter]) -> Vec<u8> {
    let mut w = Writer::new();
    let count = filters.len().min(u8::MAX as usize);
    w.u8(count as u8);
    for f in &filters[..count] {
        write_filter(&mut w, f);
    }
    w.into_bytes()
}

fn write_filter(w: &mut Writer, f: &Filter) {
    match f {
        Filter::Blur { blur_x, blur_y, quality } => {
            w.u8(1);
            w.fixed16(*blur_x);
            w.fixed16(*blur_y);
            w.bits(u32::from(*quality), 5);
            w.bits(0, 3);
        }
        Filter::DropShadow { color, blur_x, blur_y, angle, distance, strength, quality, inner, knockout, hide_object } => {
            w.u8(0);
            w.rgba(*color);
            w.fixed16(*blur_x);
            w.fixed16(*blur_y);
            w.fixed16(*angle);
            w.fixed16(*distance);
            w.fixed8(*strength);
            w.bit(*inner);
            w.bit(*knockout);
            w.bit(!*hide_object); // CompositeSource
            w.bits(u32::from(*quality), 5);
        }
        Filter::Glow { color, blur_x, blur_y, strength, quality, inner, knockout } => {
            w.u8(2);
            w.rgba(*color);
            w.fixed16(*blur_x);
            w.fixed16(*blur_y);
            w.fixed8(*strength);
            w.bit(*inner);
            w.bit(*knockout);
            w.bit(true); // CompositeSource
            w.bits(u32::from(*quality), 5);
        }
        Filter::Bevel { shadow_color, highlight_color, blur_x, blur_y, strength, quality, angle, distance, side, knockout } => {
            w.u8(3);
            w.rgba(*shadow_color);
            w.rgba(*highlight_color);
            w.fixed16(*blur_x);
            w.fixed16(*blur_y);
            w.fixed16(*angle);
            w.fixed16(*distance);
            w.fixed8(*strength);
            w.bit(*side != FilterSide::Outer); // InnerShadow
            w.bit(*knockout);
            w.bit(true); // CompositeSource
            w.bit(*side == FilterSide::Full); // OnTop
            w.bits(u32::from(*quality), 4);
        }
        Filter::GradientGlow { blur_x, blur_y, strength, quality, angle, distance, stops, side, knockout } => {
            write_gradient_filter(w, 4, blur_x, blur_y, strength, quality, angle, distance, stops, side, knockout);
        }
        Filter::GradientBevel { blur_x, blur_y, strength, quality, angle, distance, stops, side, knockout } => {
            write_gradient_filter(w, 7, blur_x, blur_y, strength, quality, angle, distance, stops, side, knockout);
        }
        Filter::AdjustColor { brightness, contrast, saturation, hue } => {
            w.u8(6);
            for v in adjust_color_matrix(*brightness, *contrast, *saturation, *hue) {
                w.f32(v);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn write_gradient_filter(w: &mut Writer, id: u8, blur_x: &f32, blur_y: &f32, strength: &f32, quality: &u8, angle: &f32, distance: &f32, stops: &[anicraft_doc::GradientStop], side: &FilterSide, knockout: &bool) {
    let stops: Vec<&anicraft_doc::GradientStop> = stops.iter().take(15).collect();
    w.u8(id);
    w.u8(stops.len() as u8);
    for s in &stops {
        w.rgba(s.color);
    }
    for s in &stops {
        w.u8((s.offset.clamp(0.0, 1.0) * 255.0).round() as u8);
    }
    w.fixed16(*blur_x);
    w.fixed16(*blur_y);
    w.fixed16(*angle);
    w.fixed16(*distance);
    w.fixed8(*strength);
    w.bit(*side != FilterSide::Outer);
    w.bit(*knockout);
    w.bit(true); // CompositeSource
    w.bit(*side == FilterSide::Full);
    w.bits(u32::from(*quality), 4);
}

/// The row-major 4×5 colour matrix of the Adjust Color filter (brightness, contrast,
/// saturation and hue, in Animate's −100..100 / −180..180 ranges), operating on 0–255 RGBA.
fn adjust_color_matrix(brightness: f32, contrast: f32, saturation: f32, hue: f32) -> [f32; 20] {
    let mut m = IDENTITY_4X5;

    // Contrast: scale around 128. c=−100 flattens to grey, c=+100 doubles the spread.
    let c = contrast / 100.0;
    let s = 1.0 + c;
    let off = 128.0 * (1.0 - s);
    let contrast = [s, 0.0, 0.0, 0.0, off, 0.0, s, 0.0, 0.0, off, 0.0, 0.0, s, 0.0, off, 0.0, 0.0, 0.0, 1.0, 0.0];
    m = compose(&contrast, &m);

    // Saturation: mix each channel toward the luminance.
    let sat = 1.0 + saturation / 100.0;
    let (lr, lg, lb) = (0.212_671, 0.715_160, 0.072_169);
    let inv = 1.0 - sat;
    let satm = [lr * inv + sat, lg * inv, lb * inv, 0.0, 0.0, lr * inv, lg * inv + sat, lb * inv, 0.0, 0.0, lr * inv, lg * inv, lb * inv + sat, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    m = compose(&satm, &m);

    // Hue: the standard hue-rotation matrix (same coefficients as SVG feColorMatrix hueRotate).
    let h = hue * std::f32::consts::PI / 180.0;
    let (cos, sin) = (h.cos(), h.sin());
    let huem = [
        0.213 + cos * 0.787 - sin * 0.213, 0.715 - cos * 0.715 - sin * 0.715, 0.072 - cos * 0.072 + sin * 0.928, 0.0, 0.0,
        0.213 - cos * 0.213 + sin * 0.143, 0.715 + cos * 0.285 + sin * 0.140, 0.072 - cos * 0.072 - sin * 0.283, 0.0, 0.0,
        0.213 - cos * 0.213 - sin * 0.787, 0.715 - cos * 0.715 + sin * 0.715, 0.072 + cos * 0.928 + sin * 0.072, 0.0, 0.0,
        0.0, 0.0, 0.0, 1.0, 0.0,
    ];
    m = compose(&huem, &m);

    // Brightness: add to each RGB channel.
    let b = brightness / 100.0 * 255.0;
    m[4] += b;
    m[9] += b;
    m[14] += b;
    m
}

const IDENTITY_4X5: [f32; 20] = [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];

/// `a` applied after `b` (colour transform composition).
fn compose(a: &[f32; 20], b: &[f32; 20]) -> [f32; 20] {
    let mut out = [0.0; 20];
    for r in 0..4 {
        for c in 0..4 {
            let mut v = 0.0;
            for k in 0..4 {
                v += a[r * 5 + k] * b[k * 5 + c];
            }
            out[r * 5 + c] = v;
        }
        let mut v = a[r * 5 + 4];
        for k in 0..4 {
            v += a[r * 5 + k] * b[k * 5 + 4];
        }
        out[r * 5 + 4] = v;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blend_codes_match_the_swf_enum() {
        assert_eq!(blend_code(BlendMode::Normal), None);
        assert_eq!(blend_code(BlendMode::Multiply), Some(3));
        assert_eq!(blend_code(BlendMode::HardLight), Some(14));
        assert_eq!(blend_code(BlendMode::Erase), Some(12));
    }

    #[test]
    fn adjust_color_at_rest_is_identity() {
        let m = adjust_color_matrix(0.0, 0.0, 0.0, 0.0);
        for i in 0..20 {
            assert!((m[i] - IDENTITY_4X5[i]).abs() < 1e-4, "{i}: {}", m[i]);
        }
    }

    #[test]
    fn adjust_color_matrix_is_finite_and_bounded() {
        for (b, c, s, h) in [(-100.0, -100.0, -100.0, -180.0), (100.0, 100.0, 100.0, 180.0), (30.0, -20.0, 55.0, 90.0)] {
            let m = adjust_color_matrix(b, c, s, h);
            assert!(m.iter().all(|v| v.is_finite()));
            assert!(m.iter().all(|v| v.abs() < 1000.0), "{m:?}");
        }
    }

    #[test]
    fn filters_encode_with_a_leading_count() {
        let body = filter_list_body(&[Filter::Blur { blur_x: 5.0, blur_y: 5.0, quality: 1 }]);
        assert_eq!(body[0], 1, "one filter");
        assert_eq!(body[1], 1, "BlurFilter id");
    }
}
