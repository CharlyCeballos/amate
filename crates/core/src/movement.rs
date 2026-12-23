//! Where a caret lands. Steps go by grapheme cluster: what the user sees as one character.

use ropey::{Rope, RopeSlice};
use unicode_segmentation::{GraphemeCursor, GraphemeIncomplete, UnicodeSegmentation};

/// shortcut: fixed tab width until preferences exist (Hito 1, batch C).
pub const TAB_WIDTH: usize = 4;
/// Longer lines count one column per `char`: walking megabytes on every key would freeze the UI.
pub const LONG_LINE_CHARS: usize = 10_000;

const COMBINING_MARKS: std::ops::RangeInclusive<char> = '\u{300}'..='\u{36F}';

pub(crate) fn next_grapheme(rope: &Rope, position: usize) -> usize {
    step_grapheme(rope, position, true)
}

pub(crate) fn previous_grapheme(rope: &Rope, position: usize) -> usize {
    step_grapheme(rope, position, false)
}

fn step_grapheme(rope: &Rope, position: usize, forward: bool) -> usize {
    let byte = rope.char_to_byte(position);
    let (mut chunk, mut chunk_start, ..) = rope.chunk_at_byte(byte);
    let mut cursor = GraphemeCursor::new(byte, rope.len_bytes(), true);
    loop {
        let step = if forward {
            cursor.next_boundary(chunk, chunk_start)
        } else {
            cursor.prev_boundary(chunk, chunk_start)
        };
        match step {
            Ok(Some(boundary)) => return rope.byte_to_char(boundary),
            Ok(None) => return position,
            Err(GraphemeIncomplete::NextChunk) => {
                (chunk, chunk_start, ..) = rope.chunk_at_byte(chunk_start + chunk.len());
            }
            Err(GraphemeIncomplete::PrevChunk) => {
                (chunk, chunk_start, ..) = rope.chunk_at_byte(chunk_start - 1);
            }
            Err(GraphemeIncomplete::PreContext(end)) => {
                let (context, context_start, ..) = rope.chunk_at_byte(end - 1);
                cursor.provide_context(&context[..end - context_start], context_start);
            }
            Err(GraphemeIncomplete::InvalidOffset) => {
                unreachable!("the chunk always contains the cursor")
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CharClass {
    Space,
    LineBreak,
    Word,
    Punctuation,
}

fn classify(character: char) -> CharClass {
    match character {
        '\r' | '\n' => CharClass::LineBreak,
        _ if character.is_whitespace() => CharClass::Space,
        '_' => CharClass::Word,
        _ if character.is_alphanumeric() || COMBINING_MARKS.contains(&character) => CharClass::Word,
        _ => CharClass::Punctuation,
    }
}

/// The start of the next word: past the current run of characters, then past spaces.
pub(crate) fn next_word(rope: &Rope, position: usize) -> usize {
    let mut classes = rope.chars_at(position).map(classify).peekable();
    let Some(&first) = classes.peek() else {
        return position;
    };
    let mut end = position;
    while first != CharClass::Space && classes.next_if_eq(&first).is_some() {
        end += 1;
    }
    while classes.next_if_eq(&CharClass::Space).is_some() {
        end += 1;
    }
    end
}

/// The start of the current word, or of the previous one from its start.
pub(crate) fn previous_word(rope: &Rope, position: usize) -> usize {
    let mut classes = rope.chars_at(position).reversed().map(classify).peekable();
    let mut start = position;
    while classes.next_if_eq(&CharClass::Space).is_some() {
        start -= 1;
    }
    if let Some(&class) = classes.peek() {
        while classes.next_if_eq(&class).is_some() {
            start -= 1;
        }
    }
    start
}

/// The run of same-class characters around `position`, for double-click.
pub(crate) fn word_around(rope: &Rope, position: usize) -> std::ops::Range<usize> {
    let after = rope.chars_at(position).next().map(classify);
    let before = rope.chars_at(position).reversed().next().map(classify);
    // At the end of a word the user means that word, not the space after it.
    let class = match (before, after) {
        (Some(CharClass::Word), other) if other != Some(CharClass::Word) => CharClass::Word,
        (_, Some(class)) => class,
        (Some(class), None) => class,
        (None, None) => return position..position,
    };
    let same = |character: &char| classify(*character) == class;
    let end = position + rope.chars_at(position).take_while(same).count();
    let start = position - rope.chars_at(position).reversed().take_while(same).count();
    start..end
}

/// Line `index` without its line break.
pub(crate) fn line(rope: &Rope, index: usize) -> RopeSlice<'_> {
    let line = rope.line(index);
    let mut end = line.len_chars();
    if end > 0 && line.char(end - 1) == '\n' {
        end -= 1;
        if end > 0 && line.char(end - 1) == '\r' {
            end -= 1;
        }
    } else if end > 0 && line.char(end - 1) == '\r' {
        end -= 1;
    }
    line.slice(..end)
}

pub(crate) fn line_end(rope: &Rope, position: usize) -> usize {
    let index = rope.char_to_line(position);
    rope.line_to_char(index) + line(rope, index).len_chars()
}

/// The first character that is not blank, or the line start when the caret is already there.
pub(crate) fn line_start(rope: &Rope, position: usize) -> usize {
    let index = rope.char_to_line(position);
    let start = rope.line_to_char(index);
    let indentation = line(rope, index)
        .chars()
        .take_while(|character| character.is_whitespace())
        .count();
    if position == start + indentation {
        start
    } else {
        start + indentation
    }
}

/// How many columns `grapheme` takes when it starts at `column`.
fn grapheme_width(grapheme: &str, column: usize) -> usize {
    if grapheme == "\t" {
        TAB_WIDTH - column % TAB_WIDTH
    } else {
        1
    }
}

/// Zero-based column with tabs expanded, as the status bar shows it.
pub(crate) fn visual_column(rope: &Rope, position: usize) -> usize {
    let index = rope.char_to_line(position);
    let start = rope.line_to_char(index);
    if rope.line(index).len_chars() > LONG_LINE_CHARS {
        return position - start;
    }
    let prefix = rope.slice(start..position).to_string();
    prefix.graphemes(true).fold(0, |column, grapheme| {
        column + grapheme_width(grapheme, column)
    })
}

/// The position in line `index` closest to `target`, without passing it.
pub(crate) fn position_at_column(rope: &Rope, index: usize, target: usize) -> usize {
    let start = rope.line_to_char(index);
    let line = line(rope, index);
    if line.len_chars() > LONG_LINE_CHARS {
        return start + target.min(line.len_chars());
    }
    let mut column = 0;
    let mut chars = 0;
    for grapheme in line.to_string().graphemes(true) {
        column += grapheme_width(grapheme, column);
        if column > target {
            break;
        }
        chars += grapheme.chars().count();
    }
    start + chars
}
