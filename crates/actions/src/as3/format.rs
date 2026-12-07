//! A formatter for ActionScript 3.0 frame scripts (issue #727): it lays out code and changes
//! only white space, so a script means exactly what it did before. It works on the tokens, not
//! the syntax tree, which keeps every comment and literal byte for byte and makes it impossible
//! for a bug here to reorder or drop code. Learned from the ECMAScript 3rd edition standard
//! (ECMA-262 §7, §7.9 automatic semicolon insertion) and Adobe's public ActionScript 3.0
//! language reference; no other product's code or wording.
//!
//! [`format`] is pure and never panics: when the source can't be scanned (an unclosed string or
//! comment, an unknown character, more than [`super::MAX_TOKENS`] tokens) it returns the source
//! unchanged, so a broken script is never mangled. The worst it can do to a good one is pick
//! different white space; the tokens, their order and every line break that the language uses
//! for semicolon insertion are kept.

use super::lex::{PUNCTS, ident_part, ident_start};
use super::{MAX_TOKENS, Problem};

/// The indentation of one level. A frame script is written by hand, so the choice is ours and
/// the settings (issue #731) may expose it later.
const INDENT: &str = "    ";
/// The deepest indentation written. Deeper blocks are laid out at this depth, so the output
/// stays within a fixed multiple of the token count however deeply a hostile script nests.
const MAX_INDENT_LEVELS: usize = 64;

/// Same-line separator help: the punctuators that read as binary operators (spaces around them).
const BINARY: [&str; 35] = [
    "=", "+=", "-=", "*=", "/=", "%=", "<<=", ">>=", ">>>=", "&=", "|=", "^=", "&&=", "||=", "==", "!=", "===", "!==", "<", ">", "<=", ">=", "&&", "||", "&", "|", "^", "<<", ">>", ">>>", "+", "-", "*", "/", "%",
];

/// How the formatter lays code out. The defaults are the issue's: braces on the same line, no
/// chained-call breaks, arrays laid out afresh, a space after `if` and `for`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// Put a block's `{` on its own line instead of at the end of the head line.
    pub brace_next_line: bool,
    /// Break a chain of method calls after a call result onto its own lines.
    pub break_chained_calls: bool,
    /// Leave array literals exactly as written instead of laying a multi-line one out.
    pub keep_array_indentation: bool,
    /// Keep a space between a control keyword (`if`, `for`, `while`, `switch`, `catch`, `with`)
    /// and its `(`.
    pub space_after_keywords: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options { brace_next_line: false, break_chained_calls: false, keep_array_indentation: false, space_after_keywords: true }
    }
}

/// A scanned token: a lexeme, its byte range in the source, and whether a line break came before
/// it (which is what semicolon insertion keys on).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Item<'a> {
    kind: Kind,
    text: &'a str,
    start: usize,
    end: usize,
    nl: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Name,
    Num,
    Str,
    Punct,
    /// `// …` to the end of the line.
    Line,
    /// `/* … */`.
    Block,
}

/// Scans `src` keeping comments and literals. `None` when the source can't be scanned, which is
/// also the signal to return it unchanged.
fn scan(src: &str) -> Option<Vec<Item<'_>>> {
    let mut out: Vec<Item<'_>> = Vec::new();
    let mut at = 0usize;
    let mut nl = false;
    while at < src.len() {
        if out.len() > MAX_TOKENS {
            return None;
        }
        let c = src.get(at..)?.chars().next()?;
        if c.is_whitespace() || c == '\u{feff}' {
            if is_break(c) {
                nl = true;
            }
            at += c.len_utf8();
            continue;
        }
        let start = at;
        let kind = if c == '/' && src.as_bytes().get(at + 1) == Some(&b'/') {
            let mut j = at + 2;
            while j < src.len() {
                let d = src.get(j..)?.chars().next()?;
                if is_break(d) {
                    break;
                }
                j += d.len_utf8();
            }
            at = j;
            Kind::Line
        } else if c == '/' && src.as_bytes().get(at + 1) == Some(&b'*') {
            let mut j = at + 2;
            let mut closed = false;
            while j < src.len() {
                if src.get(j..)?.starts_with("*/") {
                    j += 2;
                    closed = true;
                    break;
                }
                let d = src.get(j..)?.chars().next()?;
                if is_break(d) {
                    nl = true;
                }
                j += d.len_utf8();
            }
            if !closed {
                return None;
            }
            at = j;
            Kind::Block
        } else if ident_start(c) {
            at += c.len_utf8();
            while at < src.len() {
                let d = src.get(at..)?.chars().next()?;
                if ident_part(d) {
                    at += d.len_utf8();
                } else {
                    break;
                }
            }
            Kind::Name
        } else if c.is_ascii_digit() || (c == '.' && src.as_bytes().get(at + 1).is_some_and(u8::is_ascii_digit)) {
            at = scan_number(src, at)?;
            Kind::Num
        } else if c == '"' || c == '\'' {
            at = scan_string(src, at, c)?;
            Kind::Str
        } else {
            let rest = src.get(at..)?;
            let p = PUNCTS.iter().find(|p| rest.starts_with(**p))?;
            at += p.len();
            Kind::Punct
        };
        out.push(Item { kind, text: src.get(start..at)?, start, end: at, nl });
        nl = false;
    }
    Some(out)
}

fn is_break(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// The byte just past a number starting at `start` (the same shape the lexer accepts).
fn scan_number(src: &str, start: usize) -> Option<usize> {
    let b = src.as_bytes();
    let mut i = start;
    if b.get(i) == Some(&b'0') && matches!(b.get(i + 1), Some(b'x' | b'X')) {
        i += 2;
        let mut digits = 0;
        while i < src.len() && b.get(i).is_some_and(u8::is_ascii_hexdigit) {
            i += 1;
            digits += 1;
        }
        if digits == 0 || next_is_ident_part(src, i) {
            return None;
        }
        return Some(i);
    }
    while i < src.len() && b.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
    }
    if b.get(i) == Some(&b'.') && b.get(i + 1) != Some(&b'.') {
        i += 1;
        while i < src.len() && b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        i += 1;
        if matches!(b.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        if !b.get(i).is_some_and(u8::is_ascii_digit) {
            return None;
        }
        while i < src.len() && b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
    }
    if next_is_ident_part(src, i) {
        return None;
    }
    Some(i)
}

fn next_is_ident_part(src: &str, at: usize) -> bool {
    src.get(at..).and_then(|s| s.chars().next()).is_some_and(ident_part)
}

/// The byte just past a string starting at `start` with the given quote.
fn scan_string(src: &str, start: usize, quote: char) -> Option<usize> {
    let mut i = start + quote.len_utf8();
    while i < src.len() {
        let c = src.get(i..)?.chars().next()?;
        if c == quote {
            return Some(i + c.len_utf8());
        }
        if is_break(c) {
            return None;
        }
        if c == '\\' {
            i += 1;
            let d = src.get(i..)?.chars().next()?;
            i += d.len_utf8();
            if d == '\r' && src.get(i..).is_some_and(|s| s.starts_with('\n')) {
                i += 1;
            }
            continue;
        }
        i += c.len_utf8();
    }
    None
}

/// For every bracket, the index of its partner, when it pairs up.
fn matching(items: &[Item<'_>]) -> Vec<Option<usize>> {
    let mut m = vec![None; items.len()];
    let mut stack: Vec<(char, usize)> = Vec::new();
    for (i, it) in items.iter().enumerate() {
        if it.kind != Kind::Punct {
            continue;
        }
        match it.text {
            "(" => stack.push((')', i)),
            "[" => stack.push((']', i)),
            "{" => stack.push(('}', i)),
            ")" | "]" | "}" => {
                let want = it.text.chars().next().unwrap_or(' ');
                if stack.last().is_some_and(|(close, _)| *close == want) {
                    if let Some((_, oi)) = stack.pop() {
                        m[i] = Some(oi);
                        m[oi] = Some(i);
                    }
                } else {
                    stack.pop();
                }
            }
            _ => {}
        }
    }
    m
}

/// The number of line breaks before each item (a prefix sum, for "is this bracket multi-line?").
fn break_prefix(items: &[Item<'_>]) -> Vec<usize> {
    let mut p = Vec::with_capacity(items.len() + 1);
    p.push(0);
    for it in items {
        let n = p.last().copied().unwrap_or(0) + usize::from(it.nl);
        p.push(n);
    }
    p
}

/// For every item, the index of the next item that isn't a comment (or the item count), so
/// lookahead over comments is one step.
fn significant_next(items: &[Item<'_>]) -> Vec<usize> {
    let n = items.len();
    let mut next = vec![n; n + 1];
    for i in (0..n).rev() {
        next[i] = if matches!(items[i].kind, Kind::Line | Kind::Block) { next[i + 1] } else { i };
    }
    next
}

fn is_binary(t: &str) -> bool {
    BINARY.contains(&t) || matches!(t, "in" | "instanceof" | "is" | "as")
}

fn is_control(t: &str) -> bool {
    matches!(t, "if" | "for" | "while" | "switch" | "catch" | "with")
}

fn is_keyword(t: &str) -> bool {
    matches!(
        t,
        "return" | "var" | "const" | "new" | "typeof" | "void" | "delete" | "in" | "instanceof" | "is" | "as" | "case" | "do" | "else" | "break" | "continue" | "throw" | "if" | "for" | "while" | "switch" | "with" | "function" | "import"
    )
}

/// Whether a token can end an operand (so a following `-` is binary, not unary).
fn ends_operand(it: &Item<'_>) -> bool {
    match it.kind {
        Kind::Num | Kind::Str => true,
        Kind::Name => !is_keyword(it.text),
        Kind::Punct => matches!(it.text, ")" | "]" | "}" | "++" | "--"),
        Kind::Line | Kind::Block => false,
    }
}

/// Whether a `{` after this token opens an object literal rather than a block.
fn starts_object_after(prev: &Item<'_>) -> bool {
    match prev.kind {
        Kind::Punct => is_binary(prev.text) || matches!(prev.text, "(" | "[" | "," | ":" | "?"),
        Kind::Name => matches!(prev.text, "return" | "typeof" | "void" | "delete" | "new" | "in" | "instanceof" | "is" | "as"),
        _ => false,
    }
}

/// Whether a newline before the current token continues the previous expression rather than
/// starting a statement (safe to drop).
fn continues_prev(prev: &Item<'_>) -> bool {
    prev.kind == Kind::Punct && (is_binary(prev.text) || matches!(prev.text, "," | "." | "::" | "?" | ":"))
}

/// Whether the current token continues the previous line (safe to join it up).
fn continues_cur(cur: &Item<'_>) -> bool {
    (cur.kind == Kind::Punct && (is_binary(cur.text) || matches!(cur.text, "," | "." | "::" | ")" | "]" | ";" | "?" | ":")))
        || (cur.kind == Kind::Name && matches!(cur.text, "in" | "instanceof" | "is" | "as"))
}

/// What a `{`/`(`/`[` opened, for indentation and separators.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cont {
    Paren { control: bool },
    Index,
    Array { multi: bool },
    Block,
    /// The single statement that is a control head's body without braces.
    Body,
}

struct Printer<'a> {
    src: &'a str,
    items: &'a [Item<'a>],
    m: &'a [Option<usize>],
    breaks: &'a [usize],
    sig: &'a [usize],
    opts: &'a Options,
    out: String,
    indent: usize,
    /// Extra indent while a broken call chain runs on.
    continuation: usize,
    at_start: bool,
    stack: Vec<Cont>,
    /// How many `(`/`[` are open, so "are we inside a joined group?" is O(1).
    join_depth: usize,
    pending_body: bool,
    pending_q: usize,
    fn_head: bool,
    last: Option<usize>,
    last_prefix: bool,
}

impl<'a> Printer<'a> {
    fn new(src: &'a str, items: &'a [Item<'a>], m: &'a [Option<usize>], breaks: &'a [usize], sig: &'a [usize], opts: &'a Options) -> Printer<'a> {
        Printer { src, items, m, breaks, sig, opts, out: String::with_capacity(src.len() + 32), indent: 0, continuation: 0, at_start: true, stack: Vec::new(), join_depth: 0, pending_body: false, pending_q: 0, fn_head: false, last: None, last_prefix: false }
    }

    fn newline(&mut self) {
        if !self.at_start {
            self.out.push('\n');
            self.at_start = true;
        }
    }

    fn put_indent(&mut self) {
        if self.at_start {
            for _ in 0..(self.indent + self.continuation).min(MAX_INDENT_LEVELS) {
                self.out.push_str(INDENT);
            }
            self.at_start = false;
        }
    }

    fn put(&mut self, text: &str, space: bool) {
        if self.at_start {
            self.put_indent();
        } else if space {
            self.out.push(' ');
        }
        self.out.push_str(text);
    }

    fn space(&mut self) {
        if !self.at_start && !self.out.ends_with(' ') {
            self.out.push(' ');
        }
    }

    /// Emits item `i`, deciding the separator from the previous token (or `force` when the caller
    /// knows better).
    fn emit(&mut self, i: usize, prefix: bool, index: bool, force: Option<bool>) {
        let space = match force {
            Some(s) => s,
            None => self.last.is_some_and(|li| self.want_space(li, i, prefix, index) || self.glue(li, i)),
        };
        self.put(self.items[i].text, space);
        self.last = Some(i);
        self.last_prefix = prefix;
    }

    fn want_space(&self, li: usize, ci: usize, cur_prefix: bool, cur_index: bool) -> bool {
        let (prev, cur) = (&self.items[li], &self.items[ci]);
        let (pt, ct) = (prev.text, cur.text);
        if cur.kind == Kind::Punct && matches!(ct, "," | ";" | ")" | "]") {
            return false;
        }
        if prev.kind == Kind::Punct && matches!(pt, "(" | "[" | "." | "::") {
            return false;
        }
        if cur.kind == Kind::Punct && matches!(ct, "." | "::") {
            return false;
        }
        if cur.kind == Kind::Punct && ct == "(" {
            return is_control(pt) && self.opts.space_after_keywords;
        }
        if cur.kind == Kind::Punct && ct == "[" {
            return !cur_index;
        }
        if self.last_prefix {
            return false;
        }
        if cur_prefix {
            return is_binary(pt) || matches!(pt, "return" | "var" | "const" | "," | ";" | ":");
        }
        if cur.kind == Kind::Punct && matches!(ct, "++" | "--") {
            return false;
        }
        if is_binary(pt) || is_binary(ct) {
            return true;
        }
        if ct == "?" || pt == "?" {
            return true;
        }
        if ct == ":" {
            return self.pending_q > 0;
        }
        if matches!(pt, "," | ";" | ":") {
            return true;
        }
        true
    }

    /// Joining the two lexemes would read as a different token (or start a comment), so keep one
    /// space between them whatever the rules say.
    fn glue(&self, li: usize, ci: usize) -> bool {
        let a = self.items[li].text;
        let b = self.items[ci].text;
        let (Some(last), Some(first)) = (a.chars().last(), b.chars().next()) else { return false };
        if last == '/' && (first == '/' || first == '*') {
            return true;
        }
        if ident_part(last) && ident_part(first) {
            return true;
        }
        let mut two = String::with_capacity(2);
        two.push(last);
        two.push(first);
        PUNCTS.iter().any(|p| p.len() > 1 && p.starts_with(two.as_str()))
    }

    fn in_join(&self) -> bool {
        self.join_depth > 0
    }

    fn in_control_paren(&self) -> bool {
        matches!(self.stack.last(), Some(Cont::Paren { .. }))
    }

    fn next_significant(&self, i: usize) -> Option<usize> {
        let j = self.sig.get(i).copied().unwrap_or(self.items.len());
        (j < self.items.len()).then_some(j)
    }

    fn next_is_trailing_comment(&self, i: usize) -> bool {
        matches!(self.items.get(i), Some(it) if it.kind == Kind::Line && !it.nl)
    }

    /// Whether a `{` after item `li` is a block whose head allows the brace-next-line style.
    fn block_head(&self, li: usize) -> bool {
        self.fn_head || matches!(self.items[li].text, ")" | "else" | "do" | "try" | "finally")
    }

    fn has_nl(&self, i: usize, j: usize) -> bool {
        j > i + 1 && self.breaks.get(j).copied().unwrap_or(0) > self.breaks.get(i + 1).copied().unwrap_or(0)
    }

    fn preserve_break(&self, i: usize) -> bool {
        if self.in_join() {
            return false;
        }
        let Some(li) = self.last else { return false };
        let prev = &self.items[li];
        let cur = &self.items[i];
        if prev.text == "}" {
            return false;
        }
        if cur.text == "{" && self.block_head(li) {
            return false;
        }
        !continues_prev(prev) && !continues_cur(cur)
    }

    fn comment_line(&mut self, i: usize) {
        if self.at_start {
            self.put_indent();
        } else {
            self.space();
        }
        self.out.push_str(self.items[i].text);
        self.newline();
    }

    fn comment_block(&mut self, i: usize) {
        if self.items[i].nl && !self.in_join() && !self.at_start {
            self.newline();
        }
        if self.at_start {
            self.put_indent();
        } else {
            self.space();
        }
        self.out.push_str(self.items[i].text);
    }

    fn open_brace(&mut self, i: usize) -> usize {
        let j = self.m[i];
        let empty = j == Some(i + 1);
        let prev = self.last;
        let is_object = prev.is_some_and(|li| starts_object_after(&self.items[li]));
        let next_line = prev.is_some_and(|li| !is_object && self.opts.brace_next_line && self.block_head(li));
        if next_line {
            self.newline();
        }
        self.emit(i, false, false, if next_line { Some(false) } else { None });
        self.fn_head = false;
        if empty {
            let close = j.unwrap_or(i + 1);
            self.put("}", false);
            self.last = Some(close);
            self.last_prefix = false;
            self.after_close(close);
            return close + 1;
        }
        self.stack.push(Cont::Block);
        self.indent += 1;
        if self.next_is_trailing_comment(i + 1) {
            self.space();
        } else {
            self.newline();
        }
        i + 1
    }

    fn close_brace(&mut self, i: usize) {
        if matches!(self.stack.last(), Some(Cont::Block)) {
            self.stack.pop();
            self.indent = self.indent.saturating_sub(1);
        }
        self.newline();
        self.emit(i, false, false, Some(false));
        self.after_close(i);
    }

    /// What follows a closing `}`: dedent any brace-less control bodies that ended here, then
    /// keep `else`/`while`/`catch`/`finally` on the same line or start a new one.
    fn after_close(&mut self, i: usize) {
        while matches!(self.stack.last(), Some(Cont::Body)) {
            self.stack.pop();
            self.indent = self.indent.saturating_sub(1);
        }
        let attaches = self.next_significant(i + 1).is_some_and(|ni| matches!(self.items[ni].text, ";" | "," | ")" | "]" | "else" | "while" | "catch" | "finally"));
        if self.next_is_trailing_comment(i + 1) {
            self.space();
        } else if !attaches {
            self.newline();
        }
    }

    fn open_paren(&mut self, i: usize) {
        let control = self.last.is_some_and(|li| is_control(self.items[li].text));
        self.emit(i, false, false, None);
        self.stack.push(Cont::Paren { control });
        self.join_depth += 1;
    }

    fn close_paren(&mut self, i: usize) {
        let control = match self.stack.last() {
            Some(Cont::Paren { control }) => *control,
            _ => false,
        };
        if matches!(self.stack.last(), Some(Cont::Paren { .. })) {
            self.stack.pop();
            self.join_depth = self.join_depth.saturating_sub(1);
        }
        self.emit(i, false, false, Some(false));
        if control {
            self.pending_body = true;
        }
    }

    fn open_bracket(&mut self, i: usize) -> usize {
        let index = self.last.is_some_and(|li| ends_operand(&self.items[li]));
        if index {
            self.emit(i, false, true, None);
            self.stack.push(Cont::Index);
            self.join_depth += 1;
            return i + 1;
        }
        if let Some(j) = self.m[i] {
            if self.opts.keep_array_indentation {
                let raw = self.src.get(self.items[i].start..self.items[j].end).unwrap_or(self.items[i].text);
                let space = self.last.is_some_and(|li| self.want_space(li, i, false, false));
                self.put(raw, space);
                self.last = Some(j);
                self.last_prefix = false;
                return j + 1;
            }
            let multi = self.has_nl(i, j);
            let empty = j == i + 1;
            self.emit(i, false, false, None);
            self.stack.push(Cont::Array { multi: multi && !empty });
            self.join_depth += 1;
            if multi && !empty {
                self.indent += 1;
                self.newline();
            }
            return i + 1;
        }
        self.emit(i, false, false, None);
        self.stack.push(Cont::Index);
        self.join_depth += 1;
        i + 1
    }

    fn close_bracket(&mut self, i: usize) {
        let multi = matches!(self.stack.last(), Some(Cont::Array { multi: true }));
        if matches!(self.stack.last(), Some(Cont::Array { .. } | Cont::Index)) {
            self.stack.pop();
            self.join_depth = self.join_depth.saturating_sub(1);
        }
        if multi {
            self.indent = self.indent.saturating_sub(1);
            self.newline();
        }
        self.emit(i, false, false, Some(false));
    }

    fn comma(&mut self, i: usize) {
        self.emit(i, false, false, Some(false));
        if matches!(self.stack.last(), Some(Cont::Block) | Some(Cont::Array { multi: true })) {
            if self.next_is_trailing_comment(i + 1) {
                self.space();
            } else {
                self.newline();
            }
        }
    }

    fn semi(&mut self, i: usize) {
        self.emit(i, false, false, Some(false));
        if self.in_control_paren() {
            return;
        }
        while matches!(self.stack.last(), Some(Cont::Body)) {
            self.stack.pop();
            self.indent = self.indent.saturating_sub(1);
        }
        self.pending_q = 0;
        self.continuation = 0;
        if self.next_is_trailing_comment(i + 1) {
            self.space();
        } else {
            self.newline();
        }
    }

    fn colon(&mut self, i: usize) {
        self.emit(i, false, false, None);
        self.pending_q = self.pending_q.saturating_sub(1);
    }

    fn question(&mut self, i: usize) {
        self.emit(i, false, false, None);
        self.pending_q += 1;
    }

    fn dot(&mut self, i: usize) {
        let chain = self.opts.break_chained_calls
            && self.last.is_some_and(|li| self.items[li].text == ")")
            && self.next_significant(i + 1).is_some_and(|ni| self.items[ni].kind == Kind::Name && self.next_significant(ni + 1).is_some_and(|mi| self.items[mi].text == "("));
        if chain {
            self.continuation = self.continuation.max(1);
            self.newline();
        }
        self.emit(i, false, false, Some(false));
    }

    fn is_prefix(&self, i: usize) -> bool {
        if self.items[i].kind != Kind::Punct {
            return false;
        }
        match self.items[i].text {
            "!" | "~" => true,
            "+" | "-" | "++" | "--" => !self.last.is_some_and(|li| ends_operand(&self.items[li])),
            _ => false,
        }
    }

    fn run(&mut self) {
        let mut i = 0;
        while i < self.items.len() {
            let kind = self.items[i].kind;
            if kind == Kind::Line {
                if self.items[i].nl && !self.in_join() {
                    self.newline();
                }
                self.comment_line(i);
                i += 1;
                continue;
            }
            if kind == Kind::Block {
                self.comment_block(i);
                i += 1;
                continue;
            }
            if self.items[i].nl && self.preserve_break(i) {
                self.newline();
                while matches!(self.stack.last(), Some(Cont::Body)) {
                    self.stack.pop();
                    self.indent = self.indent.saturating_sub(1);
                }
            }
            if self.pending_body {
                let t = self.items[i].text;
                if t != "{" && t != ";" {
                    self.newline();
                    self.indent += 1;
                    self.stack.push(Cont::Body);
                }
                self.pending_body = false;
            }
            match self.items[i].text {
                "{" => {
                    i = self.open_brace(i);
                    continue;
                }
                "}" => {
                    self.close_brace(i);
                    i += 1;
                    continue;
                }
                "(" => {
                    self.open_paren(i);
                    i += 1;
                    continue;
                }
                ")" => {
                    self.close_paren(i);
                    i += 1;
                    continue;
                }
                "[" => {
                    i = self.open_bracket(i);
                    continue;
                }
                "]" => {
                    self.close_bracket(i);
                    i += 1;
                    continue;
                }
                "," => {
                    self.comma(i);
                    i += 1;
                    continue;
                }
                ";" => {
                    self.semi(i);
                    i += 1;
                    continue;
                }
                ":" => {
                    self.colon(i);
                    i += 1;
                    continue;
                }
                "?" => {
                    self.question(i);
                    i += 1;
                    continue;
                }
                "." => {
                    self.dot(i);
                    i += 1;
                    continue;
                }
                _ => {
                    let prefix = self.is_prefix(i);
                    if kind == Kind::Name && self.items[i].text == "function" {
                        self.fn_head = true;
                    }
                    self.emit(i, prefix, false, None);
                    if self.items[i].text == "else" {
                        let body = self.next_significant(i + 1).is_some_and(|ni| !matches!(self.items[ni].text, "{" | "if" | ";"));
                        if body {
                            self.pending_body = true;
                        }
                    }
                    i += 1;
                    continue;
                }
            }
        }
    }
}

/// Formats `source` with `opts`. Pure, and never panics: a source it can't scan comes back
/// unchanged.
pub fn format(source: &str, opts: &Options) -> String {
    let Some(items) = scan(source) else { return source.to_string() };
    let m = matching(&items);
    let breaks = break_prefix(&items);
    let sig = significant_next(&items);
    let mut p = Printer::new(source, &items, &m, &breaks, &sig, opts);
    p.run();
    p.out
}

/// Formats `source` and reports why, when it can't be scanned at all, with a [`Problem`] for the
/// first odd character. Used by the command to refuse a script it would leave half-formatted.
pub fn try_format(source: &str, opts: &Options) -> Result<String, Problem> {
    scan(source).ok_or_else(|| Problem::whole("the script has a token the formatter can't read (an unclosed string or comment, or an unexpected character)"))?;
    Ok(format(source, opts))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn fmt(src: &str) -> String {
        format(src, &Options::default())
    }

    /// Every option turned on, so the layout choices are exercised too.
    fn all_options() -> Options {
        Options { brace_next_line: true, break_chained_calls: true, keep_array_indentation: true, space_after_keywords: false }
    }

    /// Scripts a frame can hold: blocks, loops, arrays, objects, comments, literals and the
    /// semicolon-insertion cases that a careless formatter would change the meaning of.
    const CORPUS: &[&str] = &[
        "stop();\nplay();",
        "var n:int=0;\nfor(var i:int=0;i<10;i++){n+=i;}\ntrace(n);",
        "if(x>3){trace(\"hi\");}else{trace(\"bye\");}",
        "if (ready)\n    stop()\nelse\n    play();",
        "if (ready) stop(); else play();",
        "var hero={x:1,y:2,name:\"a\"};",
        "var a=[1,2,3];\nvar b=[\n 4,\n 5\n];",
        "// a comment\nstop(); /* inline */ play();",
        "trace('single');\ntrace(\"double \\n escape\");",
        "function f(a:int,b:String):void { trace(a); }\nf(1,\"x\");",
        "var x:Number = 1 + 2 * 3 - 4 / 2;\nvar y:Boolean = !x && (x > 0 || x <= 10);",
        "return;",
        "import flash.display.MovieClip;\nstop();",
        "hero.gotoAndStop(\"run\");\nhero_mc.arm.play();",
        "var i:int = 0;\nwhile(i < 3){i++;}\ndo{i--;}while(i>0);",
        "stop()\nplay()",
        "a.b().c().d();",
        "switch(x){case 1: trace(1); break; default: break;}",
        "var n:int = 0;\nwhile (n < 5) {\n    n += 1; // one more\n}\ntrace(n);",
        "var total:int=0;\nfunction add(n:int):void{total+=n;}\nadd(3);",
    ];

    #[test]
    fn formatting_is_idempotent() {
        for opts in [Options::default(), all_options()] {
            for src in CORPUS {
                let once = format(src, &opts);
                let twice = format(&once, &opts);
                assert_eq!(once, twice, "not idempotent for {src:?} with {opts:?}");
            }
        }
    }

    /// The compiled program with every source position taken out: only what the script does is
    /// left, which is what formatting is allowed to change (positions move on purpose).
    fn meaning(src: &str) -> Value {
        let v = serde_json::to_value(super::super::compile(src)).unwrap_or(Value::Null);
        scrub(v)
    }

    fn scrub(v: Value) -> Value {
        match v {
            Value::Object(m) => Value::Object(m.into_iter().filter(|(k, _)| !matches!(k.as_str(), "l" | "line" | "column")).map(|(k, x)| (k, scrub(x))).collect()),
            Value::Array(a) => Value::Array(a.into_iter().map(scrub).collect()),
            other => other,
        }
    }

    #[test]
    fn formatting_keeps_the_meaning() {
        for opts in [Options::default(), all_options()] {
            for src in CORPUS {
                let after = format(src, &opts);
                let before_ok = super::super::compile(src).is_ok();
                assert_eq!(before_ok, super::super::compile(&after).is_ok(), "run status changed for {src:?}");
                if before_ok {
                    assert_eq!(meaning(src), meaning(&after), "meaning changed for {src:?} with {opts:?}");
                }
            }
        }
    }

    #[test]
    fn blocks_operators_and_statements_are_laid_out() {
        assert_eq!(fmt("if(x>3){trace(\"hi\");}else{trace(\"bye\");}"), "if (x > 3) {\n    trace(\"hi\");\n} else {\n    trace(\"bye\");\n}\n");
        assert_eq!(fmt("var n:int=0;"), "var n: int = 0;\n");
        assert_eq!(fmt("[1,2,3];"), "[1, 2, 3];\n");
    }

    #[test]
    fn a_brace_less_body_goes_on_its_own_line() {
        assert_eq!(fmt("if(x)\nstop()\nelse\nplay()"), "if (x)\n    stop()\nelse\n    play()");
    }

    #[test]
    fn comments_and_literals_are_kept() {
        let src = "// top\nstop(); /* mid */ play(); // tail\nvar s:String = \"a\\tb\";\nvar h:int = 0x1F;";
        let out = fmt(src);
        for piece in ["// top", "/* mid */", "// tail", "\"a\\tb\"", "0x1F"] {
            assert!(out.contains(piece), "{piece:?} lost from {out:?}");
        }
        assert!(out.starts_with("// top\n"), "{out:?}");
    }

    #[test]
    fn a_multi_line_array_gets_its_own_lines() {
        let out = fmt("var b=[\n 4,\n 5\n];");
        assert_eq!(out, "var b = [\n    4,\n    5\n];\n");
        // A one-line array stays on one line.
        assert_eq!(fmt("var a=[1,2];"), "var a = [1, 2];\n");
    }

    #[test]
    fn options_do_what_they_say() {
        let braces = Options { brace_next_line: true, ..Options::default() };
        assert!(format("if(x){stop();}", &braces).contains(")\n{"));
        let no_space = Options { space_after_keywords: false, ..Options::default() };
        assert!(format("if(x) stop();", &no_space).contains("if(x)"));
        let chain = Options { break_chained_calls: true, ..Options::default() };
        assert!(format("a.b().c();", &chain).contains("\n    .c()"));
        let keep = Options { keep_array_indentation: true, ..Options::default() };
        assert!(format("var b=[\n 4,\n 5\n];", &keep).contains("[\n 4,\n 5\n]"));
    }

    #[test]
    fn an_unscannable_script_is_left_alone() {
        // An unclosed string is refused, not half-formatted.
        assert!(try_format("stop(\"x);", &Options::default()).is_err());
        assert_eq!(fmt("stop(\"x);"), "stop(\"x);");
    }

    #[test]
    fn empty_blocks_and_objects_collapse() {
        assert_eq!(fmt("if(x){}"), "if (x) {}\n");
        assert_eq!(fmt("var o={};"), "var o = {};\n");
    }
}

