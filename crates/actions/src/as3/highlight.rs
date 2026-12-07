//! Syntax colouring for the script editor: a tolerant scan of ActionScript source into spans of
//! keywords, built-in names, string literals, comments and numbers. Unlike [`super::lex`], it
//! never fails and never panics: whatever it can't read is [`Kind::Plain`], so every byte of the
//! text gets exactly one span and hostile input still colours what it can.
//!
//! The scan is deliberately separate from the parser's lexer. The parser needs exact token
//! values and stops at the first problem; the editor needs a colour for every character while
//! the script is half-typed, including an unclosed string or comment. Both use the same
//! identifier rules and the same reserved words, so what is a keyword here is a keyword there.
//!
//! The names are from the public ActionScript 3.0 language reference and from the subset
//! AniCraft runs (the module above): they are used nominatively, with no vendor code or data.

use super::lex::{ident_part, ident_start};

/// What a span of source text is shown as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Names, operators, punctuation and white space: the editor's text colour.
    Plain,
    /// A reserved word or an attribute (`if`, `var`, `public`, …).
    Keyword,
    /// A built-in type, function or known member (`MovieClip`, `trace`, `Event.CLICK`).
    Builtin,
    /// A string literal, including its quotes.
    String,
    /// A line or block comment, including its markers.
    Comment,
    /// A numeric literal.
    Number,
}

/// A byte range of the source and how it is coloured. Spans are in order, don't overlap and
/// together cover the whole source (an empty source has no spans).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub kind: Kind,
}

/// Every span of `src`, in order and covering all of it.
pub fn spans(src: &str) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    let mut at = 0;
    // Whether the last plain character was a `.`, so the next name is a member access.
    let mut member_next = false;
    while at < src.len() {
        let start = at;
        let rest = &src[at..];
        let c = rest.chars().next().unwrap_or('\0');
        let kind = if c == '/' && rest.as_bytes().get(1) == Some(&b'/') {
            at += 2;
            while at < src.len() {
                let d = src[at..].chars().next().unwrap_or('\0');
                if is_line_break(d) {
                    break;
                }
                at += d.len_utf8();
            }
            Kind::Comment
        } else if c == '/' && rest.as_bytes().get(1) == Some(&b'*') {
            at += 2;
            while at < src.len() {
                if src[at..].starts_with("*/") {
                    at += 2;
                    break;
                }
                at += src[at..].chars().next().map_or(1, char::len_utf8);
            }
            Kind::Comment
        } else if c == '"' || c == '\'' {
            at += c.len_utf8();
            while at < src.len() {
                let d = src[at..].chars().next().unwrap_or('\0');
                if d == '\\' {
                    at += 1;
                    if src[at..].starts_with("\r\n") {
                        at += 2;
                    } else if at < src.len() {
                        at += src[at..].chars().next().map_or(1, char::len_utf8);
                    }
                } else if d == c {
                    at += d.len_utf8();
                    break;
                } else if is_line_break(d) {
                    // A quote never closes across a line: leave the rest of the line plain, so
                    // half-typed text after it still reads normally.
                    break;
                } else {
                    at += d.len_utf8();
                }
            }
            Kind::String
        } else if c.is_ascii_digit() || (c == '.' && rest.as_bytes().get(1).is_some_and(u8::is_ascii_digit)) {
            at = number_end(src, at);
            Kind::Number
        } else if ident_start(c) {
            let from = at;
            at += c.len_utf8();
            while at < src.len() {
                let d = src[at..].chars().next().unwrap_or('\0');
                if !ident_part(d) {
                    break;
                }
                at += d.len_utf8();
            }
            let name = &src[from..at];
            let kind = if keyword(name) {
                Kind::Keyword
            } else if builtin(name) || (member_next && member(name)) {
                Kind::Builtin
            } else {
                Kind::Plain
            };
            member_next = false;
            kind
        } else {
            // Anything else is plain. A dot makes the next name a member; any other
            // non-space character ends that.
            if c == '.' {
                member_next = true;
            } else if !c.is_whitespace() {
                member_next = false;
            }
            at += c.len_utf8();
            Kind::Plain
        };
        push(&mut out, Span { start, end: at, kind });
    }
    out
}

/// Adds `span`, joining it to the previous one when both are plain, so long runs of names,
/// operators and white space stay one span.
fn push(out: &mut Vec<Span>, span: Span) {
    if span.start >= span.end {
        return;
    }
    if let Some(last) = out.last_mut()
        && last.kind == Kind::Plain
        && span.kind == Kind::Plain
        && last.end == span.start
    {
        last.end = span.end;
        return;
    }
    out.push(span);
}

fn is_line_break(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// The end of a numeric literal at `at`: decimal, hexadecimal (`0x`), a fraction and an
/// exponent, as far as it looks like a number. Never panics on malformed input; a trailing
/// `e` without digits stays outside the number.
fn number_end(src: &str, mut at: usize) -> usize {
    let bytes = src.as_bytes();
    if bytes.get(at) == Some(&b'0') && matches!(bytes.get(at + 1), Some(b'x' | b'X')) {
        at += 2;
        while bytes.get(at).is_some_and(u8::is_ascii_hexdigit) {
            at += 1;
        }
        return at;
    }
    let mut dot = false;
    while let Some(&b) = bytes.get(at) {
        if b.is_ascii_digit() {
            at += 1;
        } else if b == b'.' && !dot && bytes.get(at + 1) != Some(&b'.') {
            dot = true;
            at += 1;
        } else {
            break;
        }
    }
    if matches!(bytes.get(at), Some(b'e' | b'E')) {
        let mut j = at + 1;
        if matches!(bytes.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        if bytes.get(j).is_some_and(u8::is_ascii_digit) {
            at = j;
            while bytes.get(at).is_some_and(u8::is_ascii_digit) {
                at += 1;
            }
        }
    }
    at
}

/// A reserved word, an attribute or a contextual keyword of ActionScript 3.0.
fn keyword(s: &str) -> bool {
    super::parse::reserved(s) || super::parse::ATTRIBUTES.contains(&s) || matches!(s, "get" | "set" | "each")
}

/// A built-in type or global function, recognized wherever it stands.
fn builtin(s: &str) -> bool {
    BUILTINS.contains(&s)
}

/// A known member, recognized after a `.` so a variable named `x` stays plain.
fn member(s: &str) -> bool {
    MEMBERS.contains(&s)
}

/// Built-in types and global functions (public ActionScript 3.0 language reference).
const BUILTINS: &[&str] = &[
    "ArgumentError",
    "Array",
    "Bitmap",
    "BitmapData",
    "BitmapDataChannel",
    "BlendMode",
    "Boolean",
    "Camera",
    "Capabilities",
    "CapsStyle",
    "Class",
    "ColorTransform",
    "ContextMenu",
    "ContextMenuItem",
    "Date",
    "DefinitionError",
    "DisplayObject",
    "DisplayObjectContainer",
    "Error",
    "EvalError",
    "Event",
    "EventDispatcher",
    "EventPhase",
    "FileReference",
    "FileReferenceList",
    "FocusEvent",
    "Font",
    "FontStyle",
    "FontType",
    "Function",
    "Graphics",
    "GridFitType",
    "IEventDispatcher",
    "InteractiveObject",
    "JointStyle",
    "Keyboard",
    "KeyboardEvent",
    "LineScaleMode",
    "Loader",
    "LoaderContext",
    "LoaderInfo",
    "LocalConnection",
    "Math",
    "Matrix",
    "Matrix3D",
    "Microphone",
    "Mouse",
    "MouseEvent",
    "MovieClip",
    "Multitouch",
    "MultitouchInputMode",
    "Namespace",
    "NetConnection",
    "NetStream",
    "NetStatusEvent",
    "Number",
    "Object",
    "Orientation3D",
    "PerspectiveProjection",
    "Point",
    "ProgressEvent",
    "QName",
    "RangeError",
    "Rectangle",
    "ReferenceError",
    "RegExp",
    "Scene",
    "Security",
    "SecurityDomain",
    "SecurityError",
    "SecurityErrorEvent",
    "Shape",
    "SharedObject",
    "SimpleButton",
    "Socket",
    "Sound",
    "SoundChannel",
    "SoundLoaderContext",
    "SoundMixer",
    "SoundTransform",
    "Sprite",
    "Stage",
    "StageAlign",
    "StageDisplayState",
    "StageQuality",
    "StageScaleMode",
    "StaticText",
    "String",
    "SyntaxError",
    "System",
    "TextEvent",
    "TextField",
    "TextFieldAutoSize",
    "TextFormat",
    "TextFormatAlign",
    "TextLineMetrics",
    "Timer",
    "TimerEvent",
    "Transform",
    "TypeError",
    "URIError",
    "URLLoader",
    "URLRequest",
    "URLVariables",
    "Utils3D",
    "Vector",
    "Vector3D",
    "VerifyError",
    "Video",
    "XML",
    "XMLList",
    "XMLSocket",
    "addEventListener",
    "clearInterval",
    "clearTimeout",
    "describeType",
    "dispatchEvent",
    "escape",
    "escapeMultiByte",
    "fscommand",
    "getDefinitionByName",
    "getQualifiedClassName",
    "getQualifiedSuperclassName",
    "getTimer",
    "gotoAndPlay",
    "gotoAndStop",
    "int",
    "isFinite",
    "isNaN",
    "navigateToURL",
    "nextFrame",
    "nextScene",
    "parseFloat",
    "parseInt",
    "play",
    "prevFrame",
    "prevScene",
    "removeEventListener",
    "sendToURL",
    "setInterval",
    "setTimeout",
    "stop",
    "trace",
    "uint",
    "unescape",
    "unescapeMultiByte",
    "void",
];

/// Known members and event constants (public ActionScript 3.0 language reference), coloured
/// only after a `.`.
const MEMBERS: &[&str] = &[
    "ADDED",
    "ADDED_TO_STAGE",
    "ALT",
    "BACKSPACE",
    "CAPS_LOCK",
    "CHANGE",
    "CLICK",
    "COMPLETE",
    "CONTROL",
    "DELETE",
    "DOUBLE_CLICK",
    "DOWN",
    "E",
    "END",
    "ENTER",
    "ENTER_FRAME",
    "ESCAPE",
    "EXIT_FRAME",
    "HOME",
    "IO_ERROR",
    "KEY_DOWN",
    "KEY_UP",
    "LEFT",
    "LN10",
    "LN2",
    "LOG10E",
    "LOG2E",
    "MOUSE_DOWN",
    "MOUSE_MOVE",
    "MOUSE_OUT",
    "MOUSE_OVER",
    "MOUSE_UP",
    "NUM_LOCK",
    "OPEN",
    "PAGE_DOWN",
    "PAGE_UP",
    "PI",
    "PROGRESS",
    "REMOVED",
    "REMOVED_FROM_STAGE",
    "RENDER",
    "RIGHT",
    "ROLL_OUT",
    "ROLL_OVER",
    "SECURITY_ERROR",
    "SHIFT",
    "SPACE",
    "SQRT1_2",
    "SQRT2",
    "TAB",
    "TIMER",
    "TIMER_COMPLETE",
    "UP",
    "abs",
    "addChild",
    "addChildAt",
    "alpha",
    "appendText",
    "atan2",
    "ceil",
    "charAt",
    "charCode",
    "charCodeAt",
    "concat",
    "contains",
    "cos",
    "currentFrame",
    "currentFrameLabel",
    "currentLabel",
    "currentLabels",
    "currentTarget",
    "delta",
    "dispatchEvent",
    "eventPhase",
    "exp",
    "floor",
    "framesLoaded",
    "getChildAt",
    "getChildByName",
    "getChildIndex",
    "getLineLength",
    "getLineText",
    "gotoAndPlay",
    "gotoAndStop",
    "hasEventListener",
    "height",
    "hitTestObject",
    "hitTestPoint",
    "htmlText",
    "indexOf",
    "join",
    "keyCode",
    "keyLocation",
    "lastIndexOf",
    "length",
    "log",
    "match",
    "max",
    "maxChars",
    "min",
    "mouseX",
    "mouseY",
    "name",
    "nextFrame",
    "nextScene",
    "numChildren",
    "numLines",
    "parent",
    "parseFloat",
    "parseInt",
    "play",
    "pop",
    "pow",
    "prevFrame",
    "prevScene",
    "push",
    "random",
    "removeChild",
    "removeChildAt",
    "replace",
    "restrict",
    "reverse",
    "root",
    "rotation",
    "rotationX",
    "rotationY",
    "rotationZ",
    "round",
    "scaleX",
    "scaleY",
    "scaleZ",
    "search",
    "setChildIndex",
    "shift",
    "sin",
    "slice",
    "sort",
    "splice",
    "split",
    "sqrt",
    "stage",
    "startDrag",
    "stop",
    "stopDrag",
    "substr",
    "substring",
    "swapChildren",
    "tan",
    "target",
    "text",
    "toLowerCase",
    "toString",
    "toUpperCase",
    "totalFrames",
    "unshift",
    "visible",
    "width",
    "willTrigger",
    "x",
    "y",
];

#[cfg(test)]
mod tests {
    use super::{Kind, Span, spans};

    fn coloured(src: &str) -> Vec<(Kind, &str)> {
        spans(src).into_iter().filter(|s| s.kind != Kind::Plain).map(|s| (s.kind, &src[s.start..s.end])).collect()
    }

    /// Every span starts where the last ended, lies on character boundaries and together they
    /// cover `src` exactly. This is the property the editor's layout relies on.
    fn assert_covers(src: &str, spans: &[Span]) {
        let mut at = 0;
        for s in spans {
            assert_eq!(s.start, at, "{src:?}: spans meet, {s:?}");
            assert!(s.end > s.start, "{src:?}: no empty span, {s:?}");
            assert!(src.is_char_boundary(s.start) && src.is_char_boundary(s.end), "{src:?}: char boundary, {s:?}");
            at = s.end;
        }
        assert_eq!(at, src.len(), "{src:?}: every byte is covered");
    }

    #[test]
    fn kinds_are_told_apart() {
        let src = "var score:int = 0; // count\n/* one */ trace(\"Score: \" + score);\nhero.alpha = 1.5;";
        assert_eq!(
            coloured(src),
            [
                (Kind::Keyword, "var"),
                (Kind::Builtin, "int"),
                (Kind::Number, "0"),
                (Kind::Comment, "// count"),
                (Kind::Comment, "/* one */"),
                (Kind::Builtin, "trace"),
                (Kind::String, "\"Score: \""),
                (Kind::Builtin, "alpha"),
                (Kind::Number, "1.5"),
            ]
        );
        assert_covers(src, &spans(src));
    }

    #[test]
    fn a_variable_named_like_a_member_stays_plain() {
        assert_eq!(coloured("var x:int = 1;"), [(Kind::Keyword, "var"), (Kind::Builtin, "int"), (Kind::Number, "1")]);
        assert_eq!(coloured("hero.x = 2;"), [(Kind::Builtin, "x"), (Kind::Number, "2")]);
        assert_eq!(coloured("Event.ENTER_FRAME"), [(Kind::Builtin, "Event"), (Kind::Builtin, "ENTER_FRAME")]);
        // A name after a dot that isn't known stays plain, as do names of our own.
        assert!(coloured("hero.custom").is_empty());
    }

    #[test]
    fn comments_and_strings_do_not_swallow_each_other() {
        assert_eq!(coloured("'// not a comment'"), [(Kind::String, "'// not a comment'")]);
        assert_eq!(coloured("\"/* not a comment */\""), [(Kind::String, "\"/* not a comment */\"")]);
        assert_eq!(coloured("// a 'quote'"), [(Kind::Comment, "// a 'quote'")]);
        assert_eq!(coloured("\"a \\\" quote\""), [(Kind::String, "\"a \\\" quote\"")]);
        assert_eq!(coloured("'a \\' quote'"), [(Kind::String, "'a \\' quote'")]);
    }

    #[test]
    fn a_half_typed_line_colours_what_it_can() {
        // An unclosed string stops at the line end, so the rest of the script is not painted as
        // string; an unclosed block comment runs to the end, as it does in the language.
        let src = "trace(\"oops);\nvar n:int = 1;";
        assert_eq!(
            coloured(src),
            [(Kind::Builtin, "trace"), (Kind::String, "\"oops);"), (Kind::Keyword, "var"), (Kind::Builtin, "int"), (Kind::Number, "1")]
        );
        let src = "/* never closed\nvar n = 1;";
        assert_eq!(coloured(src), [(Kind::Comment, src)]);
        assert_covers(src, &spans(src));
    }

    #[test]
    fn numbers_stay_whole_or_leave_what_they_cannot_read() {
        assert_eq!(coloured("0x1f + 2.5e-3"), [(Kind::Number, "0x1f"), (Kind::Number, "2.5e-3")]);
        // The second dot starts a fraction, which is a number on its own here.
        assert_eq!(coloured("1..2"), [(Kind::Number, "1"), (Kind::Number, ".2")]);
        // A malformed exponent is a number and a plain name, never a panic or a missing span.
        let src = "1e + .5";
        assert_eq!(coloured(src), [(Kind::Number, "1"), (Kind::Number, ".5")]);
        assert_covers(src, &spans(src));
    }

    #[test]
    fn hostile_input_never_panics_and_stays_covered() {
        let cases = [
            "",
            "\0",
            "\"",
            "'",
            "\\",
            "/*",
            "//",
            "0x",
            "1e",
            "1e+",
            ".",
            "..",
            "\r\n",
            "\u{2028}\u{2029}",
            "/* \0 */",
            "\"\\",
            "\"\\\n\"",
            "💥 /* 💥 */ 💥",
            "var \u{0}int = 0;",
        ];
        for src in cases {
            let spans = spans(src);
            assert_covers(src, &spans);
        }
        let repeated = ["/*".repeat(1_000), "\"".repeat(1_000), "\\".repeat(1_000), (0u8..=127).map(char::from).collect::<String>()];
        for src in &repeated {
            let spans = spans(src);
            assert_covers(src, &spans);
        }
    }

    #[test]
    fn escaped_crlf_keeps_string_closed() {
        let src = "\"a\\\r\nb\"; var x = 1;";
        let spans = spans(src);
        assert_covers(src, &spans);
        assert_eq!(coloured(src), [(Kind::String, "\"a\\\r\nb\""), (Kind::Keyword, "var"), (Kind::Number, "1")]);
    }
}
