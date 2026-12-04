//! Text export: dynamic and input fields become `DefineEditText`. Static text is drawn as
//! vector outlines (the `TextBlock` already stores laid-out glyph outlines) and is handled by
//! the shape encoder in [`crate::export`].

use anicraft_doc::{LineType, TextAlign, TextBlock, TextKind};
use anicraft_geom::Rect;
use crate::writer::{px_to_twips, Writer};

fn twips(v: f32) -> i32 {
    px_to_twips(v)
}

/// `DefineEditText` (tag 37) body, without the tag header. `name` is the field's instance name.
/// Uses `HasFontClass` with the block's font family and `FontHeight` in twips, plus `HasLayout`
/// for alignment and leading (SWF v19 §11).
pub(crate) fn define_edit_text(char_id: u16, name: &str, text: &TextBlock) -> Vec<u8> {
    let field = text.field.as_ref();
    let has_text = !text.text.is_empty();
    let multiline = field.is_some_and(|f| f.lines.multiline());
    let word_wrap = multiline && text.width.is_some();
    let password = field.is_some_and(|f| f.lines == LineType::Password);
    let readonly = field.is_none_or(|f| f.kind != TextKind::Input);
    let border = field.is_some_and(|f| f.border);
    let max_length = field.and_then(|f| (f.max_chars > 0).then_some(f.max_chars));
    let font_class = if text.font.trim().is_empty() { "_sans" } else { text.font.trim() };
    let font_height = twips(text.size.clamp(1.0, 1024.0)).clamp(20, i32::from(u16::MAX)) as u16;
    let align_code: u8 = match text.align {
        TextAlign::Left => 0,
        TextAlign::Right => 1,
        TextAlign::Center => 2,
    };
    let leading = twips(text.line_spacing).clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;

    let mut w = Writer::new();
    w.u16(char_id);
    let b = Rect::new(0.0, 0.0, text.box_width.max(0.0), text.box_height.max(0.0));
    w.rect(twips(b.min.x), twips(b.max.x), twips(b.min.y), twips(b.max.y));
    w.bit(has_text);
    w.bit(word_wrap); // WordWrap
    w.bit(multiline);
    w.bit(password);
    w.bit(readonly);
    w.bit(true); // HasTextColor
    w.bit(max_length.is_some());
    w.bit(false); // HasFont
    w.bit(true); // HasFontClass
    w.bit(false); // AutoSize
    w.bit(true); // HasLayout
    w.bit(false); // NoSelect
    w.bit(border);
    w.bit(false); // WasStatic
    w.bit(false); // HTML
    w.bit(false); // UseOutlines
    w.string(font_class);
    w.u16(font_height);
    w.rgba(text.color);
    if let Some(n) = max_length {
        w.u16(n.clamp(0, u16::MAX as u32) as u16);
    }
    w.u8(align_code);
    w.u16(0); // LeftMargin
    w.u16(0); // RightMargin
    w.u16(0); // Indent
    w.i16(leading);
    w.string(name);
    if has_text {
        w.string(&text.text);
    }
    w.into_bytes()
}
