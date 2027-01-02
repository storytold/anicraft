//! Which layout a record stream uses: the version bytes Flash wrote at the head of every object,
//! and what differs between them (ADR 0147).
//!
//! Every `CPic*` object begins with a **base version**, and ends that common head with a **kind
//! byte** which is its own class's version. All the objects of one stream carry the same base
//! version (no exception seen), but the streams of one *file* may not:
//! Flash rewrote only the symbols that changed, so a file saved by a later version keeps older
//! streams beside its new ones. The layout is therefore a stream's, read from its page object,
//! never the file's.
//!
//! Learned from version bytes, stream lengths and the published SWFs of the same documents; the
//! product names are an inference from the files' dates and their SWF versions.
//!
//! ```text
//! base   product        page   layer  shape  frame  instance  text   bitmap  frame tail
//! 2      Flash MX 2004  05     0B     02     02     0E        0C     02      17
//! 4      Flash 8        07     0B     03     03     13        0D     02      18
//! 5      Flash CS3      07     0B     06     06     13        0D     02      1A
//! ```
//!
//! (CS3's shape, text and bitmap kinds weren't seen: its shape is taken to be its frame's, as in
//! every other version, the others Flash 8's.)

/// The classes with a common head.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Record {
    Page,
    Layer,
    Shape,
    Frame,
    Instance,
    Bitmap,
}

/// Flash 8's instance kind: the first with filters and a blend mode.
pub(crate) const INSTANCE_FLASH8: u8 = 0x13;
/// A stream's layout, by its base version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    base: u8,
}

impl Layout {
    /// The layout of base version `base`, when it is one that was seen.
    pub(crate) fn of(base: u8) -> Option<Layout> {
        matches!(base, 2 | 4 | 5).then_some(Layout { base })
    }

    pub(crate) fn base(self) -> u8 {
        self.base
    }

    /// The common head ends with a u16 before the kind byte (Flash 8 on).
    pub(crate) fn has_word(self) -> bool {
        self.base >= 4
    }

    /// Fills and strokes as Flash 8 stores them ([`crate::shape`]).
    pub(crate) fn shape_styles(self) -> crate::shape::Styles {
        if self.base >= 4 { crate::shape::Styles::Flash8 } else { crate::shape::Styles::Older }
    }

    /// The kind bytes a record of class `record` may end its head with.
    pub(crate) fn kinds(self, record: Record) -> &'static [u8] {
        match (self.base, record) {
            (2, Record::Shape | Record::Frame) => &[0x02],
            (2, Record::Page) => &[0x05],
            (2, Record::Instance) => &[0x0E],
            (5, Record::Shape | Record::Frame) => &[0x06],
            (_, Record::Page) => &[0x07],
            (_, Record::Layer) => &[0x0B],
            (_, Record::Shape | Record::Frame) => &[0x03],
            (_, Record::Instance) => &[INSTANCE_FLASH8],
            (_, Record::Bitmap) => &[0x02],
        }
    }

    /// The version bytes a keyframe's own fields may start with.
    pub(crate) fn frame_tails(self) -> &'static [u8] {
        match self.base {
            2 => &[0x17],
            4 => &[0x18],
            _ => &[0x1A],
        }
    }
}

/// The text layouts, by kind byte: Flash MX 2004, then Flash 8 to CS4.
pub(crate) const TEXT_MX2004: u8 = 0x0C;
pub(crate) const TEXT_FLASH8: u8 = 0x0D;

/// The `Contents` version bytes read: Flash MX 2004, 8 (to CS4) and CS3.
pub(crate) const CONTENTS_MX2004: u8 = 0x38;
pub(crate) const CONTENTS_FLASH8: u8 = 0x3F;
pub(crate) const CONTENTS_CS3: u8 = 0x43;

/// How one version's `Contents` stores the library: the version bytes and numbers its records
/// carry. Unlike item streams, `Contents` is always written whole, in one version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Edition {
    /// The version byte `Contents` starts with.
    pub(crate) contents: u8,
    /// The version byte of a page's or symbol's record (`CDocumentPage`).
    pub(crate) page: u8,
    /// The number the common settings behind an identity start with.
    pub(crate) settings: u32,
}

impl Edition {
    pub(crate) const FLASH8: Edition = Edition { contents: CONTENTS_FLASH8, page: 0x17, settings: 7 };

    /// The edition whose `Contents` starts with `version`, when it is one that was seen.
    pub(crate) fn of(version: u8) -> Option<Edition> {
        Some(match version {
            CONTENTS_MX2004 => Edition { contents: version, page: 0x16, settings: 5 },
            CONTENTS_FLASH8 => Edition::FLASH8,
            CONTENTS_CS3 => Edition { contents: version, page: 0x18, settings: 7 },
            _ => return None,
        })
    }

    /// ActionScript 3 came with CS3: every script before it is ActionScript 1 or 2.
    pub(crate) fn before_actionscript3(self) -> bool {
        self.contents < CONTENTS_FLASH8
    }
}
