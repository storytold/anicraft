//! Tests for `.fla` archives whose end record overstates the size of the central directory (#356).
//!
//! Flash CS5 to Animate write the end-of-central-directory record with a directory size larger
//! than the directory is whenever `mimetype` isn't the archive's first entry: larger by exactly
//! that entry's record (46 bytes and its 8-byte name). The shared reader (`craft-xfl`) opens such
//! files (storytold/craft-libs#1986), and still refuses an archive whose directory is damaged.

use crate::zip::pack::{Raw, write};
use anicraft_text::Fonts;

/// The end record without its comment.
const END_LEN: usize = 22;

const DOC: &str = r#"<DOMDocument xmlns="http://ns.adobe.com/xfl/2008/" width="320" height="240" frameRate="24"><timelines><DOMTimeline name="Scene 1"><layers><DOMLayer name="Layer 1"><frames><DOMFrame index="0" duration="12"><elements/></DOMFrame></frames></DOMLayer></layers></DOMTimeline></timelines></DOMDocument>"#;

fn u32_at(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}

/// An archive as Flash writes one: the document first, `mimetype` last.
fn fla() -> Vec<u8> {
    write(&[Raw::new("DOMDocument.xml", DOC.as_bytes(), true), Raw::new("demo.xfl", b"PROXY-CS5", false), Raw::new("mimetype", b"application/vnd.adobe.xfl", false)], false)
}

/// The same with the end record's directory size `by` bytes off.
fn overstated(by: i64) -> Vec<u8> {
    let mut z = fla();
    let end = z.len() - END_LEN;
    let size = i64::from(u32_at(&z, end + 12)) + by;
    z[end + 12..end + 16].copy_from_slice(&u32::try_from(size).unwrap().to_le_bytes());
    z
}

fn open(z: &[u8]) -> Result<anicraft_doc::Document, String> {
    crate::import_fla_with_fonts(z, &Fonts::from_faces(Vec::new())).map(|(d, _)| d).map_err(|e| e.to_string())
}

/// #356, #385: Flash's end record says the directory is 54 bytes (the `mimetype` entry's
/// record) longer than it is. The file opens, exactly as the same file with the right size.
#[test]
fn a_fla_whose_end_record_overstates_the_directory_opens() {
    let good = open(&fla()).unwrap();
    for by in [54, 1, 46, 60_000] {
        let doc = open(&overstated(by)).unwrap_or_else(|e| panic!("+{by}: {e}"));
        assert!(doc == good, "+{by}: the same document");
        assert_eq!((doc.stage.width, doc.stage.height), (320, 240));
    }
    // With a comment after the end record too.
    let mut z = overstated(54);
    let end = z.len() - END_LEN;
    z[end + 20..end + 22].copy_from_slice(&5u16.to_le_bytes());
    z.extend_from_slice(b"hello");
    assert!(open(&z).unwrap() == good);
}

/// A directory that doesn't hold exactly the entries counted, or doesn't end at the record, is
/// still refused.
#[test]
fn real_damage_is_still_refused() {
    // A byte lost from the directory: its entries no longer end at the record.
    let mut z = overstated(54);
    let end = z.len() - END_LEN;
    z.remove(end - 1);
    assert!(open(&z).is_err());
    // One entry more counted than there is.
    let mut z = overstated(54);
    let end = z.len() - END_LEN;
    for at in [end + 8, end + 10] {
        z[at..at + 2].copy_from_slice(&4u16.to_le_bytes());
    }
    assert!(open(&z).is_err());
    // A directory offset inside the directory.
    let mut z = overstated(54);
    let end = z.len() - END_LEN;
    let offset = u32_at(&z, end + 16) + 3;
    z[end + 16..end + 20].copy_from_slice(&offset.to_le_bytes());
    assert!(open(&z).is_err());
}

/// Every cut and every single flipped byte of such a file: an error or a document, never a panic.
#[test]
fn damaged_overstated_archives_never_panic() {
    let z = overstated(54);
    for cut in 0..z.len() {
        let _ = open(&z[..cut]);
    }
    let dir = u32_at(&z, z.len() - END_LEN + 16) as usize;
    for at in dir..z.len() {
        for bit in [0x01, 0x80, 0xff] {
            let mut d = z.clone();
            d[at] ^= bit;
            let _ = open(&d);
        }
    }
}
