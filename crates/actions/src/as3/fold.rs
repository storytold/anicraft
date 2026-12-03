//! Foldable regions and bracket pairs in a script, for the editor's folding margin and the
//! caret's bracket match.
//!
//! A tolerant scan, like [`super::highlight`]: it never fails and never panics, and whatever it
//! can't read (an unclosed string or comment, a stray closer) is simply left out. Braces and
//! brackets inside string literals and comments never count, so a `{` in `trace("{")` opens no
//! block. Lines are 1-based, as the editor shows them; positions in [`Bracket`] are 0-based
//! character offsets, as the caret keeps them.
//!
//! What folds: a `{ … }` block, a `/* … */` comment and a `[ … ]` array over more than one line.
//! A region that opens and closes on one line is not foldable, as folding it would hide nothing.

use std::cmp::Reverse;

/// A foldable region: 1-based line numbers, both ends included. `start` is the line with the
/// opening brace or comment marker, `end` the line with the closer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Fold {
    pub start: u32,
    pub end: u32,
}

impl Fold {
    /// How many lines the region holds (at least 2: single-line regions don't fold).
    pub fn lines(self) -> u32 {
        self.end.saturating_sub(self.start).saturating_add(1)
    }
}

/// A matched pair of brackets: 0-based character offsets of the opener and the closer, and the
/// opener's character (`(` `[` or `{`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bracket {
    pub open: usize,
    pub close: usize,
    pub kind: char,
}

/// Everything one scan finds: the foldable regions and the matched bracket pairs, each sorted
/// (regions by opening line, pairs by opening position).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Structure {
    pub folds: Vec<Fold>,
    pub brackets: Vec<Bracket>,
}

/// The foldable regions and bracket pairs of `src`.
pub fn structure(src: &str) -> Structure {
    let mut scan = Scan { src, at: 0, ch: 0, line: 1 };
    let mut stack: Vec<(char, usize, u32)> = Vec::new();
    let mut out = Structure::default();
    while let Some(c) = scan.peek() {
        // A line comment runs to the end of its line; nothing in it opens anything.
        if c == '/' && scan.peek2() == Some('/') {
            scan.bump();
            scan.bump();
            while let Some(d) = scan.peek() {
                if is_line_break(d) {
                    break;
                }
                scan.bump();
            }
            continue;
        }
        // A block comment is a fold of its own when it spans lines.
        if c == '/' && scan.peek2() == Some('*') {
            let start = scan.line;
            scan.bump();
            scan.bump();
            let mut closed = false;
            while let Some(d) = scan.peek() {
                if d == '*' && scan.peek2() == Some('/') {
                    scan.bump();
                    scan.bump();
                    closed = true;
                    break;
                }
                scan.bump();
            }
            if closed && scan.line > start {
                out.folds.push(Fold { start, end: scan.line });
            }
            continue;
        }
        // A string literal: its brackets are text, not structure. An unclosed one stops at the
        // line end, as it does in the language and in the highlighter.
        if c == '"' || c == '\'' {
            let quote = c;
            scan.bump();
            while let Some(d) = scan.peek() {
                if d == '\\' {
                    scan.bump();
                    scan.bump();
                } else if d == quote {
                    scan.bump();
                    break;
                } else if is_line_break(d) {
                    break;
                } else {
                    scan.bump();
                }
            }
            continue;
        }
        match c {
            '(' | '[' | '{' => {
                stack.push((c, scan.ch, scan.line));
                scan.bump();
            }
            ')' | ']' | '}' => {
                let opener = match c {
                    ')' => '(',
                    ']' => '[',
                    _ => '{',
                };
                if stack.last().is_some_and(|(open, _, _)| *open == opener)
                    && let Some((kind, open, open_line)) = stack.pop()
                {
                    out.brackets.push(Bracket { open, close: scan.ch, kind });
                    // Braces and brackets fold; parentheses never do, as a call split over lines
                    // gains nothing from hiding its arguments.
                    if matches!(c, '}' | ']') && scan.line > open_line {
                        out.folds.push(Fold { start: open_line, end: scan.line });
                    }
                }
                scan.bump();
            }
            _ => {
                scan.bump();
            }
        }
    }
    out.folds.sort();
    out.brackets.sort_by_key(|b| b.open);
    out
}

/// The foldable regions of `src`, sorted.
pub fn folds(src: &str) -> Vec<Fold> {
    structure(src).folds
}

/// The innermost foldable region holding 1-based `line`, from a list already sorted or not:
/// the shortest span wins, and of two the same length the later start (the block written last).
pub fn enclosing_in(folds: &[Fold], line: u32) -> Option<Fold> {
    folds.iter().copied().filter(|f| f.start <= line && line <= f.end).min_by_key(|f| (f.lines(), Reverse(f.start)))
}

/// The innermost foldable region of `src` holding 1-based `line`.
pub fn enclosing(src: &str, line: u32) -> Option<Fold> {
    enclosing_in(&folds(src), line)
}

/// The pair a caret at 0-based character `caret` is beside: the bracket just after it, or the
/// one just before it. A caret in the middle of a word or line is next to nothing.
pub fn bracket_at(src: &str, caret: usize) -> Option<Bracket> {
    let chars: Vec<char> = src.chars().collect();
    let at = |i: usize| chars.get(i).copied().filter(|c| "()[]{}".contains(*c));
    let near = at(caret).map(|_| caret).or_else(|| caret.checked_sub(1).and_then(|i| at(i).map(|_| i)))?;
    let s = structure(src);
    s.brackets.iter().copied().find(|b| b.open == near || b.close == near)
}

/// A scanned position: a byte index `at`, the 0-based character index `ch` and the 1-based line.
struct Scan<'a> {
    src: &'a str,
    at: usize,
    ch: usize,
    line: u32,
}

impl Scan<'_> {
    fn peek(&self) -> Option<char> {
        self.src.get(self.at..)?.chars().next()
    }

    fn peek2(&self) -> Option<char> {
        let mut chars = self.src.get(self.at..)?.chars();
        chars.next();
        chars.next()
    }

    /// Consumes one character, keeping the character and line counts.
    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.at += c.len_utf8();
        self.ch += 1;
        if c == '\n' {
            self.line = self.line.saturating_add(1);
        }
        Some(c)
    }
}

/// A line break as the highlighter counts them; only `\n` starts a new editor line, so a lone
/// `\r` ends a string or comment without moving the line count.
fn is_line_break(c: char) -> bool {
    matches!(c, '\n' | '\r')
}

#[cfg(test)]
mod tests {
    use super::{Bracket, Fold, bracket_at, enclosing, folds, structure};

    fn region(start: u32, end: u32) -> Fold {
        Fold { start, end }
    }

    #[test]
    fn braces_arrays_and_block_comments_fold_over_two_or_more_lines() {
        let src = "function greet(who:String):void {\n    trace(who);\n}\n";
        assert_eq!(folds(src), [region(1, 3)]);
        // A `[` array over lines folds too; a call's parentheses don't.
        let src = "var names:Array = [\n    \"a\",\n    \"b\"\n];\ntrace(\n    1\n);\n";
        assert_eq!(folds(src), [region(1, 4)]);
        // A block comment over lines folds; a single-line one and a line comment don't.
        let src = "/* one */\n// two\ntrace(1);\n/*\n   three\n*/\n";
        assert_eq!(folds(src), [region(4, 6)]);
        // A brace that opens and closes on its line hides nothing: not a fold.
        assert!(folds("function f():void { trace(1); }").is_empty());
    }

    #[test]
    fn nested_blocks_are_each_a_region() {
        let src = "if (ready) {\n    for (var i:int = 0; i < 3; i++) {\n        trace(i);\n    }\n}\n";
        let got = folds(src);
        assert!(got.contains(&region(2, 4)), "the loop folds: {got:?}");
        assert!(got.contains(&region(1, 5)), "and the if around it: {got:?}");
        assert_eq!(got.len(), 2);
    }

    #[test]
    fn brackets_in_strings_and_comments_open_nothing() {
        let src = "trace(\"{ not a block\");\n// } also not\ntrace('[');\n/* ] */\nstop();\n";
        assert!(folds(src).is_empty(), "{:?}", folds(src));
        let pairs = structure(src).brackets;
        assert_eq!(pairs.len(), 3, "the three calls' parentheses and nothing in the text: {pairs:?}");
        for p in pairs {
            assert_eq!(p.kind, '(');
            assert!(p.open < p.close);
        }
    }

    #[test]
    fn the_innermost_block_holds_the_line() {
        let src = "class Hero {\n    function run():void {\n        if (ready) {\n            go();\n        }\n    }\n}\n";
        assert_eq!(enclosing(src, 4), Some(region(3, 5)), "inside the if");
        assert_eq!(enclosing(src, 5), Some(region(3, 5)), "on its closing line");
        assert_eq!(enclosing(src, 6), Some(region(2, 6)), "back in the function");
        assert_eq!(enclosing(src, 1), Some(region(1, 7)), "on the class's opening line");
        assert_eq!(enclosing("stop();\n", 1), None, "nothing holds a brace-less line");
    }

    #[test]
    fn a_caret_beside_a_bracket_finds_its_partner() {
        let src = "trace(int(1) + 2);";
        // The inner call's parentheses: the caret just before the opener, or just after it.
        let inner = Bracket { open: 9, close: 11, kind: '(' };
        assert_eq!(bracket_at(src, 9), Some(inner));
        assert_eq!(bracket_at(src, 10), Some(inner), "just after the bracket");
        // The outer call's.
        assert_eq!(bracket_at(src, 5).map(|b| (b.open, b.close)), Some((5, 16)));
        // Brackets of every kind pair with their own.
        let src = "var a:Array = [1];\nfunction f():void {}\n";
        for (caret, kind) in [(14, '['), (16, '['), (37, '{'), (38, '{')] {
            assert_eq!(bracket_at(src, caret).map(|b| b.kind), Some(kind), "caret {caret}");
        }
        // Not beside a bracket: no match. An unmatched bracket has no partner.
        assert_eq!(bracket_at("trace(1);", 0), None);
        assert_eq!(bracket_at("trace(]", 7), None);
        assert_eq!(bracket_at("trace((1;", 6), None, "the stray opener has no partner");
    }

    #[test]
    fn brackets_inside_strings_and_comments_are_text() {
        let src = "trace(\")\");\n// )\n/* ) */\nstop(1);";
        // The `)` of `stop(1)` pairs with its `(` at 5 below; the quoted and commented ones don't.
        let pair = bracket_at(src, src.chars().count() - 2).expect("stop's bracket");
        assert_eq!(pair.kind, '(');
        assert_eq!(&src[pair.open..pair.open + 1], "(");
        assert_eq!(bracket_at(src, 7), None, "the quoted ) is not a bracket");
    }

    #[test]
    fn hostile_input_never_panics_and_keeps_what_it_can() {
        let cases = [
            "",
            "\0",
            "{",
            "}",
            "{[(",
            "{[()]}",
            "([)]",
            "\"",
            "'",
            "\\",
            "/*",
            "/* {",
            "// {",
            "\r\n{\r\n}",
            "\u{2028}{}\u{2029}",
            "💥 { 💥",
            "function f() {\n  💥 \"{\" \n}",
            &"{".repeat(1_000),
            &"]".repeat(1_000),
            &(0u8..=127).map(char::from).collect::<String>(),
        ];
        for src in cases {
            let s = structure(src);
            for f in &s.folds {
                assert!(f.start < f.end, "{src:?}: a fold spans lines");
            }
            for b in &s.brackets {
                assert!(b.open < b.close, "{src:?}: brackets come in order");
            }
            let _ = enclosing(src, 1);
            for caret in 0..=src.chars().count() {
                let _ = bracket_at(src, caret);
            }
        }
    }
}
