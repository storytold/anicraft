//! SWF `SymbolClass` (tag 76) inspection/injection and `.swc` archive packaging/verification.

use std::collections::HashSet;

use crate::catalog::{CatalogScript, LinkageEntry, catalog_xml, parse_catalog_scripts, script_path, swc_multiname};
use crate::{Error, MAX_INPUT, valid_class};

const TAG_END: u16 = 0;
const TAG_SHOW_FRAME: u16 = 1;
const TAG_SYMBOL_CLASS: u16 = 76;
const MIN_SYMBOL_CLASS_SWF_VERSION: u8 = 9;
const MAX_SWC_ENTRIES: u64 = 1024;

/// An association between a SWF character ID (`0` for the main timeline) and an AS3 class name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SymbolClassEntry {
    pub symbol_id: u16,
    pub class: String,
}

impl SymbolClassEntry {
    /// Creates a `SymbolClass` entry for `symbol_id` and AS3 class `class`.
    pub fn new(symbol_id: u16, class: impl Into<String>) -> Self {
        Self { symbol_id, class: class.into() }
    }
}

/// Summary returned by [`verify_swc`] after validating a `.swc` archive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SwcContents {
    pub catalog_scripts: Vec<CatalogScript>,
    pub symbol_classes: Vec<SymbolClassEntry>,
}

/// Package a pre-linked library and its matching catalog.
pub fn package_swc(catalog: &[u8], library: &[u8]) -> Result<Vec<u8>, Error> {
    if catalog.len().checked_add(library.len()).is_none_or(|n| n > MAX_INPUT) {
        return Err(Error::Invalid("SWC input exceeds the size limit".into()));
    }
    let mut zip = craft_zip::Writer::new();
    zip.add("catalog.xml", catalog, craft_zip::Compression::Stored)?;
    zip.add("library.swf", library, craft_zip::Compression::Stored)?;
    Ok(zip.finish()?)
}

/// Generates `catalog.xml`, ensures `SymbolClass` linkage entries are present in `library_swf`,
/// and packages both into a `.swc` ZIP archive.
pub fn package_swc_with_linkage(library_swf: &[u8], linkage: &[LinkageEntry], symbol_classes: &[SymbolClassEntry]) -> Result<Vec<u8>, Error> {
    let catalog = catalog_xml(linkage)?;
    let library = if symbol_classes.is_empty() {
        let _ = SwfParts::parse(library_swf)?;
        library_swf.to_vec()
    } else {
        inject_symbol_classes(library_swf, symbol_classes)?
    };
    package_swc(&catalog, &library)
}

/// Reads all `SymbolClass` (tag 76) linkage entries from an uncompressed (`FWS`) or zlib (`CWS`) SWF.
pub fn read_symbol_classes(swf: &[u8]) -> Result<Vec<SymbolClassEntry>, Error> {
    let parsed_swf = SwfParts::parse(swf)?;
    let parsed = parsed_swf.as_parts();
    let mut out = Vec::new();
    for tag in &parsed.tags {
        if tag.code == TAG_SYMBOL_CLASS {
            parse_symbol_class_payload(tag.payload, &mut out)?;
        }
    }
    Ok(out)
}

/// Injects `SymbolClass` (tag 76) linkage entries into `library_swf` (`FWS` or `CWS`).
///
/// Existing `SymbolClass` entries whose `symbol_id` or `class` do not collide with `entries`
/// are preserved; matching entries are replaced by `entries`. The resulting tag is placed
/// immediately before the final `ShowFrame` tag (or before `End` if no `ShowFrame` exists).
pub fn inject_symbol_classes(swf: &[u8], entries: &[SymbolClassEntry]) -> Result<Vec<u8>, Error> {
    validate_symbol_entries(entries)?;
    let parsed_swf = SwfParts::parse(swf)?;
    if parsed_swf.version < MIN_SYMBOL_CLASS_SWF_VERSION {
        return Err(Error::Invalid(format!("SymbolClass requires SWF version {MIN_SYMBOL_CLASS_SWF_VERSION} or higher")));
    }
    let parsed = parsed_swf.as_parts();

    let mut existing = Vec::new();
    for tag in &parsed.tags {
        if tag.code == TAG_SYMBOL_CLASS {
            parse_symbol_class_payload(tag.payload, &mut existing)?;
        }
    }

    let new_ids: HashSet<u16> = entries.iter().map(|e| e.symbol_id).collect();
    let new_classes: HashSet<&str> = entries.iter().map(|e| e.class.as_str()).collect();
    let mut merged: Vec<SymbolClassEntry> = existing
        .into_iter()
        .filter(|e| !new_ids.contains(&e.symbol_id) && !new_classes.contains(e.class.as_str()))
        .collect();
    merged.extend(entries.iter().cloned());
    if merged.len() > usize::from(u16::MAX) {
        return Err(Error::Invalid("SymbolClass entry count exceeds 65535".into()));
    }

    let symbol_tag_bytes = (!merged.is_empty()).then(|| encode_symbol_class_tag(&merged));
    let non_symbol_tags: Vec<&SwfTag<'_>> = parsed.tags.iter().filter(|t| t.code != TAG_SYMBOL_CLASS && t.code != TAG_END).collect();
    let insert_at = non_symbol_tags.iter().rposition(|t| t.code == TAG_SHOW_FRAME).unwrap_or(non_symbol_tags.len());

    let mut body = Vec::with_capacity(parsed_swf.body.len() + symbol_tag_bytes.as_ref().map_or(0, Vec::len) + 2);
    body.extend_from_slice(parsed.header_prefix);
    for (idx, tag) in non_symbol_tags.iter().enumerate() {
        if idx == insert_at
            && let Some(sym_tag) = &symbol_tag_bytes
        {
            body.extend_from_slice(sym_tag);
        }
        body.extend_from_slice(tag.raw);
    }
    if insert_at == non_symbol_tags.len()
        && let Some(sym_tag) = &symbol_tag_bytes
    {
        body.extend_from_slice(sym_tag);
    }
    // Always terminate with an End tag (code 0, length 0).
    body.extend_from_slice(&[0x00, 0x00]);

    let file_len = u32::try_from(8usize.checked_add(body.len()).ok_or_else(|| Error::Invalid("SWF length overflow".into()))?)
        .map_err(|_| Error::Invalid("SWF length exceeds 32-bit limit".into()))?;
    if usize::try_from(file_len).is_ok_and(|n| n > MAX_INPUT) {
        return Err(Error::Invalid("SWF output exceeds size limit".into()));
    }

    let mut out = Vec::with_capacity(8 + body.len());
    out.extend_from_slice(&parsed.signature);
    out.push(parsed.version);
    out.extend_from_slice(&file_len.to_le_bytes());
    if parsed.compressed {
        let z = miniz_oxide::deflate::compress_to_vec_zlib(&body, 6);
        out.extend_from_slice(&z);
    } else {
        out.extend_from_slice(&body);
    }
    Ok(out)
}

/// Verifies that `swf` contains every `(symbol_id, class)` entry in `expected` in its `SymbolClass` tags.
pub fn verify_symbol_classes(swf: &[u8], expected: &[SymbolClassEntry]) -> Result<Vec<SymbolClassEntry>, Error> {
    let found = read_symbol_classes(swf)?;
    for want in expected {
        if !found.iter().any(|e| e.symbol_id == want.symbol_id && e.class == want.class) {
            return Err(Error::Invalid(format!("library.swf is missing SymbolClass entry ({}, {})", want.symbol_id, want.class)));
        }
    }
    Ok(found)
}

/// Verifies that `swc` is a well-formed `.swc` ZIP archive containing a valid `catalog.xml` and
/// `library.swf` matching `expected_linkage` and `expected_symbols`.
pub fn verify_swc(swc: &[u8], expected_linkage: &[LinkageEntry], expected_symbols: &[SymbolClassEntry]) -> Result<SwcContents, Error> {
    let limits = craft_zip::Limits { max_entries: MAX_SWC_ENTRIES, max_total_bytes: MAX_INPUT as u64 };
    let mut archive = craft_zip::Archive::open(swc, limits)?;
    if archive.has_duplicate_names() {
        return Err(Error::Invalid("SWC archive contains duplicate entry names".into()));
    }
    if archive.has_overlapping_files()? {
        return Err(Error::Invalid("SWC archive contains overlapping entries".into()));
    }
    let catalog_bytes = archive.read("catalog.xml", MAX_INPUT as u64)?.ok_or_else(|| Error::Invalid("SWC archive is missing catalog.xml".into()))?;
    let library_bytes = archive.read("library.swf", MAX_INPUT as u64)?.ok_or_else(|| Error::Invalid("SWC archive is missing library.swf".into()))?;

    let catalog_scripts = parse_catalog_scripts(&catalog_bytes)?;
    for entry in expected_linkage {
        let want_path = script_path(&entry.class);
        let want_def = swc_multiname(&entry.class);
        let matches_script = catalog_scripts.iter().any(|s| s.name == want_path && s.defs.iter().any(|d| d == &want_def));
        if !matches_script {
            return Err(Error::Invalid(format!("catalog.xml is missing linkage script {want_path} ({want_def})")));
        }
    }

    let symbol_classes = verify_symbol_classes(&library_bytes, expected_symbols)?;
    Ok(SwcContents { catalog_scripts, symbol_classes })
}

fn validate_symbol_entries(entries: &[SymbolClassEntry]) -> Result<(), Error> {
    if entries.len() > usize::from(u16::MAX) {
        return Err(Error::Invalid("too many SymbolClass entries".into()));
    }
    let mut ids = HashSet::with_capacity(entries.len());
    let mut classes = HashSet::with_capacity(entries.len());
    for entry in entries {
        if !valid_class(&entry.class) {
            return Err(Error::Invalid(format!("invalid SymbolClass class name: {}", entry.class)));
        }
        if !ids.insert(entry.symbol_id) {
            return Err(Error::Invalid(format!("duplicate SymbolClass symbol id: {}", entry.symbol_id)));
        }
        if !classes.insert(entry.class.as_str()) {
            return Err(Error::Invalid(format!("duplicate SymbolClass class name: {}", entry.class)));
        }
    }
    Ok(())
}

fn encode_symbol_class_tag(entries: &[SymbolClassEntry]) -> Vec<u8> {
    let mut payload = Vec::new();
    let count = u16::try_from(entries.len()).unwrap_or(u16::MAX);
    payload.extend_from_slice(&count.to_le_bytes());
    for entry in entries {
        payload.extend_from_slice(&entry.symbol_id.to_le_bytes());
        payload.extend_from_slice(entry.class.as_bytes());
        payload.push(0);
    }
    let mut tag = Vec::with_capacity(6 + payload.len());
    if payload.len() < 0x3F {
        let header = (TAG_SYMBOL_CLASS << 6) | (payload.len() as u16);
        tag.extend_from_slice(&header.to_le_bytes());
    } else {
        let header = (TAG_SYMBOL_CLASS << 6) | 0x3F;
        tag.extend_from_slice(&header.to_le_bytes());
        let len = u32::try_from(payload.len()).unwrap_or(u32::MAX);
        tag.extend_from_slice(&len.to_le_bytes());
    }
    tag.extend_from_slice(&payload);
    tag
}

fn parse_symbol_class_payload(payload: &[u8], out: &mut Vec<SymbolClassEntry>) -> Result<(), Error> {
    let count_bytes = payload.get(..2).ok_or_else(|| Error::Invalid("truncated SymbolClass tag".into()))?;
    let count = u16::from_le_bytes([count_bytes[0], count_bytes[1]]);
    let mut pos = 2usize;
    for _ in 0..count {
        let id_bytes = payload.get(pos..pos + 2).ok_or_else(|| Error::Invalid("truncated SymbolClass record".into()))?;
        let symbol_id = u16::from_le_bytes([id_bytes[0], id_bytes[1]]);
        pos += 2;
        let rest = payload.get(pos..).ok_or_else(|| Error::Invalid("missing SymbolClass name".into()))?;
        let nul = rest.iter().position(|&b| b == 0).ok_or_else(|| Error::Invalid("unterminated SymbolClass name".into()))?;
        let name = std::str::from_utf8(&rest[..nul]).map_err(|_| Error::Invalid("non-UTF-8 SymbolClass name".into()))?;
        out.push(SymbolClassEntry { symbol_id, class: name.to_owned() });
        pos += nul + 1;
    }
    Ok(())
}

struct SwfTag<'a> {
    code: u16,
    raw: &'a [u8],
    payload: &'a [u8],
}

struct SwfParts;

struct ParsedTags<'a> {
    signature: [u8; 3],
    version: u8,
    compressed: bool,
    header_prefix: &'a [u8],
    tags: Vec<SwfTag<'a>>,
}

impl SwfParts {
    fn parse(swf: &[u8]) -> Result<ParsedSwf, Error> {
        let header = swf.get(..8).ok_or_else(|| Error::Invalid("SWF is shorter than 8-byte header".into()))?;
        let signature: [u8; 3] = [header[0], header[1], header[2]];
        let compressed = match &signature {
            b"FWS" => false,
            b"CWS" => true,
            b"ZWS" => return Err(Error::Invalid("LZMA (ZWS) SWF is not supported".into())),
            _ => return Err(Error::Invalid("invalid SWF signature (expected FWS or CWS)".into())),
        };
        let version = header[3];
        let declared_len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        if !(13..=MAX_INPUT).contains(&declared_len) {
            return Err(Error::Invalid("SWF FileLength is out of bounds".into()));
        }
        let body = if compressed {
            let compressed_body = swf.get(8..).unwrap_or(&[]);
            let decompressed = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(compressed_body, MAX_INPUT)
                .map_err(|e| Error::Invalid(format!("invalid CWS zlib stream: {e}")))?;
            if 8usize.checked_add(decompressed.len()) != Some(declared_len) {
                return Err(Error::Invalid("SWF FileLength does not match decompressed body".into()));
            }
            decompressed
        } else {
            if swf.len() != declared_len {
                return Err(Error::Invalid("SWF FileLength does not match byte length".into()));
            }
            swf[8..].to_vec()
        };

        let first_byte = *body.first().ok_or_else(|| Error::Invalid("SWF body missing RECT".into()))?;
        let nbits = usize::from(first_byte >> 3);
        let rect_bytes = (5 + 4 * nbits).div_ceil(8);
        let header_len = rect_bytes + 4;
        if body.len() < header_len {
            return Err(Error::Invalid("SWF header truncated before tags".into()));
        }

        let mut tags = Vec::new();
        let mut pos = header_len;
        while pos < body.len() {
            let tag_hdr = body.get(pos..pos + 2).ok_or_else(|| Error::Invalid("truncated SWF tag header".into()))?;
            let tag_and_len = u16::from_le_bytes([tag_hdr[0], tag_hdr[1]]);
            let code = tag_and_len >> 6;
            let short_len = usize::from(tag_and_len & 0x3F);
            let (tag_hdr_len, payload_len) = if short_len == 0x3F {
                let len_bytes = body.get(pos + 2..pos + 6).ok_or_else(|| Error::Invalid("truncated SWF long tag header".into()))?;
                let raw_len = i32::from_le_bytes([len_bytes[0], len_bytes[1], len_bytes[2], len_bytes[3]]);
                if raw_len < 0 {
                    return Err(Error::Invalid("negative SWF tag length".into()));
                }
                (6usize, raw_len as usize)
            } else {
                (2usize, short_len)
            };
            let payload_start = pos + tag_hdr_len;
            let payload_end = payload_start.checked_add(payload_len).ok_or_else(|| Error::Invalid("SWF tag length overflow".into()))?;
            if payload_end > body.len() {
                return Err(Error::Invalid("SWF tag extends past end of stream".into()));
            }
            tags.push((code, pos, payload_start, payload_end));
            pos = payload_end;
            if code == TAG_END {
                break;
            }
        }

        Ok(ParsedSwf { signature, version, compressed, body, header_len, tags })
    }
}

struct ParsedSwf {
    signature: [u8; 3],
    version: u8,
    compressed: bool,
    body: Vec<u8>,
    header_len: usize,
    tags: Vec<(u16, usize, usize, usize)>,
}

impl ParsedSwf {
    fn as_parts(&self) -> ParsedTags<'_> {
        let header_prefix = &self.body[..self.header_len];
        let tags = self
            .tags
            .iter()
            .map(|&(code, raw_start, payload_start, payload_end)| SwfTag {
                code,
                raw: &self.body[raw_start..payload_end],
                payload: &self.body[payload_start..payload_end],
            })
            .collect();
        ParsedTags { signature: self.signature, version: self.version, compressed: self.compressed, header_prefix, tags }
    }
}
