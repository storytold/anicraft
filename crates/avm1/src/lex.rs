//! Clean-room lexer for ActionScript 1.0 & 2.0.

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Number(f64),
    Str(String),
    Ident(String),
    // Punctuation
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Semi,
    Comma,
    Dot,
    Colon,
    Question,
    // Operators
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    PlusPlus,
    MinusMinus,
    Eq,
    EqEq,
    EqEqEq,
    Bang,
    BangEq,
    BangEqEq,
    Lt,
    Le,
    Gt,
    Ge,
    Amp,
    AmpAmp,
    Pipe,
    PipePipe,
    Caret,
    Tilde,
    Shl,
    Shr,
    Ushr,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq,
    AmpEq,
    PipeEq,
    CaretEq,
    ShlEq,
    ShrEq,
    UshrEq,
    Eof,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub kind: Tok,
    pub line: usize,
}

pub fn tokenize(src: &str) -> Result<Vec<Token>, String> {
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    let bytes = src.as_bytes();
    let mut i = 0usize;
    let mut line = 1usize;
    let mut out = Vec::new();

    while i < bytes.len() {
        let b = bytes[i];
        match b {
            b' ' | b'\t' | 0x0b | 0x0c => {
                i += 1;
            }
            b'\n' => {
                line += 1;
                i += 1;
            }
            b'\r' => {
                line += 1;
                i += 1;
                if i < bytes.len() && bytes[i] == b'\n' {
                    i += 1;
                }
            }
            // Preprocessor directive like `#include "..."` or `#initclip` / `#endinitclip`
            b'#' => {
                while i < bytes.len() && bytes[i] != b'\n' && bytes[i] != b'\r' {
                    i += 1;
                }
            }
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'/' => {
                i += 2;
                while i < bytes.len() && bytes[i] != b'\n' && bytes[i] != b'\r' {
                    i += 1;
                }
            }
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'*' => {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    if bytes[i] == b'\n' || bytes[i] == b'\r' {
                        line += 1;
                    }
                    i += 1;
                }
                i = (i + 2).min(bytes.len());
            }
            b'"' | b'\'' => {
                let quote = b;
                i += 1;
                let mut s = String::new();
                while i < bytes.len() && bytes[i] != quote {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        i += 1;
                        match bytes[i] {
                            b'n' => s.push('\n'),
                            b'r' => s.push('\r'),
                            b't' => s.push('\t'),
                            b'\\' => s.push('\\'),
                            b'"' => s.push('"'),
                            b'\'' => s.push('\''),
                            b'0' => s.push('\0'),
                            other => s.push(other as char),
                        }
                        i += 1;
                    } else {
                        let ch = src[i..].chars().next().unwrap_or('\0');
                        if ch == '\n' || ch == '\r' {
                            line += 1;
                        }
                        s.push(ch);
                        i += ch.len_utf8();
                    }
                }
                if i < bytes.len() {
                    i += 1; // closing quote
                }
                out.push(Token { kind: Tok::Str(s), line });
            }
            b'0'..=b'9' => {
                let start = i;
                if b == b'0' && i + 1 < bytes.len() && (bytes[i + 1] == b'x' || bytes[i + 1] == b'X') {
                    i += 2;
                    while i < bytes.len() && bytes[i].is_ascii_hexdigit() {
                        i += 1;
                    }
                    let hex = &src[start + 2..i];
                    let val = u64::from_str_radix(hex, 16).unwrap_or(0) as f64;
                    out.push(Token { kind: Tok::Number(val), line });
                } else {
                    while i < bytes.len() && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                    if i < bytes.len() && bytes[i] == b'.' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit() {
                        i += 1;
                        while i < bytes.len() && bytes[i].is_ascii_digit() {
                            i += 1;
                        }
                    }
                    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
                        i += 1;
                        if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
                            i += 1;
                        }
                        while i < bytes.len() && bytes[i].is_ascii_digit() {
                            i += 1;
                        }
                    }
                    let val: f64 = src[start..i].parse().unwrap_or(0.0);
                    out.push(Token { kind: Tok::Number(val), line });
                }
            }
            b'.' if i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit() => {
                let start = i;
                i += 1;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                let val: f64 = src[start..i].parse().unwrap_or(0.0);
                out.push(Token { kind: Tok::Number(val), line });
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'$' => {
                let start = i;
                i += 1;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'$') {
                    i += 1;
                }
                out.push(Token { kind: Tok::Ident(src[start..i].to_string()), line });
            }
            _ => {
                let rest = &bytes[i..];
                let (kind, len) = if rest.starts_with(b">>>=") {
                    (Tok::UshrEq, 4)
                } else if rest.starts_with(b">>>") {
                    (Tok::Ushr, 3)
                } else if rest.starts_with(b"<<=") {
                    (Tok::ShlEq, 3)
                } else if rest.starts_with(b">>=") {
                    (Tok::ShrEq, 3)
                } else if rest.starts_with(b"===") {
                    (Tok::EqEqEq, 3)
                } else if rest.starts_with(b"!==") {
                    (Tok::BangEqEq, 3)
                } else if rest.starts_with(b"++") {
                    (Tok::PlusPlus, 2)
                } else if rest.starts_with(b"--") {
                    (Tok::MinusMinus, 2)
                } else if rest.starts_with(b"==") {
                    (Tok::EqEq, 2)
                } else if rest.starts_with(b"!=") {
                    (Tok::BangEq, 2)
                } else if rest.starts_with(b"<=") {
                    (Tok::Le, 2)
                } else if rest.starts_with(b">=") {
                    (Tok::Ge, 2)
                } else if rest.starts_with(b"&&") {
                    (Tok::AmpAmp, 2)
                } else if rest.starts_with(b"||") {
                    (Tok::PipePipe, 2)
                } else if rest.starts_with(b"<<") {
                    (Tok::Shl, 2)
                } else if rest.starts_with(b">>") {
                    (Tok::Shr, 2)
                } else if rest.starts_with(b"+=") {
                    (Tok::PlusEq, 2)
                } else if rest.starts_with(b"-=") {
                    (Tok::MinusEq, 2)
                } else if rest.starts_with(b"*=") {
                    (Tok::StarEq, 2)
                } else if rest.starts_with(b"/=") {
                    (Tok::SlashEq, 2)
                } else if rest.starts_with(b"%=") {
                    (Tok::PercentEq, 2)
                } else if rest.starts_with(b"&=") {
                    (Tok::AmpEq, 2)
                } else if rest.starts_with(b"|=") {
                    (Tok::PipeEq, 2)
                } else if rest.starts_with(b"^=") {
                    (Tok::CaretEq, 2)
                } else {
                    match b {
                        b'(' => (Tok::LParen, 1),
                        b')' => (Tok::RParen, 1),
                        b'{' => (Tok::LBrace, 1),
                        b'}' => (Tok::RBrace, 1),
                        b'[' => (Tok::LBracket, 1),
                        b']' => (Tok::RBracket, 1),
                        b';' => (Tok::Semi, 1),
                        b',' => (Tok::Comma, 1),
                        b'.' => (Tok::Dot, 1),
                        b':' => (Tok::Colon, 1),
                        b'?' => (Tok::Question, 1),
                        b'+' => (Tok::Plus, 1),
                        b'-' => (Tok::Minus, 1),
                        b'*' => (Tok::Star, 1),
                        b'/' => (Tok::Slash, 1),
                        b'%' => (Tok::Percent, 1),
                        b'=' => (Tok::Eq, 1),
                        b'!' => (Tok::Bang, 1),
                        b'<' => (Tok::Lt, 1),
                        b'>' => (Tok::Gt, 1),
                        b'&' => (Tok::Amp, 1),
                        b'|' => (Tok::Pipe, 1),
                        b'^' => (Tok::Caret, 1),
                        b'~' => (Tok::Tilde, 1),
                        _ => return Err(format!("line {line}: unexpected character '{}'", b as char)),
                    }
                };
                out.push(Token { kind, line });
                i += len;
            }
        }
    }
    out.push(Token { kind: Tok::Eof, line });
    Ok(out)
}
