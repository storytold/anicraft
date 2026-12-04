//! AniCraft SWF v10+ export (ADR 0135): a clean-room writer for Adobe's *SWF File Format
//! Specification v19* and the document-to-SWF mapping (shapes, symbols, tweens, masks, filters,
//! text, bitmaps and sound). Stage 2 (native AVM2) and Stage 3 (external AS3 compiler) land in
//! their own branches.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod cubic;
mod effects;
mod media;
mod shape;
mod text;
pub mod export;
pub mod writer;

pub use export::{ExportOptions, ExportReport, SwfExport, export};

#[cfg(test)]
mod tests;
#[cfg(test)]
mod reader;
