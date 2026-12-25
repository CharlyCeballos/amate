//! Editing through the public API, asserted on what the user would see.

use amate_core::command::{Command, Motion};
use amate_core::document::{Document, ViewId};
use amate_core::encoding::Encoding;
use amate_core::line_ending::{LineEnding, LineEndings};
use amate_core::selection::{Selection, Selections};

fn open(text: &str) -> (Document, ViewId) {
    let mut document = Document::new(text, Encoding::Utf8);
    let view = document.add_view();
    (document, view)
}

fn type_text(document: &mut Document, view: ViewId, text: &str) {
    for character in text.chars() {
        document.execute(view, &Command::InsertText(character.to_string()));
    }
}

fn go(document: &mut Document, view: ViewId, motion: Motion) -> usize {
    document.execute(view, &Command::Move(motion));
    document.selections(view).primary().head
}

fn select(document: &mut Document, view: ViewId, anchor: usize, head: usize) {
    document.set_selections(view, Selections::single(Selection { anchor, head }));
}

#[test]
fn a_typing_burst_is_one_undo_step() {
    let (mut document, view) = open("");
    type_text(&mut document, view, "hola");
    document.execute(view, &Command::InsertNewline);
    type_text(&mut document, view, "mundo");
    document.execute(view, &Command::Undo);
    assert_eq!(document.text().lines().collect::<Vec<_>>(), ["hola"]);
    document.execute(view, &Command::Undo);
    assert_eq!(document.text(), "hola");
    document.execute(view, &Command::Undo);
    assert_eq!(document.text(), "");
    for _ in 0..3 {
        document.execute(view, &Command::Redo);
    }
    assert_eq!(
        document.text().lines().collect::<Vec<_>>(),
        ["hola", "mundo"]
    );
}

#[test]
fn moving_the_caret_ends_the_burst() {
    let (mut document, view) = open("");
    type_text(&mut document, view, "ab");
    go(&mut document, view, Motion::Left);
    type_text(&mut document, view, "X");
    document.execute(view, &Command::Undo);
    assert_eq!(document.text(), "ab");
}

#[test]
fn undo_restores_the_replaced_selection() {
    let (mut document, view) = open("uno dos");
    select(&mut document, view, 7, 4);
    type_text(&mut document, view, "tres");
    assert_eq!(document.text(), "uno tres");
    document.execute(view, &Command::Undo);
    assert_eq!(document.text(), "uno dos");
    assert_eq!(
        document.selections(view).primary(),
        Selection { anchor: 7, head: 4 }
    );
}

#[test]
fn modified_follows_the_saved_point() {
    let (mut document, view) = open("a");
    assert!(!document.is_modified());
    type_text(&mut document, view, "b");
    document.mark_saved();
    // Same burst, but saving must stay reachable by undo.
    type_text(&mut document, view, "c");
    assert!(document.is_modified());
    document.execute(view, &Command::Undo);
    assert_eq!(document.text(), "ba");
    assert!(!document.is_modified());
    document.execute(view, &Command::Undo);
    assert!(document.is_modified());
    // The saved state now lives in a discarded future: nothing may look saved again.
    type_text(&mut document, view, "z");
    document.execute(view, &Command::Undo);
    assert!(document.is_modified());
}

#[test]
fn changing_the_encoding_counts_as_a_change_until_reverted() {
    let (mut document, _) = open("a");
    document.set_encoding(Encoding::Utf16LeBom);
    assert!(document.is_modified());
    assert_eq!(document.to_bytes().unwrap(), b"\xFF\xFEa\0");
    document.set_encoding(Encoding::Utf8);
    assert!(!document.is_modified());
}

#[test]
fn undoing_a_replaced_document_brings_its_encoding_back() {
    for (mine, theirs) in [("año", "aÃ±o"), ("", "")] {
        let (mut document, view) = open(mine);
        type_text(&mut document, view, "x");
        document.execute(view, &Command::Undo);
        document.replace_with(view, &Document::new(theirs, Encoding::Windows1252));
        document.mark_saved();
        let theirs = (theirs.to_owned(), Encoding::Windows1252);
        assert_eq!((document.text(), document.encoding()), theirs);

        document.execute(view, &Command::Undo);
        assert_eq!(document.to_bytes().unwrap(), mine.as_bytes());
        assert_eq!(document.encoding(), Encoding::Utf8);
        assert!(document.is_modified());

        document.execute(view, &Command::Redo);
        assert_eq!((document.text(), document.encoding()), theirs);
        assert!(!document.is_modified());
    }
}

#[test]
fn a_line_break_of_two_characters_acts_as_one() {
    let (mut document, view) = open("a\r\nb");
    go(&mut document, view, Motion::Right);
    assert_eq!(go(&mut document, view, Motion::Right), 3);
    document.execute(view, &Command::DeleteBackward);
    assert_eq!(document.text(), "ab");
}

#[test]
fn the_caret_never_stops_inside_a_visible_character() {
    for cluster in ["e\u{301}", "👨‍👩‍👧", "🇲🇽", "한"] {
        let (mut document, view) = open(&format!("{cluster}x"));
        let width = cluster.chars().count();
        assert_eq!(go(&mut document, view, Motion::Right), width);
        document.execute(view, &Command::DeleteBackward);
        assert_eq!(document.text(), "x");
        document.execute(view, &Command::Undo);
        select(&mut document, view, 0, 0);
        document.execute(view, &Command::DeleteForward);
        assert_eq!(document.text(), "x");
    }
}

#[test]
fn a_click_inside_a_visible_character_lands_on_its_start() {
    let (document, _) = open("a👨‍👩‍👧b\r\n");
    let snapped: Vec<usize> = (0..=9).map(|position| document.snap(position)).collect();
    assert_eq!(snapped, [0, 1, 1, 1, 1, 1, 6, 7, 7, 9]);
}

#[test]
fn every_command_has_its_own_name() {
    let motions = Motion::ALL.iter();
    let mut ids: Vec<String> = motions
        .flat_map(|motion| [Command::Move(*motion), Command::Select(*motion)])
        .chain([
            Command::InsertText(String::new()),
            Command::Paste(String::new()),
            Command::InsertNewline,
            Command::DeleteBackward,
            Command::DeleteForward,
            Command::DeleteWordBackward,
            Command::DeleteWordForward,
            Command::Cut,
            Command::Undo,
            Command::Redo,
            Command::SelectAll,
            Command::ConvertLineEndings(LineEnding::Lf),
            Command::ConvertLineEndings(LineEnding::CrLf),
            Command::ConvertLineEndings(LineEnding::Cr),
        ])
        .map(|command| command.id().into_owned())
        .collect();
    let total = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), total);
    assert!(ids.contains(&"edit-undo".to_owned()) && ids.contains(&"select-word-left".to_owned()));
}

#[test]
fn vertical_moves_remember_the_column() {
    let (mut document, view) = open("abcdef\nab\n\tcdef\n");
    select(&mut document, view, 5, 5);
    assert_eq!(go(&mut document, view, Motion::Down), 9); // end of "ab"
    assert_eq!(go(&mut document, view, Motion::Down), 12); // tab is 4 wide, then "c"
    assert_eq!(go(&mut document, view, Motion::Up), 9);
    assert_eq!(go(&mut document, view, Motion::Up), 5);
    assert_eq!(go(&mut document, view, Motion::Up), 0);
}

#[test]
fn home_toggles_between_the_indentation_and_the_line_start() {
    let (mut document, view) = open("  ab");
    assert_eq!(go(&mut document, view, Motion::LineEnd), 4);
    assert_eq!(go(&mut document, view, Motion::LineStart), 2);
    assert_eq!(go(&mut document, view, Motion::LineStart), 0);
    assert_eq!(go(&mut document, view, Motion::LineStart), 2);
}

#[test]
fn word_moves_stop_at_word_starts() {
    let (mut document, view) = open("uno  dos_2(tres)\ncuatro");
    let stops: Vec<usize> = (0..6)
        .map(|_| go(&mut document, view, Motion::WordRight))
        .collect();
    assert_eq!(stops, [5, 10, 11, 15, 16, 17]);
    let stops: Vec<usize> = (0..6)
        .map(|_| go(&mut document, view, Motion::WordLeft))
        .collect();
    assert_eq!(stops, [16, 15, 11, 10, 5, 0]);
    document.execute(view, &Command::DeleteWordForward);
    assert_eq!(document.text(), "dos_2(tres)\ncuatro");
}

#[test]
fn selecting_with_the_keyboard_and_collapsing() {
    let (mut document, view) = open("abc");
    document.execute(view, &Command::Select(Motion::Right));
    document.execute(view, &Command::Select(Motion::Right));
    assert_eq!(document.copy_text(view), "ab");
    // Without Shift, an arrow collapses to that side of the selection.
    assert_eq!(go(&mut document, view, Motion::Left), 0);
    document.execute(view, &Command::SelectAll);
    assert_eq!(go(&mut document, view, Motion::Right), 3);
}

#[test]
fn cut_and_copy_take_the_whole_line_without_a_selection() {
    let (mut document, view) = open("uno\r\ndos\r\n");
    assert_eq!(document.copy_text(view), "uno\r\n");
    document.execute(view, &Command::Cut);
    assert_eq!(document.text(), "dos\r\n");
}

#[test]
fn line_endings_are_kept_reported_and_converted_only_on_request() {
    let (mut document, view) = open("a\r\nb\nc\r\n");
    assert_eq!(document.line_endings(), LineEndings::Mixed);
    select(&mut document, view, 4, 4);
    document.execute(view, &Command::ConvertLineEndings(LineEnding::Lf));
    assert_eq!(document.text(), "a\nb\nc\n");
    assert_eq!(
        document.line_endings(),
        LineEndings::Uniform(LineEnding::Lf)
    );
    assert_eq!(
        document.selections(view).primary().head,
        3,
        "caret stays after b"
    );
    document.execute(view, &Command::Undo);
    assert_eq!(document.text(), "a\r\nb\nc\r\n");
    assert_eq!(document.selections(view).primary().head, 4);
}

#[test]
fn typed_and_pasted_line_breaks_match_the_file() {
    let (mut document, view) = open("a\r\n");
    document.execute(view, &Command::InsertText("x\ny\rz\r\n".into()));
    document.execute(view, &Command::InsertNewline);
    assert_eq!(document.text(), "x\r\ny\r\nz\r\n\r\na\r\n");
    // A file without line breaks takes the ending the user picks.
    let (mut document, view) = open("a");
    document.execute(view, &Command::ConvertLineEndings(LineEnding::Cr));
    document.execute(view, &Command::InsertNewline);
    assert_eq!(document.text(), "\ra");
}

#[test]
fn several_carets_type_and_delete_together() {
    let (mut document, view) = open("a\nb\nc");
    let carets = [1, 3, 5].map(Selection::caret).to_vec();
    document.set_selections(view, Selections::new(carets, 0));
    type_text(&mut document, view, "12");
    assert_eq!(document.text(), "a12\nb12\nc12");
    document.execute(view, &Command::DeleteBackward);
    assert_eq!(document.text(), "a1\nb1\nc1");
    document.execute(view, &Command::Undo);
    document.execute(view, &Command::Undo);
    assert_eq!(document.text(), "a\nb\nc");
}

#[test]
fn overlapping_word_deletes_do_not_delete_twice() {
    let (mut document, view) = open("x palabra");
    let carets = [5, 9].map(Selection::caret).to_vec();
    document.set_selections(view, Selections::new(carets, 1));
    document.execute(view, &Command::DeleteWordBackward);
    assert_eq!(document.text(), "x ");
}

#[test]
fn a_second_view_keeps_its_place_while_the_first_edits() {
    let (mut document, first) = open("uno dos");
    let second = document.add_view();
    select(&mut document, second, 4, 7);
    type_text(&mut document, first, ">> ");
    assert_eq!(document.copy_text(second), "dos");
    document.execute(second, &Command::Undo);
    assert_eq!(document.text(), "uno dos");
}

#[test]
fn columns_count_what_the_user_sees() {
    let (document, _) = open("\tñe\u{301}x");
    assert_eq!(document.visual_column(0), 0);
    assert_eq!(document.visual_column(1), 4);
    assert_eq!(document.visual_column(4), 6);
}

/// Deterministic generator: a failure always reproduces with the printed seed.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as usize
    }
}

#[test]
fn random_edits_match_a_plain_string_and_undo_completely() {
    const PIECES: [&str; 9] = [
        "a",
        "ñ",
        "\t",
        "\n",
        "\r\n",
        "\r",
        "👨‍👩‍👧",
        "e\u{301}",
        "palabra larga ",
    ];
    for seed in 1..=60 {
        let mut random = Random(seed * 0x9E37_79B9);
        let (mut document, view) = open("uno\r\ndos\ntres\rfin");
        let other = document.add_view();
        let original = document.text();
        let mut model: Vec<char> = original.chars().collect();
        for _ in 0..120 {
            let (a, b) = (random.below(model.len() + 1), random.below(model.len() + 1));
            select(&mut document, view, a, b);
            let piece = PIECES[random.below(PIECES.len())];
            if random.below(4) == 0 {
                document.execute(view, &Command::InsertText(String::new()));
                model.drain(a.min(b)..a.max(b));
            } else {
                // Raw insertion: normalized line breaks have their own test.
                document.replace(view, a.min(b)..a.max(b), piece);
                model.splice(a.min(b)..a.max(b), piece.chars());
            }
            let expected: String = model.iter().collect();
            assert_eq!(document.text(), expected, "seed {seed}");
            let fresh = Document::new(&expected, Encoding::Utf8);
            assert_eq!(document.line_endings(), fresh.line_endings(), "seed {seed}");
            assert_eq!(document.line_count(), fresh.line_count(), "seed {seed}");
            assert!(
                document.max_line_chars() >= fresh.max_line_chars(),
                "seed {seed}"
            );
            assert!(
                document.selections(other).primary().head <= model.len(),
                "seed {seed}"
            );
        }
        let edited = document.text();
        while document.can_undo() {
            document.execute(view, &Command::Undo);
        }
        assert_eq!(document.text(), original, "seed {seed}");
        assert!(!document.is_modified(), "seed {seed}");
        while document.can_redo() {
            document.execute(view, &Command::Redo);
        }
        assert_eq!(document.text(), edited, "seed {seed}");
    }
}

#[test]
fn the_revision_changes_with_the_text_and_a_snapshot_does_not() {
    let mut document = Document::new("one", Encoding::Utf8);
    let view = document.add_view();
    let snapshot = document.snapshot();
    let mut seen = vec![document.revision()];
    document.execute(view, &Command::InsertText("x".into()));
    seen.push(document.revision());
    document.execute(view, &Command::Undo);
    seen.push(document.revision());
    document.set_encoding(Encoding::Utf16LeBom);
    seen.push(document.revision());
    assert!(seen.is_sorted_by(|a, b| a < b), "{seen:?}");

    document.execute(view, &Command::Move(Motion::Right));
    document.mark_saved();
    assert_eq!(Some(&document.revision()), seen.last());
    assert_eq!(snapshot.chunks().collect::<String>(), "one");
}
