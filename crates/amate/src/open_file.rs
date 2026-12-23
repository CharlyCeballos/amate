//! One open document: its text, where it lives on disk and how it is shown.

use std::path::{Path, PathBuf};

use amate_core::command::{Command, Motion};
use amate_core::document::{Document, ViewId};
use amate_core::encoding::Encoding;
use amate_core::selection::{Selection, Selections};
use amate_io::session::{SessionTab, Unsaved};
use amate_io::{DiskStamp, LoadedFile};

use crate::args::Target;
use crate::editor_view::{Reveal, Scroll};
use crate::i18n::Texts;

pub struct OpenFile {
    pub document: Document,
    pub view: ViewId,
    pub path: Option<PathBuf>,
    /// Number in the name of a document that was never saved.
    pub untitled_number: u32,
    /// The version on disk this text came from or was saved as. `None` if the disk has none.
    pub stamp: Option<DiskStamp>,
    /// The disk does not hold this text even if nothing was typed: the file is missing, the user
    /// kept this version over a newer one, or the text comes from an earlier session.
    pub detached: bool,
    /// The user chose to lose the changes while quitting.
    pub discarded: bool,
    pub scroll: Scroll,
    /// Text an input method is still composing, shown at the caret but not yet in the document.
    pub preedit: String,
}

impl OpenFile {
    fn new(mut document: Document, path: Option<PathBuf>) -> Self {
        Self {
            view: document.add_view(),
            document,
            path,
            untitled_number: 0,
            stamp: None,
            detached: false,
            discarded: false,
            scroll: Scroll::default(),
            preedit: String::new(),
        }
    }

    pub fn untitled(number: u32) -> Self {
        Self {
            untitled_number: number,
            ..Self::new(Document::new("", Encoding::Utf8), None)
        }
    }

    /// A path from the command line that does not exist yet; saving creates it.
    pub fn missing(path: PathBuf) -> Self {
        Self {
            detached: true,
            ..Self::new(Document::new("", Encoding::Utf8), Some(path))
        }
    }

    pub fn loaded(path: PathBuf, loaded: LoadedFile) -> Self {
        Self {
            stamp: Some(loaded.stamp),
            ..Self::new(loaded.document, Some(path))
        }
    }

    /// Text from an earlier session that was never saved.
    pub fn restored(tab: SessionTab, unsaved: Unsaved) -> Self {
        let encoding = tab.encoding.unwrap_or(Encoding::Utf8);
        let document = Document::from_snapshot(unsaved.text, encoding);
        let mut file = Self {
            untitled_number: tab.untitled,
            stamp: tab.stamp,
            detached: true,
            ..Self::new(document, tab.path)
        };
        file.go_to(Target {
            line: tab.line,
            column: tab.column,
        });
        file
    }

    /// What to keep for the next session, if anything. `id` names the copy of the text.
    pub fn to_session(&self, id: u64) -> Option<SessionTab> {
        let unsaved = self.needs_saving().then(|| Unsaved {
            id,
            revision: self.document.revision(),
            text: self.document.snapshot(),
        });
        if self.path.is_none() && (unsaved.is_none() || self.document.len_chars() == 0) {
            return None;
        }
        let caret = self.document.selections(self.view).primary().head;
        let line = self.document.line_of(caret);
        Some(SessionTab {
            path: self.path.clone(),
            untitled: self.untitled_number,
            encoding: Some(self.document.encoding()),
            stamp: self.stamp,
            line: line + 1,
            column: caret - self.document.line_start(line) + 1,
            unsaved,
        })
    }

    pub fn name(&self, texts: &Texts) -> String {
        match &self.path {
            Some(path) => file_name(path),
            None => texts.format("untitled", &[("number", &self.untitled_number.to_string())]),
        }
    }

    pub fn is_unsaved(&self) -> bool {
        self.document.is_modified() || self.detached
    }

    /// Closing now would lose something the user has not agreed to lose.
    pub fn needs_saving(&self) -> bool {
        self.is_unsaved() && !self.discarded
    }

    /// The empty document Amate starts with, which the first opened file replaces.
    pub fn is_pristine(&self) -> bool {
        self.path.is_none() && !self.is_unsaved() && !self.document.can_undo()
    }

    pub fn mark_saved(&mut self, path: PathBuf, stamp: DiskStamp) {
        self.document.mark_saved();
        self.path = Some(path);
        self.stamp = Some(stamp);
        self.detached = false;
    }

    /// Takes the text on disk as one step that can be undone, and keeps the caret's line.
    pub fn reload(&mut self, loaded: LoadedFile) {
        let line = self.caret_line();
        let everything = 0..self.document.len_chars();
        self.document
            .replace(self.view, everything, &loaded.document.text());
        self.document.set_encoding(loaded.document.encoding());
        self.document.mark_saved();
        self.stamp = Some(loaded.stamp);
        self.detached = false;
        self.go_to(Target {
            line: line + 1,
            column: 1,
        });
    }

    /// Runs a command and keeps the caret on screen.
    pub fn execute(&mut self, command: &Command) {
        let line_before = self.caret_line();
        self.document.execute(self.view, command);
        match command {
            Command::SelectAll => return,
            // The page moves with the caret, which stays at the same height.
            Command::Move(Motion::PageUp | Motion::PageDown)
            | Command::Select(Motion::PageUp | Motion::PageDown) => {
                self.scroll
                    .by_lines(self.caret_line() as f64 - line_before as f64);
            }
            _ => {}
        }
        self.scroll.reveal(Reveal::Nearest);
    }

    fn caret_line(&self) -> usize {
        let caret = self.document.selections(self.view).primary().head;
        self.document.line_of(caret)
    }

    /// Past the end of the text or the line, goes to that end.
    pub fn go_to(&mut self, target: Target) {
        let line = target.line.clamp(1, self.document.line_count()) - 1;
        let column = (target.column - 1).min(self.document.line(line).len_chars());
        let position = self.document.snap(self.document.line_start(line) + column);
        let caret = Selections::single(Selection::caret(position));
        self.document.set_selections(self.view, caret);
        self.scroll.reveal(Reveal::Center);
    }
}

pub fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}
