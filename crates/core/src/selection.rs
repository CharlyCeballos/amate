//! Carets and selected ranges. A view always has at least one.

use std::ops::Range;

/// A selected range; a caret is an empty one. The head is the end that moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
}

impl Selection {
    pub fn caret(position: usize) -> Self {
        Self {
            anchor: position,
            head: position,
        }
    }

    pub fn start(self) -> usize {
        self.anchor.min(self.head)
    }

    pub fn end(self) -> usize {
        self.anchor.max(self.head)
    }

    pub fn range(self) -> Range<usize> {
        self.start()..self.end()
    }

    pub fn is_empty(self) -> bool {
        self.anchor == self.head
    }

    /// Covers both ranges, keeping the direction of whichever one is not a plain caret.
    fn union(self, other: Self) -> Self {
        let directed = if self.is_empty() { other } else { self };
        let (start, end) = (self.start().min(other.start()), self.end().max(other.end()));
        if directed.head < directed.anchor {
            Self {
                anchor: end,
                head: start,
            }
        } else {
            Self {
                anchor: start,
                head: end,
            }
        }
    }
}

/// One or more selections, sorted and never overlapping.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selections {
    items: Vec<Selection>,
    primary: usize,
}

impl Selections {
    pub fn single(selection: Selection) -> Self {
        Self {
            items: vec![selection],
            primary: 0,
        }
    }

    /// `primary` is the index in `items` of the selection the screen follows.
    ///
    /// # Panics
    /// If `items` is empty or `primary` is out of range.
    pub fn new(mut items: Vec<Selection>, primary: usize) -> Self {
        let primary_head = items[primary].head;
        items.sort_by_key(|selection| (selection.start(), selection.end()));
        let mut merged: Vec<Selection> = Vec::with_capacity(items.len());
        for selection in items {
            match merged.last_mut() {
                Some(last) if touches(*last, selection) => *last = last.union(selection),
                _ => merged.push(selection),
            }
        }
        let primary = merged
            .iter()
            .position(|selection| (selection.start()..=selection.end()).contains(&primary_head))
            .unwrap_or(0);
        Self {
            items: merged,
            primary,
        }
    }

    pub fn primary(&self) -> Selection {
        self.items[self.primary]
    }

    pub fn iter(&self) -> impl Iterator<Item = Selection> + '_ {
        self.items.iter().copied()
    }

    pub fn all_empty(&self) -> bool {
        self.iter().all(Selection::is_empty)
    }

    pub(crate) fn map(&self, change: impl FnMut(Selection) -> Selection) -> Self {
        Self::new(self.iter().map(change).collect(), self.primary)
    }
}

/// `next` starts at or after `last`. Adjacent ranges stay apart; a caret on an edge is absorbed.
fn touches(last: Selection, next: Selection) -> bool {
    next.start() < last.end()
        || (next.start() == last.end() && (last.is_empty() || next.is_empty()))
}
