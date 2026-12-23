//! Questions that stand between the user and losing data, and errors they must know about.

use std::io;
use std::path::PathBuf;

use amate_core::encoding::EncodeError;
use amate_io::{LoadError, Replace, SaveError};
use eframe::egui;

use crate::i18n::Texts;

const PROMPT_WIDTH: f32 = 420.0;

pub type TabId = u64;

#[derive(Debug)]
pub enum Prompt {
    Unsaved(TabId),
    /// `saving` tells whether the user was saving or just came back to the window.
    ChangedOnDisk {
        tab: TabId,
        saving: bool,
    },
    /// `path` and `replace` say where the user wanted the text, which can be a new place.
    CannotEncode {
        tab: TabId,
        error: EncodeError,
        line: usize,
        path: PathBuf,
        replace: Replace,
    },
    Message {
        title: String,
        detail: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Save,
    Discard,
    Overwrite,
    Reload,
    Keep,
    SaveAsUtf8,
    /// Also closing the question with Escape, and OK on a message: nothing happens.
    Cancel,
}

impl Prompt {
    pub fn tab(&self) -> Option<TabId> {
        match self {
            Self::Unsaved(tab)
            | Self::ChangedOnDisk { tab, .. }
            | Self::CannotEncode { tab, .. } => Some(*tab),
            Self::Message { .. } => None,
        }
    }

    /// `name` is the document the question is about. The first button is the safe default.
    pub fn show(&self, context: &egui::Context, texts: &Texts, name: &str) -> Option<Answer> {
        let (title, detail) = self.wording(texts, name);
        let mut answer = None;
        let modal = egui::Modal::new(egui::Id::unique("prompt")).show(context, |ui| {
            ui.set_width(PROMPT_WIDTH);
            ui.heading(&title);
            ui.add_space(ui.spacing().item_spacing.y);
            ui.label(&detail);
            ui.add_space(ui.spacing().item_spacing.y * 2.0);
            ui.horizontal(|ui| {
                for (index, (key, choice)) in self.buttons().iter().enumerate() {
                    let button = ui.button(texts.text(key));
                    if index == 0 && ui.memory(|memory| memory.focused().is_none()) {
                        button.request_focus();
                    }
                    if button.clicked() {
                        answer = Some(*choice);
                    }
                }
            });
        });
        // A click outside is easy to make by accident, so only Escape cancels.
        let escaped = context.input(|input| input.key_pressed(egui::Key::Escape));
        answer.or((modal.is_top_modal && escaped).then_some(Answer::Cancel))
    }

    fn buttons(&self) -> &'static [(&'static str, Answer)] {
        match self {
            Self::Unsaved(_) => &[
                ("button-save", Answer::Save),
                ("button-discard", Answer::Discard),
                ("button-cancel", Answer::Cancel),
            ],
            Self::ChangedOnDisk { saving: true, .. } => &[
                ("button-cancel", Answer::Cancel),
                ("button-overwrite", Answer::Overwrite),
                ("button-reload", Answer::Reload),
            ],
            Self::ChangedOnDisk { saving: false, .. } => &[
                ("button-keep", Answer::Keep),
                ("button-reload", Answer::Reload),
            ],
            Self::CannotEncode { .. } => &[
                ("button-save-utf8", Answer::SaveAsUtf8),
                ("button-cancel", Answer::Cancel),
            ],
            Self::Message { .. } => &[("button-ok", Answer::Cancel)],
        }
    }

    fn wording(&self, texts: &Texts, name: &str) -> (String, String) {
        let named = [("name", name)];
        match self {
            Self::Unsaved(_) => (
                texts.format("unsaved-title", &named),
                texts.text("unsaved-detail").to_owned(),
            ),
            Self::ChangedOnDisk { .. } => (
                texts.format("changed-title", &named),
                texts.text("changed-detail").to_owned(),
            ),
            Self::CannotEncode { error, line, .. } => {
                let title = [
                    ("character", &*error.character.to_string()),
                    ("encoding", error.encoding.name()),
                ];
                let detail = [("line", &*line.to_string()), ("name", name)];
                (
                    texts.format("encode-title", &title),
                    texts.format("encode-detail", &detail),
                )
            }
            Self::Message { title, detail } => (title.clone(), detail.clone()),
        }
    }
}

pub fn explain_load(error: &LoadError, texts: &Texts) -> String {
    match error {
        LoadError::Io(error) => explain_io(error, texts),
        LoadError::NotAFile => texts.text("error-not-a-file").to_owned(),
        LoadError::TooLarge => texts.text("error-too-large").to_owned(),
        LoadError::Decode(error) => {
            texts.format("error-decode", &[("encoding", error.encoding.name())])
        }
    }
}

pub fn explain_save(error: &SaveError, texts: &Texts) -> String {
    match error {
        SaveError::Io(error) => explain_io(error, texts),
        SaveError::ReadOnly => texts.text("error-read-only").to_owned(),
        SaveError::ChangedOnDisk => texts.text("changed-detail").to_owned(),
        SaveError::Interrupted { source, copy } => texts.format(
            "error-interrupted",
            &[
                ("copy", &copy.display().to_string()),
                ("detail", &source.to_string()),
            ],
        ),
    }
}

pub fn explain_io(error: &io::Error, texts: &Texts) -> String {
    /// `ERROR_SHARING_VIOLATION`: another program has the file open; it has no `ErrorKind`.
    const WINDOWS_SHARING_VIOLATION: i32 = 32;
    match error.kind() {
        io::ErrorKind::NotFound => texts.text("error-not-found").to_owned(),
        io::ErrorKind::PermissionDenied => texts.text("error-permission").to_owned(),
        _ if cfg!(windows) && error.raw_os_error() == Some(WINDOWS_SHARING_VIOLATION) => {
            texts.text("error-permission").to_owned()
        }
        _ => texts.format("error-other", &[("detail", &error.to_string())]),
    }
}
