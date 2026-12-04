//! Cubic-to-quadratic Bézier conversion (SWF supports only quadratic edges).
//!
//! Each cubic is subdivided (de Casteljau at the midpoint) until the error of replacing it with
//! the degree-reduced quadratic is at most `tolerance`, or a hard depth cap is hit. The degree
//! reduction error is exact: the cubic differs from its reduced quadratic by at most
//! `|p0 − 3p1 + 3p2 − p3| / (12√3)`.

use anicraft_geom::Vec2;

/// Hard cap on subdivision depth, so a hostile curve cannot recurse unboundedly.
const MAX_DEPTH: u32 = 24;

/// The quadratic approximating `(p0, p1, p2, p3)`, plus its end point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quad {
    pub control: Vec2,
    pub end: Vec2,
}

/// Appends the quadratic segments of the cubic `p0→p1→p2→p3` to `out`, each within
/// `tolerance` of the true curve (in the units the points are given in).
pub fn cubic_to_quads(p0: Vec2, p1: Vec2, p2: Vec2, p3: Vec2, tolerance: f64, out: &mut Vec<Quad>) {
    let p = |v: Vec2| (f64::from(v.x), f64::from(v.y));
    subdivide(p(p0), p(p1), p(p2), p(p3), tolerance, 0, out);
}

fn subdivide(p0: (f64, f64), p1: (f64, f64), p2: (f64, f64), p3: (f64, f64), tol: f64, depth: u32, out: &mut Vec<Quad>) {
    let dx = p0.0 - 3.0 * p1.0 + 3.0 * p2.0 - p3.0;
    let dy = p0.1 - 3.0 * p1.1 + 3.0 * p2.1 - p3.1;
    let err = (dx * dx + dy * dy).sqrt() / (12.0 * 3.0_f64.sqrt());
    if err <= tol || depth >= MAX_DEPTH {
        let q = ((3.0 * p1.0 + 3.0 * p2.0 - p0.0 - p3.0) * 0.25, (3.0 * p1.1 + 3.0 * p2.1 - p0.1 - p3.1) * 0.25);
        out.push(Quad { control: Vec2::new(q.0 as f32, q.1 as f32), end: Vec2::new(p3.0 as f32, p3.1 as f32) });
        return;
    }
    let mid = |a: (f64, f64), b: (f64, f64)| ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5);
    let p01 = mid(p0, p1);
    let p12 = mid(p1, p2);
    let p23 = mid(p2, p3);
    let p012 = mid(p01, p12);
    let p123 = mid(p12, p23);
    let p0123 = mid(p012, p123);
    subdivide(p0, p01, p012, p0123, tol, depth + 1, out);
    subdivide(p0123, p123, p23, p3, tol, depth + 1, out);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quadratic_cubic_round_trips_to_one_quad() {
        // A cubic that is exactly a quadratic with control (0.5, 0): p1 = (p0 + 2c)/3, p2 = (2c + p3)/3.
        let (p0, p3) = (Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0));
        let c = Vec2::new(0.5, 0.5);
        let p1 = (p0 + c * 2.0) * (1.0 / 3.0);
        let p2 = (c * 2.0 + p3) * (1.0 / 3.0);
        let mut out = Vec::new();
        cubic_to_quads(p0, p1, p2, p3, 0.001, &mut out);
        assert_eq!(out.len(), 1);
        let q = out[0];
        assert!((q.control.x - 0.5).abs() < 1e-4 && (q.control.y - 0.5).abs() < 1e-4, "{q:?}");
        assert_eq!(q.end, p3);
    }

    #[test]
    fn a_circle_arc_subdivides_within_tolerance() {
        // A quarter circle approximated by a cubic (KAPPA); every quadratic endpoint should lie
        // near the unit circle.
        let k = 0.552_284_8_f32;
        let p0 = Vec2::new(1.0, 0.0);
        let p1 = Vec2::new(1.0, k);
        let p2 = Vec2::new(k, 1.0);
        let p3 = Vec2::new(0.0, 1.0);
        let mut out = Vec::new();
        cubic_to_quads(p0, p1, p2, p3, 0.001, &mut out);
        assert!(out.len() > 1);
        for q in &out {
            assert!((q.end.length() - 1.0).abs() < 0.002, "{:?}", q.end);
        }
    }

    #[test]
    fn subdivision_is_bounded() {
        let (p0, p3) = (Vec2::ZERO, Vec2::new(1e30, 1e30));
        let mut out = Vec::new();
        cubic_to_quads(p0, p0, p3, p3, 0.001, &mut out);
        assert!(!out.is_empty());
        assert!(out.len() <= 1 << MAX_DEPTH);
    }
}
