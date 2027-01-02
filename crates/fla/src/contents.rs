//! `Contents` in the versions other than Flash 8's: Flash 4, 5, MX, MX 2004 and CS3 (ADR 0147).
//!
//! The records are Flash 8's ([`crate::doc`], [`crate::library`]) with the version bytes
//! [`Edition`] lists. A scene and a library symbol are one record, told apart by its stream's
//! name, and it is checked whole before it is believed:
//!
//! ```text
//! class tag (CDocumentPage, or 01 80) · version · stream name (bare) · label (string) ·
//! u32 item id · u8 type (0 graphic, 1 button, 2 movie clip) · string · u32 1 · identity
//! ```
//!
//! Before MX 2004 the strings are 8-bit; some MX files count a closing NUL in a stream's name.
//! The stage is the only rectangle followed, 39 bytes after it starts, by the fourteen bytes
//! [`AFTER_STAGE`]; its colour is at 53 and its frame rate (16.16) at 61, in every version.

use crate::doc::LibraryItem;
use crate::layout::Edition;
use crate::library::Reader;

const PAGE_CLASS: &[u8] = b"CDocumentPage";
/// A reference to that class: the first one every `Contents` declares.
const PAGE_REFERENCE: [u8; 2] = [0x01, 0x80];
/// What stands between the stage's rectangle and its colour, and how far in.
const AFTER_STAGE: [u8; 14] = [0, 0, 1, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0];
const AFTER_STAGE_AT: usize = 39;

/// The scenes (their type means nothing) and the library's symbols, in the order listed.
pub(crate) fn pages(contents: &[u8], edition: Edition) -> (Vec<LibraryItem>, Vec<LibraryItem>) {
    let (mut scenes, mut symbols) = (Vec::new(), Vec::new());
    let mut i = 0usize;
    while let Some(rest) = contents.get(i..).filter(|r| !r.is_empty()) {
        let tag = [PAGE_CLASS, &PAGE_REFERENCE[..]].into_iter().find(|t| rest.starts_with(t)).map(<[u8]>::len);
        let record = tag.and_then(|len| page(contents, i + len, edition));
        let Some((item, end)) = record else {
            i += 1;
            continue;
        };
        i = end;
        if is_symbol(&item.stream) {
            symbols.push(item);
        } else {
            scenes.push(item);
        }
    }
    (scenes, symbols)
}

fn is_symbol(stream: &str) -> bool {
    stream.starts_with("Symbol ") || stream.starts_with("S ")
}

/// The record whose version byte is at `at`, and where it ends.
fn page(contents: &[u8], at: usize, edition: Edition) -> Option<(LibraryItem, usize)> {
    let mut r = Reader::new(contents, at, edition);
    if r.u8()? != edition.page {
        return None;
    }
    let stream = r.stream_name()?;
    // The label is decoded only once the record behind it checks out.
    let label_at = r.at();
    r.skip_string()?;
    let id = r.u32()?;
    let kind = r.u8()?;
    r.skip_string()?;
    r.expect(1)?;
    let (parent, _) = r.identity()?;
    let label = Reader::new(contents, label_at, edition).string()?;
    Some((LibraryItem { stream, label, id, kind, parent: Some(parent) }, r.at()))
}

/// Where the stage's properties start (its rectangle), when `Contents` holds them.
pub(crate) fn stage_at(contents: &[u8]) -> Option<usize> {
    contents.windows(AFTER_STAGE.len()).enumerate().filter(|(_, w)| *w == AFTER_STAGE).find_map(|(i, _)| {
        let at = i.checked_sub(AFTER_STAGE_AT)?;
        // Its left and top edges are 0, and its colour and the one after it opaque.
        let zero = |o: usize| contents.get(at + o..at + o + 4) == Some(&[0; 4]);
        let opaque = |o: usize| contents.get(at + o) == Some(&0xFF);
        (zero(0) && zero(8) && opaque(56) && opaque(60)).then_some(at)
    })
}
