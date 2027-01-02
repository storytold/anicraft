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
//! 1      Flash 4        02     08     02     02     07        ·      01      12
//! 1      Flash 5        03     08     02     02     08        05     01      15
//! 1      Flash MX       03     0A     02     02     0A        09     01      16
//! 2      Flash MX 2004  05     0B     02     02     0E        0C     02      17
//! 4      Flash 8        07     0B     03     03     13        0D     02      18
//! 5      Flash CS3      07     0B     06     06     13        0D     02      1A
//! ```
//!
//! (`·`: not seen, so refused. CS3's shape, text and bitmap kinds weren't seen either: its shape
//! is taken to be its frame's, as in every other version, the others Flash 8's.)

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

/// The last kind of layer and instance record that stores its action settings and layer
/// relations the older way (Flash MX and before).
pub(crate) const INSTANCE_MX: u8 = 0x0A;
/// Flash 5's instance kind, which holds eleven more bytes.
pub(crate) const INSTANCE_FLASH5: u8 = 0x08;
/// Flash 8's instance kind: the first with filters and a blend mode.
pub(crate) const INSTANCE_FLASH8: u8 = 0x13;
/// The layer kind of Flash 4 and 5, which names a guide and a mask parent apart.
pub(crate) const LAYER_FLASH5: u8 = 0x08;

/// A stream's layout, by its base version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    base: u8,
}

impl Layout {
    /// The layout of base version `base`, when it is one that was seen.
    pub(crate) fn of(base: u8) -> Option<Layout> {
        matches!(base, 1 | 2 | 4 | 5).then_some(Layout { base })
    }

    pub(crate) fn base(self) -> u8 {
        self.base
    }

    /// The common head ends with a u16 before the kind byte (Flash 8 on).
    pub(crate) fn has_word(self) -> bool {
        self.base >= 4
    }

    /// Strings are UTF-16 (Flash MX 2004 on); before, 8-bit in the author's code page.
    pub(crate) fn wide(self) -> bool {
        self.base >= 2
    }

    /// Fills and strokes as Flash 8 stores them ([`crate::shape`]).
    pub(crate) fn shape_styles(self) -> crate::shape::Styles {
        if self.base >= 4 { crate::shape::Styles::Flash8 } else { crate::shape::Styles::Older }
    }

    /// The kind bytes a record of class `record` may end its head with.
    pub(crate) fn kinds(self, record: Record) -> &'static [u8] {
        match (self.base, record) {
            (1, Record::Page) => &[0x02, 0x03],
            (1, Record::Layer) => &[LAYER_FLASH5, 0x0A],
            (1, Record::Instance) => &[0x07, INSTANCE_FLASH5, INSTANCE_MX],
            (1, Record::Bitmap) => &[0x01],
            (1 | 2, Record::Shape | Record::Frame) => &[0x02],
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
            1 => &[0x12, 0x15, 0x16],
            2 => &[0x17],
            4 => &[0x18],
            _ => &[0x1A],
        }
    }
}

/// The text layouts, by kind byte: Flash 5, MX, MX 2004, then Flash 8 to CS4.
pub(crate) const TEXT_FLASH5: u8 = 0x05;
pub(crate) const TEXT_MX: u8 = 0x09;
pub(crate) const TEXT_MX2004: u8 = 0x0C;
pub(crate) const TEXT_FLASH8: u8 = 0x0D;

/// The `Contents` version bytes read: Flash 4, 5, MX, MX 2004, 8 (to CS4) and CS3.
pub(crate) const CONTENTS_FLASH4: u8 = 0x1B;
pub(crate) const CONTENTS_FLASH5: u8 = 0x20;
pub(crate) const CONTENTS_MX: u8 = 0x29;
pub(crate) const CONTENTS_MX2004: u8 = 0x38;
pub(crate) const CONTENTS_FLASH8: u8 = 0x3F;
pub(crate) const CONTENTS_CS3: u8 = 0x43;

/// 8-bit characters as Windows code page 1252, what Flash wrote on a Western Windows (a
/// document from a Mac or another code page shows its accented letters wrong: nothing in the
/// file says which it was).
pub(crate) fn ansi(bytes: &[u8]) -> String {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž', '\u{8F}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}', 'ž', 'Ÿ',
    ];
    bytes.iter().map(|&b| usize::from(b).checked_sub(0x80).and_then(|i| HIGH.get(i)).copied().unwrap_or(char::from(b))).collect()
}

/// How one version's `Contents` stores the library: the version bytes and numbers its records
/// carry. Unlike item streams, `Contents` is always written whole, in one version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Edition {
    /// The version byte `Contents` starts with.
    pub(crate) contents: u8,
    /// The version byte of a page's or symbol's record (`CDocumentPage`).
    pub(crate) page: u8,
    /// The version byte of a bitmap's or sound's record.
    pub(crate) media: u8,
    /// The number an identity block starts with.
    pub(crate) identity: u32,
    /// The number before a folder's name.
    pub(crate) folder: u32,
    /// The number the common settings behind an identity start with (`None`: Flash 4, which
    /// has none).
    pub(crate) settings: Option<u32>,
    /// Strings are UTF-16.
    pub(crate) wide: bool,
}

impl Edition {
    pub(crate) const FLASH8: Edition = Edition { contents: CONTENTS_FLASH8, page: 0x17, media: 0x06, identity: 6, folder: 4, settings: Some(7), wide: true };

    /// The edition whose `Contents` starts with `version`, when it is one that was seen.
    pub(crate) fn of(version: u8) -> Option<Edition> {
        let older = Edition { contents: version, page: 0x08, media: 0x04, identity: 4, folder: 3, settings: None, wide: false };
        Some(match version {
            CONTENTS_FLASH4 => older,
            CONTENTS_FLASH5 => Edition { page: 0x0C, media: 0x05, identity: 5, settings: Some(0), ..older },
            CONTENTS_MX => Edition { page: 0x11, media: 0x05, identity: 5, settings: Some(3), ..older },
            CONTENTS_MX2004 => Edition { contents: version, page: 0x16, settings: Some(5), ..Edition::FLASH8 },
            CONTENTS_FLASH8 => Edition::FLASH8,
            CONTENTS_CS3 => Edition { contents: version, page: 0x18, ..Edition::FLASH8 },
            _ => return None,
        })
    }

    /// ActionScript 3 came with CS3: every script before it is ActionScript 1 or 2.
    pub(crate) fn before_actionscript3(self) -> bool {
        self.contents < CONTENTS_FLASH8
    }
}
