//! Text transforms for the script editor: closing a typed bracket, Return, indent and
//! outdent, a line comment and duplicating a line. The editor and the `script.*` commands
//! both call these, so a key and a command cannot drift apart. Indices are characters,
//! not bytes. Nothing here touches the document.

/// Spaces one indent level inserts. Outdent removes the same run when a line starts with it.
pub const INDENT: &str = "    ";

/// A closer the editor inserted, so typing that closer again can step over it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    pub at: usize,
    pub ch: char,
}

/// A new buffer and where the caret (or selection) sits afterwards.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub text: String,
    pub anchor: usize,
    pub primary: usize,
    pub marks: Vec<Mark>,
}

/// The closer that `ch` opens, when typing it should insert a pair.
pub fn closer_for(ch: char) -> Option<char> {
    match ch {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        '"' | '\'' => Some(ch),
        _ => None,
    }
}

fn is_closer(ch: char) -> bool {
    matches!(ch, ')' | ']' | '}' | '"' | '\'')
}

fn chars_of(text: &str) -> Vec<char> {
    text.chars().collect()
}

fn owned(chars: &[char]) -> String {
    chars.iter().collect()
}

/// Moves marks across a splice: `[at, at + deleted)` is removed and `inserted` characters
/// are put there. A mark inside the removed span is dropped.
pub fn shift_marks(marks: &[Mark], at: usize, deleted: usize, inserted: usize) -> Vec<Mark> {
    let end = at.saturating_add(deleted);
    marks
        .iter()
        .filter_map(|m| {
            if m.at < at {
                Some(*m)
            } else if m.at < end {
                None
            } else {
                Some(Mark { at: m.at - deleted + inserted, ch: m.ch })
            }
        })
        .collect()
}

/// Where `old` and `new` differ, as `(start, deleted, inserted)` in characters.
fn diff_span(old: &str, new: &str) -> (usize, usize, usize) {
    let a = chars_of(old);
    let b = chars_of(new);
    let mut pre = 0;
    while pre < a.len() && pre < b.len() && a[pre] == b[pre] {
        pre += 1;
    }
    let mut suf = 0;
    while suf < a.len() - pre && suf < b.len() - pre && a[a.len() - 1 - suf] == b[b.len() - 1 - suf] {
        suf += 1;
    }
    (pre, a.len() - pre - suf, b.len() - pre - suf)
}

/// Marks after an edit this module did not build itself (ordinary typing, a paste).
/// A mark that no longer sits on its closer is dropped.
pub fn retarget_marks(marks: &[Mark], old: &str, new: &str) -> Vec<Mark> {
    let (at, deleted, inserted) = diff_span(old, new);
    let shifted = shift_marks(marks, at, deleted, inserted);
    let chars = chars_of(new);
    shifted.into_iter().filter(|m| chars.get(m.at).copied() == Some(m.ch)).collect()
}

fn splice(text: &str, from: usize, to: usize, insert: &str, marks: &[Mark]) -> Edit {
    let chars = chars_of(text);
    let from = from.min(chars.len());
    let to = to.min(chars.len()).max(from);
    let ins = chars_of(insert);
    let mut next = Vec::with_capacity(chars.len() - (to - from) + ins.len());
    next.extend_from_slice(&chars[..from]);
    next.extend_from_slice(&ins);
    next.extend_from_slice(&chars[to..]);
    let marks = shift_marks(marks, from, to - from, ins.len());
    let at = from + ins.len();
    Edit { text: owned(&next), anchor: at, primary: at, marks }
}

/// Typing one character at a caret. `None` means the editor should insert it unchanged
/// (a closer that was not one of ours, or any other character). A selection is the caller's
/// to refuse: this only runs for a caret.
pub fn type_char(text: &str, caret: usize, ch: char, marks: &[Mark]) -> Option<Edit> {
    let chars = chars_of(text);
    let caret = caret.min(chars.len());
    if is_closer(ch) && chars.get(caret).copied() == Some(ch) && marks.iter().any(|m| m.at == caret && m.ch == ch) {
        let marks = marks.iter().copied().filter(|m| !(m.at == caret && m.ch == ch)).collect();
        return Some(Edit { text: text.to_string(), anchor: caret + 1, primary: caret + 1, marks });
    }
    let close = closer_for(ch)?;
    let mut edit = splice(text, caret, caret, &format!("{ch}{close}"), marks);
    edit.anchor = caret + 1;
    edit.primary = caret + 1;
    edit.marks.push(Mark { at: caret + 1, ch: close });
    Some(edit)
}

fn is_ws(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\n' | '\r')
}

fn line_start(chars: &[char], at: usize) -> usize {
    let at = at.min(chars.len());
    chars[..at].iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1)
}

fn indent_of(chars: &[char], at: usize) -> String {
    let start = line_start(chars, at);
    chars[start..].iter().take_while(|c| **c == ' ' || **c == '\t').collect()
}

fn brace_return(chars: &[char], caret: usize, marks: &[Mark]) -> Option<Edit> {
    let before = (0..caret.min(chars.len())).rev().find(|&i| chars.get(i).is_some_and(|c| !is_ws(*c)))?;
    let after = (caret.min(chars.len())..chars.len()).find(|&i| chars.get(i).is_some_and(|c| !is_ws(*c)))?;
    if chars.get(before).copied() != Some('{') || chars.get(after).copied() != Some('}') {
        return None;
    }
    let indent = indent_of(chars, before);
    let middle = format!("{indent}{INDENT}");
    let mut next: Vec<char> = chars[..=before].to_vec();
    next.push('\n');
    next.extend(middle.chars());
    let caret_at = next.len();
    next.push('\n');
    next.extend(indent.chars());
    let close_at = next.len();
    next.push('}');
    next.extend_from_slice(&chars[after + 1..]);
    let was = marks.iter().any(|m| m.at == after && m.ch == '}');
    let deleted = after - before;
    let inserted = next.len() - (chars.len() - deleted);
    let mut marks = shift_marks(marks, before + 1, deleted, inserted);
    if was {
        marks.push(Mark { at: close_at, ch: '}' });
    }
    Some(Edit { text: owned(&next), anchor: caret_at, primary: caret_at, marks })
}

fn ordinary_return(chars: &[char], caret: usize, marks: &[Mark]) -> Edit {
    let caret = caret.min(chars.len());
    let indent = indent_of(chars, caret);
    let insert = format!("\n{indent}");
    splice(&owned(chars), caret, caret, &insert, marks)
}

/// Return: the new line keeps the indent of the line the caret was on. Between `{` and `}`
/// with only whitespace between them, it opens an indented line and puts `}` back under the
/// line that holds `{`. A selection is deleted first.
pub fn on_return(text: &str, anchor: usize, primary: usize, marks: &[Mark]) -> Edit {
    let (from, to) = (anchor.min(primary), anchor.max(primary));
    let cleared = if from != to { splice(text, from, to, "", marks) } else { Edit { text: text.to_string(), anchor: from, primary: from, marks: marks.to_vec() } };
    let chars = chars_of(&cleared.text);
    let caret = from.min(chars.len());
    brace_return(&chars, caret, &cleared.marks).unwrap_or_else(|| ordinary_return(&chars, caret, &cleared.marks))
}

/// Replaces the selection (or inserts at the caret) with `snippet`.
pub fn insert_snippet(text: &str, anchor: usize, primary: usize, snippet: &str, marks: &[Mark]) -> Edit {
    let (from, to) = (anchor.min(primary), anchor.max(primary));
    splice(text, from, to, snippet, marks)
}

/// One line of `text`: its characters, and whether a newline follows it.
fn split_lines(text: &str) -> Vec<(String, bool)> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if ch == '\n' {
            lines.push((std::mem::take(&mut cur), true));
        } else {
            cur.push(ch);
        }
    }
    if text.is_empty() || text.ends_with('\n') || !cur.is_empty() {
        lines.push((cur, false));
    }
    lines
}

fn line_starts(lines: &[(String, bool)]) -> Vec<usize> {
    let mut starts = Vec::with_capacity(lines.len());
    let mut at = 0;
    for (content, nl) in lines {
        starts.push(at);
        at += content.chars().count() + usize::from(*nl);
    }
    starts
}

/// The first and last line a selection covers. A non-empty selection that ends on the first
/// character of a line does not include that line.
pub fn line_span(text: &str, anchor: usize, primary: usize) -> (usize, usize) {
    let lines = split_lines(text);
    if lines.is_empty() {
        return (0, 0);
    }
    let starts = line_starts(&lines);
    let len = text.chars().count();
    let from = anchor.min(primary).min(len);
    let to = anchor.max(primary).min(len);
    let line_of = |idx: usize| starts.iter().rposition(|&s| s <= idx).unwrap_or(0);
    let first = line_of(from);
    let last = if from != to && starts.contains(&to) { line_of(to).saturating_sub(1).max(first) } else { line_of(to) };
    (first, last.min(lines.len() - 1))
}

/// Whether Tab should indent whole lines rather than insert spaces at the caret.
pub fn spans_lines(text: &str, anchor: usize, primary: usize) -> bool {
    let (from, to) = (anchor.min(primary), anchor.max(primary));
    let chars = chars_of(text);
    let from = from.min(chars.len());
    let to = to.min(chars.len()).max(from);
    chars[from..to].contains(&'\n') || {
        let (first, last) = line_span(text, anchor, primary);
        first != last
    }
}

fn map_lines(text: &str, anchor: usize, primary: usize, mut f: impl FnMut(usize, &str) -> String) -> Edit {
    let lines = split_lines(text);
    let (first, last) = line_span(text, anchor, primary);
    let mut out = String::new();
    let mut new_anchor = 0;
    let mut new_primary = 0;
    // Characters written so far, counted as they go: counting `out` again for every line made
    // a script of many lines cost the square of its length.
    let mut written = 0usize;
    for (i, (content, nl)) in lines.iter().enumerate() {
        let start = written;
        let body = if (first..=last).contains(&i) { f(i, content) } else { content.clone() };
        out.push_str(&body);
        written += body.chars().count();
        if *nl {
            out.push('\n');
            written += 1;
        }
        if i == first {
            new_anchor = start;
        }
        if i == last {
            new_primary = written;
        }
    }
    Edit { text: out, anchor: new_anchor, primary: new_primary, marks: Vec::new() }
}

/// Indents each whole line the selection covers.
pub fn indent_lines(text: &str, anchor: usize, primary: usize) -> Edit {
    map_lines(text, anchor, primary, |_, content| format!("{INDENT}{content}"))
}

fn outdent_count(content: &str) -> usize {
    let spaces = content.chars().take_while(|c| *c == ' ').count();
    if spaces >= INDENT.chars().count() {
        INDENT.chars().count()
    } else if content.starts_with('\t') {
        1
    } else {
        spaces
    }
}

/// Removes one indent level from each whole line the selection covers.
pub fn outdent_lines(text: &str, anchor: usize, primary: usize) -> Edit {
    map_lines(text, anchor, primary, |_, content| {
        let n = outdent_count(content);
        content.chars().skip(n).collect()
    })
}

fn blank_line(content: &str) -> bool {
    content.trim().is_empty()
}

/// Puts `//` at column 0 of each non-blank line, or removes it when every such line already
/// starts that way. A blank line is left as it is and does not decide the direction.
pub fn toggle_comment(text: &str, anchor: usize, primary: usize) -> Edit {
    let lines = split_lines(text);
    let (first, last) = line_span(text, anchor, primary);
    let uncomment = lines.iter().enumerate().filter(|(i, _)| (first..=last).contains(i)).map(|(_, (c, _))| c.as_str()).filter(|c| !blank_line(c)).all(|c| c.starts_with("//"))
        && lines.iter().enumerate().any(|(i, (c, _))| (first..=last).contains(&i) && !blank_line(c));
    map_lines(text, anchor, primary, |_, content| {
        if blank_line(content) {
            content.to_string()
        } else if uncomment {
            content.strip_prefix("//").unwrap_or(content).to_string()
        } else {
            format!("//{content}")
        }
    })
}

/// Copies the line under `at` onto the next line. The caret lands on the copy, in the same
/// column. The line is the one `at` sits on, not the whole selection.
pub fn duplicate_line(text: &str, at: usize) -> Edit {
    let lines = split_lines(text);
    let starts = line_starts(&lines);
    let len = text.chars().count();
    let at = at.min(len);
    let i = starts.iter().rposition(|&s| s <= at).unwrap_or(0);
    let Some((content, nl)) = lines.get(i) else {
        return Edit { text: text.to_string(), anchor: 0, primary: 0, marks: Vec::new() };
    };
    let col = at.saturating_sub(starts[i]).min(content.chars().count());
    let mut out = String::new();
    let mut caret = 0;
    for (j, (line, has_nl)) in lines.iter().enumerate() {
        out.push_str(line);
        if *has_nl {
            out.push('\n');
        }
        if j == i {
            if *nl {
                caret = out.chars().count() + col;
                out.push_str(content);
                out.push('\n');
            } else {
                out.push('\n');
                caret = out.chars().count() + col;
                out.push_str(content);
            }
        }
    }
    Edit { text: out, anchor: caret, primary: caret, marks: Vec::new() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lead(line: &str) -> usize {
        line.chars().take_while(|c| *c == ' ' || *c == '\t').count()
    }

    fn between(edit: &Edit) -> (char, char) {
        let chars = chars_of(&edit.text);
        let at = edit.primary.min(chars.len());
        let before = if at == 0 { '\0' } else { chars[at - 1] };
        let after = chars.get(at).copied().unwrap_or('\0');
        (before, after)
    }

    #[test]
    fn a_typed_opener_inserts_its_closer_and_the_same_closer_steps_over_only_that_one() {
        let opened = type_char("", 0, '(', &[]).expect("an opener pairs");
        assert_eq!(between(&opened), ('(', ')'), "the caret sits between the pair");
        assert!(opened.marks.iter().any(|m| m.ch == ')'));
        let stepped = type_char(&opened.text, opened.primary, ')', &opened.marks).expect("the inserted closer steps over");
        assert_eq!(stepped.text, opened.text, "stepping over does not insert a second closer");
        assert!(stepped.primary > opened.primary);
        assert!(type_char("()", 1, ')', &[]).is_none(), "a closer the editor did not insert is typed as itself");
        let quoted = type_char("x", 1, '"', &[]).expect("a quote pairs");
        assert_eq!(between(&quoted), ('"', '"'));
    }

    #[test]
    fn return_keeps_the_line_indent_and_opens_a_brace_pair() {
        let src = "\t  foo";
        let kept = on_return(src, src.chars().count(), src.chars().count(), &[]);
        let lines: Vec<&str> = kept.text.split('\n').collect();
        assert!(lines.len() > 1);
        assert_eq!(lead(lines[0]), lead(lines[1]), "the new line keeps this line's indent");
        assert!(lines[0].trim_end().ends_with("foo") && lines[1].trim().is_empty());

        let opened = on_return("  { } else", 4, 4, &[]);
        let lines: Vec<&str> = opened.text.split('\n').collect();
        assert!(lines.len() >= 3, "the closer moves onto its own line: {lines:?}");
        assert!(lines.last().is_some_and(|l| l.trim_start().starts_with('}') && l.contains("else")), "what followed the closer stays with it");
        assert!(lead(lines[1]) > lead(lines[0]), "the line between is indented further than the line that holds the brace");
        assert_eq!(lead(lines[0]), lead(lines.last().copied().unwrap_or("")), "the closer keeps the outer indent");
        let at = opened.primary;
        assert_eq!(opened.text.chars().take(at).filter(|c| *c == '\n').count(), 1, "the caret is on the line between");
    }

    #[test]
    fn indent_and_outdent_cover_whole_lines_and_undo_each_other() {
        let src = "é\nà\nend";
        // The end sits on the first character of the last line, so that line is not part of it.
        let end = "é\nà\n".chars().count();
        let once = indent_lines(src, 0, end);
        let lines: Vec<&str> = once.text.split('\n').collect();
        assert!(lead(lines[0]) > 0 && lead(lines[1]) > 0);
        assert_eq!(lead(lines[2]), 0, "a line the selection only ends on is left alone");
        assert!(lines[0].contains('é') && lines[1].contains('à'), "characters, not bytes");
        let back = outdent_lines(&once.text, once.anchor, once.primary);
        assert_eq!(back.text, src, "outdent gives back what indent added");
        assert!(back.primary > back.anchor, "the selection still covers more than a caret");
        let tabbed = "\tcode";
        let out = outdent_lines(tabbed, 0, tabbed.chars().count());
        assert!(lead(&out.text) < lead(tabbed));
        assert!(out.text.contains("code"));
    }

    #[test]
    fn comment_toggle_uses_the_line_start_and_skips_blank_lines() {
        let src = "keep\n\n    // not yet";
        let on = toggle_comment(src, 0, src.chars().count());
        let lines: Vec<&str> = on.text.split('\n').collect();
        assert!(lines[0].starts_with("//") && !lines[0][2..].starts_with("//"), "the mark goes at column 0");
        assert!(lines[1].trim().is_empty(), "a blank line is unchanged");
        assert!(lines[2].starts_with("//"), "an indented comment is not already toggled");
        let off = toggle_comment(&on.text, on.anchor, on.primary);
        assert_eq!(off.text, src);
        let only = toggle_comment("//keep\n//too", 0, 6);
        assert!(!only.text.lines().next().unwrap_or("").starts_with("//"));
        assert!(only.text.lines().nth(1).unwrap_or("").starts_with("//"), "a line the selection does not cover stays");
        let docs = toggle_comment("/// doc", 0, 1);
        assert!(docs.text.starts_with('/') && !docs.text.starts_with("//"), "one // comes off, even from ///");
        let blanks = "\n  \n";
        assert_eq!(toggle_comment(blanks, 0, blanks.chars().count()).text, blanks, "only blank lines change nothing");
    }

    #[test]
    fn duplicate_line_copies_the_caret_line_and_moves_the_caret_with_it() {
        let src = "alpha\nbeta";
        let at = 2;
        let dup = duplicate_line(src, at);
        let lines: Vec<&str> = dup.text.split('\n').collect();
        assert_eq!(lines[0], lines[1], "the copy is the line the caret was on");
        assert_eq!(lines.get(2).copied(), Some("beta"));
        let col = dup.primary - lines[0].chars().count() - 1;
        assert_eq!(col, at, "the caret keeps its column on the copy");
        let bare = duplicate_line("end", 3);
        assert!(bare.text.starts_with("end\n") && bare.text.ends_with("end"), "a last line with no newline still copies");
    }
}
