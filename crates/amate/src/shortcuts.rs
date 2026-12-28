//! Which key does what. The table and its source are in `docs/atajos.md`.

use amate_core::command::{Command, Motion};
use eframe::egui::{Key, KeyboardShortcut, Modifiers};

use crate::action::Action;

const COMMAND_SHIFT: Modifiers = Modifiers::COMMAND.plus(Modifiers::SHIFT);
const COMMAND_ALT: Modifiers = Modifiers::COMMAND.plus(Modifiers::ALT);
const CTRL_SHIFT: Modifiers = Modifiers::CTRL.plus(Modifiers::SHIFT);
const IS_MAC: bool = cfg!(target_os = "macos");

const fn on(modifiers: Modifiers, key: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(modifiers, key)
}

/// `COMMAND` is Cmd on macOS and Ctrl elsewhere (Q23). The first entry of an action is the one
/// that menus show.
static BINDINGS: [(Action, KeyboardShortcut); 21] = [
    (Action::New, on(Modifiers::COMMAND, Key::N)),
    (Action::Open, on(Modifiers::COMMAND, Key::O)),
    (Action::Save, on(Modifiers::COMMAND, Key::S)),
    (Action::SaveAs, on(COMMAND_ALT, Key::S)),
    (Action::SaveAll, on(COMMAND_SHIFT, Key::S)),
    (Action::Close, on(Modifiers::COMMAND, Key::W)),
    // macOS reserves Cmd+Tab, so tabs change with Ctrl on every system.
    (Action::NextTab, on(Modifiers::CTRL, Key::Tab)),
    (Action::NextTab, on(Modifiers::COMMAND, Key::PageDown)),
    (Action::PreviousTab, on(CTRL_SHIFT, Key::Tab)),
    (Action::PreviousTab, on(Modifiers::COMMAND, Key::PageUp)),
    (
        Action::Document(Command::Undo),
        on(Modifiers::COMMAND, Key::Z),
    ),
    (
        Action::Document(Command::Undo),
        on(Modifiers::ALT, Key::Backspace),
    ),
    (
        Action::Document(Command::Redo),
        on(Modifiers::COMMAND, Key::Y),
    ),
    (Action::Document(Command::Redo), on(COMMAND_SHIFT, Key::Z)),
    // egui turns Cmd/Ctrl+X, C and V into clipboard events before they get here; these entries
    // label the menus.
    (Action::Cut, on(Modifiers::COMMAND, Key::X)),
    (Action::Cut, on(Modifiers::SHIFT, Key::Delete)),
    (Action::Copy, on(Modifiers::COMMAND, Key::C)),
    (Action::Copy, on(Modifiers::COMMAND, Key::Insert)),
    (Action::Paste, on(Modifiers::COMMAND, Key::V)),
    (Action::Paste, on(Modifiers::SHIFT, Key::Insert)),
    (
        Action::Document(Command::SelectAll),
        on(Modifiers::COMMAND, Key::A),
    ),
];

/// Alt+F4 closes the window through the system; only macOS sends its shortcut to the program.
const MAC_QUIT: KeyboardShortcut = on(Modifiers::COMMAND, Key::Q);

pub fn action_for(key: Key, modifiers: Modifiers) -> Option<Action> {
    if IS_MAC {
        if key == MAC_QUIT.logical_key && modifiers.matches_exact(MAC_QUIT.modifiers) {
            return Some(Action::Quit);
        }
        // On macOS, Option+Backspace deletes a word.
        if key == Key::Backspace {
            return None;
        }
    }
    BINDINGS
        .iter()
        .find(|(_, shortcut)| {
            shortcut.logical_key == key && modifiers.matches_exact(shortcut.modifiers)
        })
        .map(|(action, _)| action.clone())
}

pub fn shortcut_of(action: &Action) -> Option<KeyboardShortcut> {
    if IS_MAC && *action == Action::Quit {
        return Some(MAC_QUIT);
    }
    BINDINGS
        .iter()
        .find(|(bound, _)| bound == action)
        .map(|(_, shortcut)| *shortcut)
}

/// Keys that only mean something while the text has the focus.
pub fn editing_command(key: Key, modifiers: Modifiers) -> Option<Command> {
    // macOS moves by word with Option and to the edges with Cmd; elsewhere Ctrl moves by word.
    let (by_word, to_edge) = if IS_MAC {
        (modifiers.alt, modifiers.command)
    } else {
        (modifiers.command, false)
    };
    if !IS_MAC && modifiers.alt {
        return None; // Alt+Shift+arrows select columns, which arrive with Hito 2.
    }
    let motion = match key {
        Key::ArrowLeft if to_edge => Motion::LineStart,
        Key::ArrowRight if to_edge => Motion::LineEnd,
        Key::ArrowUp if to_edge => Motion::DocumentStart,
        Key::ArrowDown if to_edge => Motion::DocumentEnd,
        Key::ArrowLeft if by_word => Motion::WordLeft,
        Key::ArrowRight if by_word => Motion::WordRight,
        Key::ArrowLeft => Motion::Left,
        Key::ArrowRight => Motion::Right,
        Key::ArrowUp if !by_word => Motion::Up,
        Key::ArrowDown if !by_word => Motion::Down,
        Key::PageUp => Motion::PageUp,
        Key::PageDown => Motion::PageDown,
        Key::Home if modifiers.command => Motion::DocumentStart,
        Key::End if modifiers.command => Motion::DocumentEnd,
        Key::Home => Motion::LineStart,
        Key::End => Motion::LineEnd,
        _ => return deleting_or_inserting(key, modifiers, by_word),
    };
    Some(if modifiers.shift {
        Command::Select(motion)
    } else {
        Command::Move(motion)
    })
}

fn deleting_or_inserting(key: Key, modifiers: Modifiers, by_word: bool) -> Option<Command> {
    match key {
        Key::Backspace if by_word && !modifiers.shift => Some(Command::DeleteWordBackward),
        Key::Delete if by_word && !modifiers.shift => Some(Command::DeleteWordForward),
        Key::Backspace if !by_word => Some(Command::DeleteBackward),
        Key::Delete if modifiers.is_none() => Some(Command::DeleteForward),
        Key::Enter if !modifiers.command => Some(Command::InsertNewline),
        Key::Tab if modifiers.is_none() => Some(Command::InsertText("\t".to_owned())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_shortcut_does_two_things() {
        for (index, (action, shortcut)) in BINDINGS.iter().enumerate() {
            for (other, repeated) in &BINDINGS[index + 1..] {
                assert!(shortcut != repeated, "{action:?} and {other:?}");
            }
        }
    }

    #[test]
    fn extra_modifiers_do_not_trigger_the_shorter_shortcut() {
        let command = if IS_MAC {
            Modifiers::MAC_CMD | Modifiers::COMMAND
        } else {
            Modifiers::CTRL | Modifiers::COMMAND
        };
        assert_eq!(action_for(Key::S, command), Some(Action::Save));
        assert_eq!(
            action_for(Key::S, command | Modifiers::SHIFT),
            Some(Action::SaveAll)
        );
        assert_eq!(
            action_for(Key::S, command | Modifiers::ALT),
            Some(Action::SaveAs)
        );
        assert_eq!(action_for(Key::S, Modifiers::NONE), None);
    }
}
