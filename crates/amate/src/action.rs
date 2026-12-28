//! Everything the user can ask for, whether from the keyboard, a menu or a button.

use std::borrow::Cow;

use amate_core::command::Command;
use amate_core::encoding::Encoding;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    New,
    Open,
    Save,
    SaveAs,
    SaveAll,
    /// Closes the active tab.
    Close,
    Quit,
    NextTab,
    PreviousTab,
    Copy,
    Cut,
    /// Asks the system for the clipboard; the text comes back as [`Command::Paste`].
    Paste,
    /// Reads the file again with another encoding.
    ReopenAs(Encoding),
    /// Changes the encoding the file is saved in.
    ConvertTo(Encoding),
    Document(Command),
}

impl Action {
    /// Stable name and key of the label in `locales/`.
    pub fn id(&self) -> Cow<'static, str> {
        Cow::Borrowed(match self {
            Self::New => "file-new",
            Self::Open => "file-open",
            Self::Save => "file-save",
            Self::SaveAs => "file-save-as",
            Self::SaveAll => "file-save-all",
            Self::Close => "file-close",
            Self::Quit => "file-quit",
            Self::NextTab => "tab-next",
            Self::PreviousTab => "tab-previous",
            Self::Copy => "edit-copy",
            Self::Cut => "edit-cut",
            Self::Paste => "edit-paste",
            Self::ReopenAs(encoding) | Self::ConvertTo(encoding) => encoding.name(),
            Self::Document(command) => return command.id(),
        })
    }
}
