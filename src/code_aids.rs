//! Which key the script editor handles itself. The text transforms live in
//! [`anicraft_engine::script_aids`]; this only decides between a typing edit and a command.

use anicraft_engine::script_aids::{self, Edit, Mark, INDENT};

/// A key the editor claims while it has focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Char(char),
    Return,
    Tab { shift: bool },
}

/// What to do with that key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Aid {
    /// Change the buffer as part of the current burst of typing.
    Type(Edit),
    /// A registered command. The editor passes the current selection.
    Command(&'static str),
}

/// `None` when the editor should leave the key to the text field (a character that is not
/// a pair, or a character typed over a selection).
pub fn aid(text: &str, anchor: usize, primary: usize, press: Press, marks: &[Mark]) -> Option<Aid> {
    match press {
        Press::Char(ch) => {
            if anchor != primary {
                return None;
            }
            script_aids::type_char(text, primary, ch, marks).map(Aid::Type)
        }
        Press::Return => Some(Aid::Type(script_aids::on_return(text, anchor, primary, marks))),
        Press::Tab { shift: true } => Some(Aid::Command("script.outdent")),
        Press::Tab { shift: false } if script_aids::spans_lines(text, anchor, primary) => Some(Aid::Command("script.indent")),
        Press::Tab { shift: false } => Some(Aid::Type(script_aids::insert_snippet(text, anchor, primary, INDENT, marks))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lead(line: &str) -> usize {
        line.chars().take_while(|c| *c == ' ' || *c == '\t').count()
    }

    #[test]
    fn tab_inserts_spaces_on_one_line_and_indents_when_the_selection_covers_more() {
        let one = aid("keep", 4, 4, Press::Tab { shift: false }, &[]).expect("tab does something");
        let Aid::Type(edit) = one else { panic!("a caret tab is typing, not the indent command") };
        assert!(edit.text.starts_with("keep") && edit.text.chars().any(char::is_whitespace), "spaces go in at the caret: {}", edit.text);
        let src = "aa\nbb";
        let end = src.chars().count();
        assert!(matches!(aid(src, 0, end, Press::Tab { shift: false }, &[]), Some(Aid::Command("script.indent"))));
        // A selection that runs to the next line's first character still holds the newline.
        let at_next = "aa\n".chars().count();
        assert!(matches!(aid(src, 0, at_next, Press::Tab { shift: false }, &[]), Some(Aid::Command("script.indent"))));
        assert!(matches!(aid(src, 1, 1, Press::Tab { shift: true }, &[]), Some(Aid::Command("script.outdent"))));
    }

    #[test]
    fn a_character_over_a_selection_is_left_to_the_field() {
        assert!(aid("keep", 0, 4, Press::Char('('), &[]).is_none());
        let ret = aid("  x", 3, 3, Press::Return, &[]).expect("return is handled");
        let Aid::Type(edit) = ret else { panic!("return stays a typing edit") };
        assert!(edit.text.chars().filter(|c| *c == '\n').count() > 0);
        assert_eq!(lead(edit.text.lines().nth(1).unwrap_or("")), lead("  x"));
    }
}
