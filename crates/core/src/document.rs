//! A document: the text, its undo history, and the carets of every view that shows it.

use std::ops::Range;

use ropey::{Rope, RopeSlice};

use crate::command::{Command, Motion};
use crate::encoding::{EncodeError, Encoding, encode};
use crate::history::{Change, EditKind, History, Transaction};
use crate::line_ending::{LineEnding, LineEndingCounts, LineEndings};
use crate::movement;
use crate::selection::{Selection, Selections};

pub use crate::movement::{LONG_LINE_CHARS, TAB_WIDTH};

/// One place that shows the document, with its own carets. Text and undo are shared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewId(usize);

struct View {
    selections: Selections,
    /// Lines that Page Up and Page Down move, set by the screen.
    page_lines: usize,
    /// Columns that vertical moves aim for, one per selection; empty after any other move.
    goal_columns: Vec<usize>,
}

pub struct Document {
    rope: Rope,
    views: Vec<View>,
    history: History,
    encoding: Encoding,
    saved_encoding: Encoding,
    line_endings: LineEndingCounts,
    /// Used while the text has no line break of its own.
    default_line_ending: LineEnding,
    max_line_chars: usize,
    revision: u64,
}

/// The text at one moment. Cheap to take: it shares memory with the document.
#[derive(Clone, Debug)]
pub struct Snapshot(Rope);

impl Snapshot {
    pub fn chunks(&self) -> impl Iterator<Item = &str> {
        self.0.chunks()
    }
}

impl From<&str> for Snapshot {
    fn from(text: &str) -> Self {
        Self(Rope::from_str(text))
    }
}

impl Document {
    pub fn new(text: &str, encoding: Encoding) -> Self {
        Self::from_snapshot(text.into(), encoding)
    }

    pub fn from_snapshot(Snapshot(rope): Snapshot, encoding: Encoding) -> Self {
        Self {
            views: Vec::new(),
            history: History::new(),
            encoding,
            saved_encoding: encoding,
            line_endings: LineEndingCounts::of(rope.chunks()),
            default_line_ending: LineEnding::platform_default(),
            max_line_chars: rope.lines().map(|line| line.len_chars()).max().unwrap_or(0),
            revision: 0,
            rope,
        }
    }

    pub fn add_view(&mut self) -> ViewId {
        self.views.push(View {
            selections: Selections::single(Selection::caret(0)),
            page_lines: 1,
            goal_columns: Vec::new(),
        });
        ViewId(self.views.len() - 1)
    }

    // --- Reading -------------------------------------------------------------------------------

    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot(self.rope.clone())
    }

    /// Changes whenever the text or the encoding does, also when undoing.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The text in the document's encoding, exactly as it goes to disk.
    pub fn to_bytes(&self) -> Result<Vec<u8>, EncodeError> {
        encode(self.rope.chunks(), self.encoding)
    }

    pub fn len_chars(&self) -> usize {
        self.rope.len_chars()
    }

    pub fn line_count(&self) -> usize {
        self.rope.len_lines()
    }

    /// Line `index` without its line break.
    pub fn line(&self, index: usize) -> RopeSlice<'_> {
        movement::line(&self.rope, index)
    }

    pub fn line_of(&self, position: usize) -> usize {
        self.rope.char_to_line(position)
    }

    pub fn line_start(&self, index: usize) -> usize {
        self.rope.line_to_char(index)
    }

    /// Zero-based column with tabs expanded.
    pub fn visual_column(&self, position: usize) -> usize {
        movement::visual_column(&self.rope, position)
    }

    /// Never less than the longest line; deleting text does not shrink it.
    pub fn max_line_chars(&self) -> usize {
        self.max_line_chars
    }

    pub fn line_endings(&self) -> LineEndings {
        self.line_endings
            .summary()
            .unwrap_or(LineEndings::Uniform(self.default_line_ending))
    }

    pub fn encoding(&self) -> Encoding {
        self.encoding
    }

    /// Changes how the text is saved, not the text. Fails later, on save, if it does not fit.
    pub fn set_encoding(&mut self, encoding: Encoding) {
        self.encoding = encoding;
        self.revision += 1;
    }

    pub fn is_modified(&self) -> bool {
        self.history.is_modified() || self.encoding != self.saved_encoding
    }

    pub fn mark_saved(&mut self) {
        self.history.mark_saved();
        self.saved_encoding = self.encoding;
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    // --- Selections ----------------------------------------------------------------------------

    pub fn selections(&self, view: ViewId) -> &Selections {
        &self.views[view.0].selections
    }

    /// Positions past the end are moved to the end.
    pub fn set_selections(&mut self, view: ViewId, selections: Selections) {
        let end = self.rope.len_chars();
        self.history.end_burst();
        self.views[view.0].goal_columns.clear();
        self.views[view.0].selections = selections.map(|selection| Selection {
            anchor: selection.anchor.min(end),
            head: selection.head.min(end),
        });
    }

    pub fn set_page_lines(&mut self, view: ViewId, lines: usize) {
        self.views[view.0].page_lines = lines.max(1);
    }

    /// The start of the visible character that `position` falls inside of, or `position` itself.
    pub fn snap(&self, position: usize) -> usize {
        let start = movement::previous_grapheme(&self.rope, position);
        if movement::next_grapheme(&self.rope, start) == position {
            position
        } else {
            start
        }
    }

    pub fn word_around(&self, position: usize) -> Range<usize> {
        movement::word_around(&self.rope, position)
    }

    /// Line `index` with its line break.
    pub fn line_range(&self, index: usize) -> Range<usize> {
        let end = if index + 1 < self.rope.len_lines() {
            self.rope.line_to_char(index + 1)
        } else {
            self.rope.len_chars()
        };
        self.rope.line_to_char(index)..end
    }

    /// What Copy and Cut take: the selected text, or the whole line without a selection.
    pub fn copy_text(&self, view: ViewId) -> String {
        let ranges = self.copied_ranges(view);
        let separator = if self.selections(view).all_empty() {
            ""
        } else {
            self.typed_line_ending().as_str()
        };
        let parts: Vec<String> = ranges
            .into_iter()
            .map(|range| self.rope.slice(range).to_string())
            .collect();
        parts.join(separator)
    }

    fn copied_ranges(&self, view: ViewId) -> Vec<Range<usize>> {
        let selections = self.selections(view);
        if selections.all_empty() {
            let mut lines: Vec<usize> = selections.iter().map(|s| self.line_of(s.head)).collect();
            lines.dedup();
            return lines
                .into_iter()
                .map(|line| self.line_range(line))
                .collect();
        }
        selections
            .iter()
            .filter(|selection| !selection.is_empty())
            .map(Selection::range)
            .collect()
    }

    // --- Commands ------------------------------------------------------------------------------

    pub fn execute(&mut self, view: ViewId, command: &Command) {
        match command {
            Command::InsertText(text) => self.insert(view, EditKind::Typing, text),
            Command::Paste(text) => self.insert(view, EditKind::Single, text),
            Command::InsertNewline => self.insert(view, EditKind::Single, "\n"),
            Command::DeleteBackward => self.delete(view, movement::previous_grapheme),
            Command::DeleteForward => self.delete(view, movement::next_grapheme),
            Command::DeleteWordBackward => self.delete(view, movement::previous_word),
            Command::DeleteWordForward => self.delete(view, movement::next_word),
            Command::Cut => {
                let ranges = self.copied_ranges(view);
                let edits = ranges.into_iter().map(|range| (range, String::new()));
                self.edit(view, EditKind::Single, edits.collect());
            }
            Command::Undo => self.undo(view),
            Command::Redo => self.redo(view),
            Command::SelectAll => {
                let all = Selection {
                    anchor: 0,
                    head: self.rope.len_chars(),
                };
                self.set_selections(view, Selections::single(all));
            }
            Command::Move(motion) => self.move_carets(view, *motion, false),
            Command::Select(motion) => self.move_carets(view, *motion, true),
            Command::ConvertLineEndings(target) => self.convert_line_endings(view, *target),
        }
    }

    /// Replaces a range with the exact text given, as one undo step.
    pub fn replace(&mut self, view: ViewId, range: Range<usize>, text: &str) {
        self.edit(view, EditKind::Single, vec![(range, text.to_owned())]);
    }

    /// Takes the text and the encoding of `other` as one undo step: undoing only the text would
    /// save it in an encoding that was never its own.
    pub fn replace_with(&mut self, view: ViewId, other: &Self) {
        let before = self.selections(view).clone();
        let (removed, inserted) = (self.text(), other.text());
        self.splice(0, self.rope.len_chars(), &inserted);
        let encodings = Some((self.encoding, other.encoding));
        self.set_encoding(other.encoding);
        let transaction = Transaction {
            changes: vec![Change {
                start: 0,
                removed,
                inserted,
            }],
            before,
            after: self.selections(view).clone(),
            keeps_lines: false,
            encodings,
        };
        self.history.record(transaction, EditKind::Single);
    }

    fn typed_line_ending(&self) -> LineEnding {
        match self.line_endings() {
            LineEndings::Uniform(line_ending) => line_ending,
            LineEndings::Mixed => self.line_endings.most_common(),
        }
    }

    fn insert(&mut self, view: ViewId, kind: EditKind, text: &str) {
        let text = self.typed_line_ending().normalize(text);
        let kind = if text.contains(['\r', '\n']) {
            EditKind::Single
        } else {
            kind
        };
        let edits = self
            .selections(view)
            .iter()
            .map(|selection| (selection.range(), text.clone()))
            .collect();
        self.edit(view, kind, edits);
    }

    /// Deletes the selected text; without a selection, from the caret to where `step` lands.
    fn delete(&mut self, view: ViewId, step: fn(&Rope, usize) -> usize) {
        let edits = self
            .selections(view)
            .iter()
            .map(|selection| {
                let range = if selection.is_empty() {
                    let target = step(&self.rope, selection.head);
                    target.min(selection.head)..target.max(selection.head)
                } else {
                    selection.range()
                };
                (range, String::new())
            })
            .collect();
        self.edit(view, EditKind::Deleting, edits);
    }

    /// Applies replacements given in the current text's positions, sorted by start. The view's
    /// carets end up after each inserted text.
    fn edit(&mut self, view: ViewId, kind: EditKind, edits: Vec<(Range<usize>, String)>) {
        if edits
            .iter()
            .all(|(range, text)| range.is_empty() && text.is_empty())
        {
            return;
        }
        let before = self.selections(view).clone();
        let mut changes = Vec::with_capacity(edits.len());
        let mut carets = Vec::with_capacity(edits.len());
        let (mut added, mut removed, mut previous_end) = (0, 0, 0);
        for (range, inserted) in edits {
            // Neighboring word deletes can overlap; each character goes away only once.
            let start = range.start.max(previous_end);
            let end = range.end.max(start);
            previous_end = end;
            let shifted = start + added - removed;
            let change = Change {
                start: shifted,
                removed: self
                    .rope
                    .slice(shifted..shifted + (end - start))
                    .to_string(),
                inserted,
            };
            let inserted_chars = change.inserted.chars().count();
            self.splice(shifted, end - start, &change.inserted);
            added += inserted_chars;
            removed += end - start;
            carets.push(Selection::caret(shifted + inserted_chars));
            changes.push(change);
        }
        let after = Selections::new(carets, 0);
        self.place(view, &after);
        let transaction = Transaction {
            changes,
            before,
            after,
            keeps_lines: false,
            encodings: None,
        };
        self.history.record(transaction, kind);
    }

    /// The only place that changes the text. Every view's carets follow.
    fn splice(&mut self, start: usize, removed_chars: usize, inserted: &str) {
        // One character on each side: an edit can join or split a CRLF.
        let count_around = |rope: &Rope, end: usize| {
            let context = start.saturating_sub(1)..(end + 1).min(rope.len_chars());
            LineEndingCounts::of(rope.slice(context).chunks())
        };
        self.revision += 1;
        let removed_end = start + removed_chars;
        let before = count_around(&self.rope, removed_end);
        self.rope.remove(start..removed_end);
        self.rope.insert(start, inserted);
        let inserted_chars = inserted.chars().count();
        let inserted_end = start + inserted_chars;
        let after = count_around(&self.rope, inserted_end);
        self.line_endings.swap(before, after);

        for index in self.rope.char_to_line(start)..=self.rope.char_to_line(inserted_end) {
            self.max_line_chars = self.max_line_chars.max(self.rope.line(index).len_chars());
        }

        let follow = |position: usize| {
            if position <= start {
                position
            } else if position >= removed_end {
                position - removed_chars + inserted_chars
            } else {
                start
            }
        };
        for view in &mut self.views {
            view.goal_columns.clear();
            view.selections = view.selections.map(|selection| Selection {
                anchor: follow(selection.anchor),
                head: follow(selection.head),
            });
        }
    }

    fn place(&mut self, view: ViewId, selections: &Selections) {
        self.views[view.0].selections = selections.clone();
    }

    fn undo(&mut self, view: ViewId) {
        // Taken out so the closure can change the document; `History::new` does not allocate.
        let mut history = std::mem::replace(&mut self.history, History::new());
        history.undo_with(|transaction| {
            let lines = self.lines_to_keep(transaction);
            for change in transaction.changes.iter().rev() {
                self.splice(
                    change.start,
                    change.inserted.chars().count(),
                    &change.removed,
                );
            }
            self.restore_lines(lines);
            self.place(view, &transaction.before);
            if let Some((before, _)) = transaction.encodings {
                self.encoding = before;
            }
        });
        self.history = history;
    }

    fn redo(&mut self, view: ViewId) {
        let mut history = std::mem::replace(&mut self.history, History::new());
        history.redo_with(|transaction| {
            let lines = self.lines_to_keep(transaction);
            for change in &transaction.changes {
                self.splice(
                    change.start,
                    change.removed.chars().count(),
                    &change.inserted,
                );
            }
            self.restore_lines(lines);
            self.place(view, &transaction.after);
            if let Some((_, after)) = transaction.encodings {
                self.encoding = after;
            }
        });
        self.history = history;
    }

    fn convert_line_endings(&mut self, view: ViewId, target: LineEnding) {
        self.default_line_ending = target;
        if self.line_endings() == LineEndings::Uniform(target) {
            return;
        }
        let before = self.selections(view).clone();
        let removed = self.text();
        let inserted = target.normalize(&removed);
        let lines = self.caret_lines();
        self.splice(0, self.rope.len_chars(), &inserted);
        self.restore_lines(lines);
        let transaction = Transaction {
            changes: vec![Change {
                start: 0,
                removed,
                inserted,
            }],
            before,
            after: self.selections(view).clone(),
            keeps_lines: true,
            encodings: None,
        };
        self.history.record(transaction, EditKind::Single);
    }

    fn lines_to_keep(&self, transaction: &Transaction) -> Vec<Vec<[LinePosition; 2]>> {
        if transaction.keeps_lines {
            self.caret_lines()
        } else {
            Vec::new()
        }
    }

    /// Every caret of every view as line and column, to survive a change of all line breaks.
    fn caret_lines(&self) -> Vec<Vec<[LinePosition; 2]>> {
        let locate = |position: usize| {
            let line = self.line_of(position);
            LinePosition {
                line,
                chars: position - self.line_start(line),
            }
        };
        self.views
            .iter()
            .map(|view| {
                let selections = view.selections.iter();
                selections
                    .map(|s| [locate(s.anchor), locate(s.head)])
                    .collect()
            })
            .collect()
    }

    /// Undoes what [`Self::splice`] did to the carets. Does nothing with an empty list.
    fn restore_lines(&mut self, lines: Vec<Vec<[LinePosition; 2]>>) {
        for (index, positions) in lines.into_iter().enumerate() {
            let find = |at: LinePosition| {
                self.line_start(at.line) + at.chars.min(self.line(at.line).len_chars())
            };
            let items = positions.into_iter().map(|[anchor, head]| Selection {
                anchor: find(anchor),
                head: find(head),
            });
            let selections = Selections::new(items.collect(), 0);
            self.views[index].selections = selections;
        }
    }

    // --- Movement ------------------------------------------------------------------------------

    fn move_carets(&mut self, view: ViewId, motion: Motion, extend: bool) {
        self.history.end_burst();
        let page = self.views[view.0].page_lines;
        let vertical = match motion {
            Motion::Up => Some((1, false)),
            Motion::Down => Some((1, true)),
            Motion::PageUp => Some((page, false)),
            Motion::PageDown => Some((page, true)),
            _ => None,
        };
        let Some((lines, down)) = vertical else {
            let moved = self.selections(view).map(|selection| {
                let head = self.horizontal_target(selection, motion, extend);
                moved_selection(selection, head, extend)
            });
            self.views[view.0].goal_columns.clear();
            self.views[view.0].selections = moved;
            return;
        };

        let selections = self.selections(view).clone();
        let mut goals = std::mem::take(&mut self.views[view.0].goal_columns);
        if goals.is_empty() {
            goals = selections
                .iter()
                .map(|s| self.visual_column(s.head))
                .collect();
        }
        let mut next_goal = goals.iter();
        let moved = selections.map(|selection| {
            let goal = next_goal.next().copied().unwrap_or(0);
            let head = self.vertical_target(selection.head, lines, down, goal);
            moved_selection(selection, head, extend)
        });
        // Carets that met at the first or last line are one caret now: start over next time.
        if moved.iter().count() == goals.len() {
            self.views[view.0].goal_columns = goals;
        }
        self.views[view.0].selections = moved;
    }

    fn horizontal_target(&self, selection: Selection, motion: Motion, extend: bool) -> usize {
        let head = selection.head;
        let collapses = !extend && !selection.is_empty();
        match motion {
            Motion::Left if collapses => selection.start(),
            Motion::Right if collapses => selection.end(),
            Motion::Left => movement::previous_grapheme(&self.rope, head),
            Motion::Right => movement::next_grapheme(&self.rope, head),
            Motion::WordLeft => movement::previous_word(&self.rope, head),
            Motion::WordRight => movement::next_word(&self.rope, head),
            Motion::LineStart => movement::line_start(&self.rope, head),
            Motion::LineEnd => movement::line_end(&self.rope, head),
            Motion::DocumentStart => 0,
            Motion::DocumentEnd => self.rope.len_chars(),
            Motion::Up | Motion::Down | Motion::PageUp | Motion::PageDown => head,
        }
    }

    /// Above the first line is the start of the text, and below the last one its end.
    fn vertical_target(&self, head: usize, lines: usize, down: bool, goal: usize) -> usize {
        let line = self.line_of(head);
        let last = self.line_count() - 1;
        if down && line == last {
            return self.rope.len_chars();
        }
        if !down && line == 0 {
            return 0;
        }
        let target = if down {
            (line + lines).min(last)
        } else {
            line.saturating_sub(lines)
        };
        movement::position_at_column(&self.rope, target, goal)
    }
}

#[derive(Clone, Copy)]
struct LinePosition {
    line: usize,
    chars: usize,
}

fn moved_selection(selection: Selection, head: usize, extend: bool) -> Selection {
    Selection {
        anchor: if extend { selection.anchor } else { head },
        head,
    }
}
