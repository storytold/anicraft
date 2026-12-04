//! A minimal structural SWF reader, used only by the crate's round-trip tests: it parses the
//! header, iterates tags to verify framing, and can walk a DefineShape4 body's edge records.

pub(crate) struct Swf {
    pub version: u8,
    pub frame_rate: u16,
    pub frame_count: u16,
    pub tags: Vec<(u16, Vec<u8>)>,
}

pub(crate) fn parse(data: &[u8]) -> Result<Swf, String> {
    if data.len() < 8 {
        return Err("file too short".into());
    }
    let compressed = match &data[0..3] {
        b"FWS" => false,
        b"CWS" => true,
        _ => return Err("bad signature".into()),
    };
    let version = data[3];
    let file_len = u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as usize;
    let body: Vec<u8> = if compressed {
        miniz_oxide::inflate::decompress_to_vec_zlib(&data[8..]).map_err(|e| format!("inflate: {e:?}"))?
    } else {
        data[8..].to_vec()
    };
    if file_len != 8 + body.len() {
        return Err(format!("file length {file_len} != uncompressed {}", 8 + body.len()));
    }
    let mut r = BitReader::new(&body);
    r.rect()?;
    let frame_rate = r.u16()?;
    let frame_count = r.u16()?;
    let mut tags = Vec::new();
    while !r.at_end() {
        let (code, len) = r.tag_header()?;
        let tag_body = r.bytes(len)?;
        tags.push((code, tag_body));
    }
    Ok(Swf { version, frame_rate, frame_count, tags })
}

pub(crate) struct BitReader<'a> {
    bytes: &'a [u8],
    bit: usize,
}

impl<'a> BitReader<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        BitReader { bytes, bit: 0 }
    }

    fn at_end(&self) -> bool {
        self.bit / 8 >= self.bytes.len()
    }

    fn bits(&mut self, n: u32) -> Result<u32, String> {
        let mut v = 0u32;
        for _ in 0..n {
            let byte = *self.bytes.get(self.bit / 8).ok_or("read past end")?;
            v = (v << 1) | u32::from((byte >> (7 - self.bit % 8)) & 1);
            self.bit += 1;
        }
        Ok(v)
    }

    fn sbits(&mut self, n: u32) -> Result<i32, String> {
        if n == 0 {
            return Ok(0);
        }
        let raw = self.bits(n)?;
        if raw >> (n - 1) & 1 == 1 {
            Ok((raw | (!0u32 << n)) as i32)
        } else {
            Ok(raw as i32)
        }
    }

    fn align(&mut self) {
        self.bit = self.bit.div_ceil(8) * 8;
    }

    fn u8(&mut self) -> Result<u8, String> {
        self.align();
        let b = *self.bytes.get(self.bit / 8).ok_or("read past end")?;
        self.bit += 8;
        Ok(b)
    }

    fn u16(&mut self) -> Result<u16, String> {
        self.align();
        let i = self.bit / 8;
        let a = *self.bytes.get(i).ok_or("read past end")?;
        let b = *self.bytes.get(i + 1).ok_or("read past end")?;
        self.bit += 16;
        Ok(u16::from_le_bytes([a, b]))
    }

    fn u32(&mut self) -> Result<u32, String> {
        self.align();
        let i = self.bit / 8;
        let mut v = [0u8; 4];
        for (k, slot) in v.iter_mut().enumerate() {
            *slot = *self.bytes.get(i + k).ok_or("read past end")?;
        }
        self.bit += 32;
        Ok(u32::from_le_bytes(v))
    }

    fn bytes(&mut self, len: usize) -> Result<Vec<u8>, String> {
        self.align();
        let i = self.bit / 8;
        let end = i.checked_add(len).ok_or("length overflow")?;
        let slice = self.bytes.get(i..end).ok_or("read past end")?;
        self.bit = end * 8;
        Ok(slice.to_vec())
    }

    fn rect(&mut self) -> Result<(), String> {
        self.align();
        let n = self.bits(5)?;
        for _ in 0..4 {
            self.sbits(n)?;
        }
        self.align();
        Ok(())
    }

    fn matrix(&mut self) -> Result<(), String> {
        self.align();
        if self.bits(1)? == 1 {
            let n = self.bits(5)?;
            self.sbits(n)?;
            self.sbits(n)?;
        }
        if self.bits(1)? == 1 {
            let n = self.bits(5)?;
            self.sbits(n)?;
            self.sbits(n)?;
        }
        let n = self.bits(5)?;
        self.sbits(n)?;
        self.sbits(n)?;
        self.align();
        Ok(())
    }

    fn tag_header(&mut self) -> Result<(u16, usize), String> {
        let h = self.u16()?;
        let code = h >> 6;
        let mut len = usize::from(h & 0x3f);
        if len == 0x3f {
            len = self.u32()? as usize;
        }
        Ok((code, len))
    }
}

/// Reads the shape records of a DefineShape4 body (after the ShapeId) and counts its edge
/// records, verifying the stream ends cleanly on the end-of-shape marker.
pub(crate) fn shape_edges(body: &[u8]) -> Result<(usize, usize, usize), String> {
    let mut r = BitReader::new(body);
    r.rect()?; // ShapeBounds
    r.rect()?; // EdgeBounds
    r.bits(5)?; // reserved
    r.bits(3)?; // winding + stroke flags
    let fill_count = read_count(&mut r)?;
    for _ in 0..fill_count {
        skip_fill_style(&mut r)?;
    }
    let line_count = read_count(&mut r)?;
    for _ in 0..line_count {
        skip_line_style(&mut r)?;
    }
    let fill_bits = r.bits(4)?;
    let line_bits = r.bits(4)?;

    let (mut straight, mut curved, mut moves) = (0, 0, 0);
    loop {
        let ty = r.bits(1)?;
        if ty == 1 {
            if r.bits(1)? == 1 {
                straight += 1;
                let nb = r.bits(4)? + 2;
                let general = r.bits(1)?;
                if general == 1 {
                    r.sbits(nb)?;
                    r.sbits(nb)?;
                } else {
                    r.bits(1)?; // vertical-line flag (a single delta follows either way)
                    r.sbits(nb)?;
                }
            } else {
                curved += 1;
                let nb = r.bits(4)? + 2;
                r.sbits(nb)?;
                r.sbits(nb)?;
                r.sbits(nb)?;
                r.sbits(nb)?;
            }
            continue;
        }
        // Style change record.
        if r.bits(1)? == 1 {
            return Err("new-styles record unexpected".into());
        }
        let line = r.bits(1)?;
        let fill1 = r.bits(1)?;
        let fill0 = r.bits(1)?;
        let move_to = r.bits(1)?;
        if line == 0 && fill1 == 0 && fill0 == 0 && move_to == 0 {
            break; // end-of-shape marker (six zero bits)
        }
        if move_to == 1 {
            moves += 1;
            let nb = r.bits(5)?;
            r.sbits(nb)?;
            r.sbits(nb)?;
        }
        if fill0 == 1 {
            r.bits(fill_bits)?;
        }
        if fill1 == 1 {
            r.bits(fill_bits)?;
        }
        if line == 1 {
            r.bits(line_bits)?;
        }
    }
    Ok((straight, curved, moves))
}

fn read_count(r: &mut BitReader<'_>) -> Result<usize, String> {
    let n = r.u8()?;
    if n == 0xff {
        Ok(usize::from(r.u16()?))
    } else {
        Ok(usize::from(n))
    }
}

fn skip_fill_style(r: &mut BitReader<'_>) -> Result<(), String> {
    let ty = r.u8()?;
    match ty {
        0x00 => {
            r.u32()?;
        }
        0x10 | 0x12 | 0x13 => {
            r.matrix()?;
            let header = r.u8()?;
            let n = usize::from(header & 0x0f);
            for _ in 0..n {
                r.u8()?;
                r.u32()?;
            }
            if ty == 0x13 {
                r.u16()?; // FocalPoint (FIXED8)
            }
        }
        0x40..=0x43 => {
            r.u16()?;
            r.matrix()?;
        }
        _ => return Err(format!("unknown fill style {ty:#x}")),
    }
    Ok(())
}

fn skip_line_style(r: &mut BitReader<'_>) -> Result<(), String> {
    r.u16()?; // width
    let cap = r.bits(2)?;
    let join = r.bits(2)?;
    r.bits(1)?; // has fill
    r.bits(3)?; // scale flags + pixel hinting
    r.bits(5)?; // reserved
    r.bits(1)?; // no close
    let end_cap = r.bits(2)?; // end cap style
    if join == 2 {
        r.u16()?; // miter
    }
    r.u32()?; // color (or fill type + payload; we always write a color)
    let _ = (cap, end_cap);
    Ok(())
}
