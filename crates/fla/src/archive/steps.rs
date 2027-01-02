//! Flash 4 and 5's lists of actions, written out as script text (ADR 0147).
//!
//! Flash 5's Normal Mode kept each action as a type and its values. The author's own words are in
//! them (names, labels, conditions, expressions) and are copied as they stand; only the
//! punctuation around them is ours, so a rebuilt script says on its first line where it came from.
//! An action or a value not seen in a studied file is never guessed: it becomes a comment naming
//! its type and values, and is counted.

/// The first line of every rebuilt script.
const HEADING: &str = "// Rebuilt by AniCraft from Flash's list of actions.\n";
/// Deepest indent written, so a hostile list can't make text far larger than itself.
const MAX_INDENT: usize = 8;

/// A value of a listed action, as stored.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Arg {
    Word(u32),
    Text(String),
}

/// One listed action: its type and its values.
pub(super) type Step = (u32, Vec<Arg>);

/// What a step does to the blocks around it.
enum Line {
    Plain(String),
    Open(String),
    /// Closes a block and opens the next (`} else {`).
    Turn(String),
    Close,
    /// Not known, and whether it opens a block that a later step closes.
    Unknown { opens: bool },
}

/// The script for `steps`, and how many of them aren't known.
pub(super) fn script(steps: &[Step]) -> (String, usize) {
    let mut out = String::from(HEADING);
    let (mut depth, mut unknown) = (0usize, 0usize);
    for step in steps {
        let (text, before, after) = match line(step) {
            Line::Plain(s) => (s, depth, depth),
            Line::Open(s) => (format!("{s} {{"), depth, depth + 1),
            Line::Turn(s) => (format!("}} {s} {{"), depth.saturating_sub(1), depth.max(1)),
            Line::Close => ("}".to_string(), depth.saturating_sub(1), depth.saturating_sub(1)),
            Line::Unknown { opens } => {
                unknown += 1;
                let note = describe(step);
                if opens { (format!("{note}\n{{"), depth, depth + 1) } else { (note, depth, depth) }
            }
        };
        for part in text.split('\n') {
            out.push_str(&"    ".repeat(before.min(MAX_INDENT)));
            out.push_str(part);
            out.push('\n');
        }
        depth = after;
    }
    (out, unknown)
}

fn line((action, args): &Step) -> Line {
    use Arg::{Text, Word};
    match (action, args.as_slice()) {
        // No studied file goes to another scene by name, so how one is stored isn't known.
        (0x00, [Word(0), Word(kind), Text(scene), Text(frame), Word(play @ (0 | 1))]) if scene.is_empty() => match place(*kind, frame) {
            Some(at) => Line::Plain(format!("{}({at});", if *play == 1 { "gotoAndPlay" } else { "gotoAndStop" })),
            None => Line::Unknown { opens: false },
        },
        (0x01, _) => Line::Plain("play();".into()),
        (0x02, _) => Line::Plain("stop();".into()),
        (0x04, _) => Line::Plain("stopAllSounds();".into()),
        (0x0A, [Word(0), Text(scene), Text(frame), Word(kind)]) if scene.is_empty() => match place(*kind, frame) {
            Some(at) => Line::Open(format!("ifFrameLoaded ({at})")),
            None => Line::Unknown { opens: true },
        },
        (0x0B, [Word(0), Word(2), Word(0)]) => Line::Open("on (release)".into()),
        (0x0D, [Word(0), Word(1)]) => Line::Open("onClipEvent (load)".into()),
        (0x0F, [Word(0), Text(test)]) => Line::Open(format!("if ({})", one_line(test))),
        (0x10, _) => Line::Turn("else".into()),
        (0x11, [Word(0), Text(test)]) => Line::Turn(format!("else if ({})", one_line(test))),
        (0x18, [Word(0), Text(name), Word(0), Text(value), Word(expression @ (0 | 1))]) => {
            let value = if *expression == 1 { one_line(value) } else { quoted(value) };
            Line::Plain(format!("{} = {value};", one_line(name)))
        }
        (0x1C, [Word(0), Text(note)]) => Line::Plain(comment(note)),
        // Observed to compile to nothing when its one text is empty: a blank line of the list.
        // With anything in it, it stays unknown.
        (0x29, [Word(1), Text(line)]) if line.is_empty() => Line::Plain("// (An empty action in Flash's list.)".into()),
        (0x32, [Word(0), Text(target), Word(1)]) => Line::Open(format!("with ({})", one_line(target))),
        (0x0C | 0x0E | 0x12 | 0x13 | 0x33, _) => Line::Close,
        (0x11, _) => Line::Turn("else if (/* a condition AniCraft doesn't know */)".into()),
        (0x0A | 0x0B | 0x0D | 0x0F | 0x32, _) => Line::Unknown { opens: true },
        _ => Line::Unknown { opens: false },
    }
}

/// A frame as its number, its label or an expression.
fn place(kind: u32, frame: &str) -> Option<String> {
    match kind {
        0 if !frame.is_empty() && frame.bytes().all(|b| b.is_ascii_digit()) => Some(frame.to_string()),
        1 => Some(quoted(frame)),
        2 => Some(one_line(frame)),
        _ => None,
    }
}

fn quoted(s: &str) -> String {
    let s = s.replace('\\', "\\\\").replace('"', "\\\"").replace('\r', "\\r").replace('\n', "\\n");
    format!("\"{s}\"")
}

/// An expression on one line, as Flash's own field held it.
fn one_line(s: &str) -> String {
    s.replace(['\r', '\n'], " ")
}

fn comment(note: &str) -> String {
    let note = note.replace("\r\n", "\n").replace('\r', "\n");
    note.split('\n').map(|l| format!("// {l}")).collect::<Vec<_>>().join("\n")
}

fn describe((action, args): &Step) -> String {
    let values: Vec<String> = args
        .iter()
        .map(|a| match a {
            Arg::Word(w) => w.to_string(),
            Arg::Text(t) => quoted(t),
        })
        .collect();
    let values = if values.is_empty() { "none".to_string() } else { values.join(", ") };
    format!("// An action AniCraft doesn't know: type {action:#04x}, values {values}")
}
