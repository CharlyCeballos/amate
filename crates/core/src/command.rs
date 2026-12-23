//! Everything a user can do to a document, as plain data.
//!
//! Shortcuts, menus and tests all go through [`Command`]; macros and the command palette will too.

use std::borrow::Cow;

use crate::line_ending::LineEnding;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    Up,
    Down,
    PageUp,
    PageDown,
    LineStart,
    LineEnd,
    DocumentStart,
    DocumentEnd,
}

impl Motion {
    pub const ALL: [Self; 12] = [
        Self::Left,
        Self::Right,
        Self::WordLeft,
        Self::WordRight,
        Self::Up,
        Self::Down,
        Self::PageUp,
        Self::PageDown,
        Self::LineStart,
        Self::LineEnd,
        Self::DocumentStart,
        Self::DocumentEnd,
    ];

    fn id(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::WordLeft => "word-left",
            Self::WordRight => "word-right",
            Self::Up => "up",
            Self::Down => "down",
            Self::PageUp => "page-up",
            Self::PageDown => "page-down",
            Self::LineStart => "line-start",
            Self::LineEnd => "line-end",
            Self::DocumentStart => "document-start",
            Self::DocumentEnd => "document-end",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Replaces every selection; line breaks in the text become the document's own.
    InsertText(String),
    /// Like typing, but always an undo step of its own.
    Paste(String),
    InsertNewline,
    DeleteBackward,
    DeleteForward,
    DeleteWordBackward,
    DeleteWordForward,
    /// Removes the selection, or the whole line without one. Copy it first with
    /// [`crate::document::Document::copy_text`].
    Cut,
    Undo,
    Redo,
    SelectAll,
    /// Moves the caret and drops the selection.
    Move(Motion),
    /// Moves the caret and extends the selection.
    Select(Motion),
    ConvertLineEndings(LineEnding),
}

impl Command {
    /// Stable name: the key of its label in `locales/`, and later of its shortcut in the settings.
    pub fn id(&self) -> Cow<'static, str> {
        Cow::Borrowed(match self {
            Self::InsertText(_) => "edit-insert-text",
            Self::Paste(_) => "edit-paste",
            Self::InsertNewline => "edit-insert-newline",
            Self::DeleteBackward => "edit-delete-backward",
            Self::DeleteForward => "edit-delete-forward",
            Self::DeleteWordBackward => "edit-delete-word-backward",
            Self::DeleteWordForward => "edit-delete-word-forward",
            Self::Cut => "edit-cut",
            Self::Undo => "edit-undo",
            Self::Redo => "edit-redo",
            Self::SelectAll => "edit-select-all",
            Self::ConvertLineEndings(LineEnding::Lf) => "line-ending-lf",
            Self::ConvertLineEndings(LineEnding::CrLf) => "line-ending-crlf",
            Self::ConvertLineEndings(LineEnding::Cr) => "line-ending-cr",
            Self::Move(motion) => return format!("move-{}", motion.id()).into(),
            Self::Select(motion) => return format!("select-{}", motion.id()).into(),
        })
    }
}
