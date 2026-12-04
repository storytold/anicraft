//! Clean-room SWF bit/byte writer (Adobe SWF File Format Specification v19, §1–§2).
//!
//! SWF is little-endian for integer and floating-point fields. Bit fields are written
//! most-significant bit first; byte-aligned fields are written after the pending bit buffer
//! is flushed ([`Writer::align`]), which the byte writers do implicitly.

use anicraft_geom::Affine;

/// One whole tag's body, built in a fresh [`Writer`].
pub struct Writer {
    bytes: Vec<u8>,
    /// Pending bits, MSB-first, awaiting a full byte.
    acc: u8,
    nbits: u8,
}

/// The fewest bits a signed value needs in two's complement (0 for 0).
pub fn signed_bits(v: i32) -> u32 {
    if v == 0 {
        return 0;
    }
    let abs = v.unsigned_abs();
    let bits = 32 - abs.leading_zeros();
    if v > 0 {
        bits + 1
    } else if abs.is_power_of_two() {
        bits
    } else {
        bits + 1
    }
}

/// The fewest bits any of `values` needs (0 for all-zero).
pub fn signed_bits_of(values: &[i32]) -> u32 {
    values.iter().map(|&v| signed_bits(v)).max().unwrap_or(0)
}

/// Rounds to the nearest i32, clamped to the representable range.
fn round_i32(v: f32) -> i32 {
    if !v.is_finite() {
        return 0;
    }
    (v.round() as f64).clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

/// Pixels to twips.
pub fn px_to_twips(v: f32) -> i32 {
    round_i32(v * 20.0)
}

/// 16.16 fixed point, as the integer the MATRIX and filter fields store.
fn fixed(v: f32) -> i32 {
    round_i32(v * 65536.0)
}

impl Default for Writer {
    fn default() -> Self {
        Writer::new()
    }
}

impl Writer {
    pub fn new() -> Self {
        Writer { bytes: Vec::new(), acc: 0, nbits: 0 }
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Writer { bytes: Vec::with_capacity(capacity), acc: 0, nbits: 0 }
    }

    // ----- bits ------------------------------------------------------------------------------

    /// One bit.
    pub fn bit(&mut self, b: bool) {
        self.acc = (self.acc << 1) | u8::from(b);
        self.nbits += 1;
        if self.nbits == 8 {
            self.bytes.push(self.acc);
            self.acc = 0;
            self.nbits = 0;
        }
    }

    /// `count` bits of `value`, most significant first (the low `count` bits of `value`).
    pub fn bits(&mut self, value: u32, count: u32) {
        for i in (0..count).rev() {
            self.bit((value >> i) & 1 != 0);
        }
    }

    /// `count` bits of `value` as a two's-complement signed value.
    pub fn sbits(&mut self, value: i32, count: u32) {
        self.bits(value as u32, count);
    }

    /// Flushes the pending bits, padding the final byte with zeroes.
    pub fn align(&mut self) {
        if self.nbits != 0 {
            self.bytes.push(self.acc << (8 - self.nbits));
            self.acc = 0;
            self.nbits = 0;
        }
    }

    // ----- bytes -----------------------------------------------------------------------------

    pub fn byte(&mut self, v: u8) {
        self.align();
        self.bytes.push(v);
    }

    pub fn bytes(&mut self, v: &[u8]) {
        self.align();
        self.bytes.extend_from_slice(v);
    }

    pub fn u8(&mut self, v: u8) {
        self.byte(v);
    }

    pub fn u16(&mut self, v: u16) {
        self.align();
        self.bytes.extend_from_slice(&v.to_le_bytes());
    }

    pub fn u24(&mut self, v: u32) {
        self.align();
        self.bytes.push((v & 0xff) as u8);
        self.bytes.push(((v >> 8) & 0xff) as u8);
        self.bytes.push(((v >> 16) & 0xff) as u8);
    }

    pub fn u32(&mut self, v: u32) {
        self.align();
        self.bytes.extend_from_slice(&v.to_le_bytes());
    }

    pub fn i16(&mut self, v: i16) {
        self.u16(v as u16);
    }

    pub fn i32(&mut self, v: i32) {
        self.u32(v as u32);
    }

    /// 8.8 fixed point.
    pub fn fixed8(&mut self, v: f32) {
        self.i16(round_i32(v * 256.0) as i16);
    }

    /// 16.16 fixed point.
    pub fn fixed16(&mut self, v: f32) {
        self.i32(fixed(v));
    }

    /// IEEE 32-bit float, little-endian (the SWF `FLOAT` type).
    pub fn f32(&mut self, v: f32) {
        self.align();
        self.bytes.extend_from_slice(&v.to_le_bytes());
    }

    /// RGB colour (no alpha).
    pub fn rgb(&mut self, c: anicraft_doc::Rgba) {
        let c = c.sanitized();
        self.u8((c.r * 255.0).round() as u8);
        self.u8((c.g * 255.0).round() as u8);
        self.u8((c.b * 255.0).round() as u8);
    }

    /// RGBA colour.
    pub fn rgba(&mut self, c: anicraft_doc::Rgba) {
        let c = c.sanitized();
        self.u8((c.r * 255.0).round() as u8);
        self.u8((c.g * 255.0).round() as u8);
        self.u8((c.b * 255.0).round() as u8);
        self.u8((c.a * 255.0).round() as u8);
    }

    /// SWF NUL-terminated UTF-8 string (SWF v19 §1 "String values").
    pub fn string(&mut self, s: &str) {
        self.align();
        for &b in s.as_bytes() {
            if b != 0 {
                self.bytes.push(b);
            }
        }
        self.bytes.push(0);
    }

    // ----- SWF records -----------------------------------------------------------------------

    /// RECT: `Nbits` (UB5) then four signed values, byte-aligned per SWF v19 §1.
    pub fn rect(&mut self, xmin: i32, xmax: i32, ymin: i32, ymax: i32) {
        self.align();
        let nbits = signed_bits_of(&[xmin, xmax, ymin, ymax]);
        self.bits(nbits, 5);
        for v in [xmin, xmax, ymin, ymax] {
            self.sbits(v, nbits);
        }
        self.align();
    }

    /// MATRIX from an [`Affine`] `[a b c d e f]` in SWF space: the linear part dimensionless
    /// (16.16), the translation already in twips. Use [`twips_matrix`] to bring a pixel-space
    /// transform into this space. Byte-aligned per SWF v19 §1.
    pub fn matrix(&mut self, m: &Affine) {
        self.align();
        let [a, b, c, d, e, f] = m.m;
        // SWF ScaleX=a, ScaleY=d, RotateSkew0=c, RotateSkew1=b; translate is in twips.
        let (sx, sy) = (fixed(a), fixed(d));
        let (r0, r1) = (fixed(c), fixed(b));
        let (tx, ty) = (round_i32(e), round_i32(f));
        let has_scale = sx != 0x1_0000 || sy != 0x1_0000;
        let has_rotate = r0 != 0 || r1 != 0;
        self.bit(has_scale);
        if has_scale {
            let nb = signed_bits_of(&[sx, sy]);
            self.bits(nb, 5);
            self.sbits(sx, nb);
            self.sbits(sy, nb);
        }
        self.bit(has_rotate);
        if has_rotate {
            let nb = signed_bits_of(&[r0, r1]);
            self.bits(nb, 5);
            self.sbits(r0, nb);
            self.sbits(r1, nb);
        }
        let nb = signed_bits_of(&[tx, ty]);
        self.bits(nb, 5);
        self.sbits(tx, nb);
        self.sbits(ty, nb);
        self.align();
    }

    /// CXFORMWITHALPHA from straight-alpha multiply and add transforms (mul in `0..`, add as a
    /// fraction of 255). SWF stores multiply as 8.8 fixed point and add as a signed 8-bit count.
    /// Byte-aligned per SWF v19 §1.
    pub fn cxform_with_alpha(&mut self, mul: [f32; 4], add: [f32; 4]) {
        self.align();
        let m: [i32; 4] = mul.map(|v| round_i32(v * 256.0));
        let a: [i32; 4] = add.map(|v| round_i32(v * 255.0));
        let has_mult = m != [256; 4];
        let has_add = a != [0; 4];
        self.bit(has_add);
        self.bit(has_mult);
        let mut vals = Vec::with_capacity(8);
        if has_mult {
            vals.extend(m);
        }
        if has_add {
            vals.extend(a);
        }
        let nbits = signed_bits_of(&vals);
        self.bits(nbits, 4);
        if has_mult {
            for v in m {
                self.sbits(v, nbits);
            }
        }
        if has_add {
            for v in a {
                self.sbits(v, nbits);
            }
        }
        self.align();
    }

    pub fn into_bytes(mut self) -> Vec<u8> {
        self.align();
        self.bytes
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
}

/// A pixel-space transform carried into SWF space (translation to twips; the linear part stays,
/// as the MATRIX scale is dimensionless 16.16).
pub fn twips_matrix(m: &Affine) -> Affine {
    Affine { m: [m.m[0], m.m[1], m.m[2], m.m[3], m.m[4] * 20.0, m.m[5] * 20.0] }
}

/// A tag header (code in the top 10 bits, length in the low 6, extended to a UI32 when the
/// length needs it) followed by the body bytes, little-endian per SWF v19 §2.
pub fn tag(code: u16, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 6);
    if body.len() < 0x3f {
        let h = (code << 6) | body.len() as u16;
        out.extend_from_slice(&h.to_le_bytes());
    } else {
        let h = (code << 6) | 0x3f;
        out.extend_from_slice(&h.to_le_bytes());
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    }
    out.extend_from_slice(body);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_bits_matches_twos_complement_width() {
        assert_eq!(signed_bits(0), 0);
        assert_eq!(signed_bits(1), 2);
        assert_eq!(signed_bits(2), 3);
        assert_eq!(signed_bits(127), 8);
        assert_eq!(signed_bits(128), 9);
        assert_eq!(signed_bits(-1), 1);
        assert_eq!(signed_bits(-2), 2);
        assert_eq!(signed_bits(-3), 3);
        assert_eq!(signed_bits(-4), 3);
        assert_eq!(signed_bits(-128), 8);
        assert_eq!(signed_bits(-129), 9);
    }

    #[test]
    fn rect_uses_minimal_bits() {
        let mut w = Writer::new();
        w.rect(0, 11000, 0, 8000);
        let bytes = w.into_bytes();
        // Nbits for 11000 (needs 15 bits) — 0-based: 11000 < 2^14 = 16384, so 14 magnitude bits
        // + sign = 15 bits.
        assert_eq!(bytes[0] & 0b1111_1000, 15 << 3);
        assert_eq!(bytes.len(), 9, "{} bits of rect", signed_bits(11000) * 4 + 5);
    }

    #[test]
    fn identity_matrix_is_translation_only() {
        let mut w = Writer::new();
        w.matrix(&Affine::IDENTITY);
        // hasScale=0, hasRotate=0, then 5 bits of 0 translation bits: 7 bits, one byte.
        let bytes = w.into_bytes();
        assert_eq!(bytes, [0]);
    }

    #[test]
    fn translate_matrix_encodes_twips() {
        let mut w = Writer::new();
        // 10 px, -20 px → 200, -400 twips.
        w.matrix(&twips_matrix(&Affine::translate(10.0, -20.0)));
        let bytes = w.into_bytes();
        // hasScale=0, hasRotate=0, then nbits for {200, -400} = 10 in bits 5..1.
        assert_eq!((bytes[0] >> 1) & 0b11111, 10);
        assert_eq!(bytes.len(), 4);
    }

    #[test]
    fn signed_bits_cover_rect_edges() {
        assert_eq!(signed_bits(200), 9);
        assert_eq!(signed_bits(-400), 10);
    }

    #[test]
    fn strings_are_nul_terminated() {
        let mut w = Writer::new();
        w.string("hello");
        assert_eq!(w.into_bytes(), [b'h', b'e', b'l', b'l', b'o', 0]);
        let mut w = Writer::new();
        w.string("");
        assert_eq!(w.into_bytes(), [0]);
    }
}
