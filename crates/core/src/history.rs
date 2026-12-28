//! Linear undo. A typing burst is one step, and the saved state is a point in the history.

use crate::encoding::Encoding;
use crate::selection::Selections;

/// One replacement. Later changes of the same transaction see the text it leaves.
#[derive(Debug)]
pub(crate) struct Change {
    pub(crate) start: usize,
    pub(crate) removed: String,
    pub(crate) inserted: String,
}

#[derive(Debug)]
pub(crate) struct Transaction {
    pub(crate) changes: Vec<Change>,
    pub(crate) before: Selections,
    pub(crate) after: Selections,
    /// Only line breaks changed: carets keep their line and column instead of their offset.
    pub(crate) keeps_lines: bool,
    /// Before and after, when the step also changed the encoding.
    pub(crate) encodings: Option<(Encoding, Encoding)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EditKind {
    Typing,
    Deleting,
    /// Always a step of its own.
    Single,
}

/// shortcut: no memory cap; add one with the degraded mode for files above 10 MB (Q11).
#[derive(Debug)]
pub(crate) struct History {
    done: Vec<Transaction>,
    undone: Vec<Transaction>,
    /// How many steps were done when the document was last saved, while still reachable.
    saved_at: Option<usize>,
    /// The burst that the next edit of the same kind joins.
    open_burst: Option<EditKind>,
}

impl History {
    pub(crate) fn new() -> Self {
        Self {
            done: Vec::new(),
            undone: Vec::new(),
            saved_at: Some(0),
            open_burst: None,
        }
    }

    pub(crate) fn record(&mut self, transaction: Transaction, kind: EditKind) {
        let continues_burst = kind != EditKind::Single
            && self.open_burst == Some(kind)
            && transaction.before.all_empty()
            && self.is_modified();
        if continues_burst && let Some(last) = self.done.last_mut() {
            last.changes.extend(transaction.changes);
            last.after = transaction.after;
            return;
        }
        if self.saved_at.is_some_and(|saved| saved > self.done.len()) {
            self.saved_at = None;
        }
        self.undone.clear();
        self.done.push(transaction);
        self.open_burst = (kind != EditKind::Single).then_some(kind);
    }

    pub(crate) fn end_burst(&mut self) {
        self.open_burst = None;
    }

    /// Lets the caller revert the last step, then files it for redo.
    pub(crate) fn undo_with(&mut self, revert: impl FnOnce(&Transaction)) {
        self.end_burst();
        if let Some(transaction) = self.done.pop() {
            revert(&transaction);
            self.undone.push(transaction);
        }
    }

    pub(crate) fn redo_with(&mut self, apply: impl FnOnce(&Transaction)) {
        self.end_burst();
        if let Some(transaction) = self.undone.pop() {
            apply(&transaction);
            self.done.push(transaction);
        }
    }

    pub(crate) fn can_undo(&self) -> bool {
        !self.done.is_empty()
    }

    pub(crate) fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }

    pub(crate) fn mark_saved(&mut self) {
        self.saved_at = Some(self.done.len());
    }

    pub(crate) fn is_modified(&self) -> bool {
        self.saved_at != Some(self.done.len())
    }
}
