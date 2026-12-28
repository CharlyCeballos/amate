//! The application: which files are open and what each action does to them.

use std::collections::VecDeque;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use amate_core::command::Command;
use amate_core::encoding::Encoding;
use amate_io::instance::Instance;
use amate_io::session::{Restored, Session, SessionError, SessionStore, SessionTab};
use amate_io::{DiskStamp, LoadError, LoadedFile, Replace, SaveError, disk_stamp, load, save};
use eframe::egui;
use egui::{Event, ImeEvent, Key, ViewportCommand};

use crate::action::Action;
use crate::args::{Args, Target};
use crate::chrome::TabClick;
use crate::editor_view::{self, Reveal};
use crate::i18n::Texts;
use crate::open_file::{OpenFile, file_name};
use crate::prompts::{Answer, Prompt, TabId, explain_io, explain_load, explain_save};
use crate::session::Keeper;
use crate::{shortcuts, window};

pub const APP_NAME: &str = "Amate";

/// The system's Open and Save dialogs; tests answer for the user.
pub trait FilePicker {
    fn pick_files(&self) -> Vec<PathBuf>;
    fn pick_save_path(&self, current: Option<&Path>, name: &str) -> Option<PathBuf>;
}

struct NativePicker<'a>(&'a eframe::Frame);

impl FilePicker for NativePicker<'_> {
    fn pick_files(&self) -> Vec<PathBuf> {
        let dialog = rfd::FileDialog::new().set_parent(self.0);
        dialog.pick_files().unwrap_or_default()
    }

    fn pick_save_path(&self, current: Option<&Path>, name: &str) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new()
            .set_parent(self.0)
            .set_file_name(name);
        if let Some(directory) = current.and_then(Path::parent) {
            dialog = dialog.set_directory(directory);
        }
        dialog.save_file()
    }
}

pub(crate) enum LoadMessage {
    Progress(f32),
    Done(Result<LoadedFile, LoadError>),
}

pub(crate) enum TabState {
    Loading {
        path: PathBuf,
        progress: f32,
        receiver: Receiver<LoadMessage>,
        target: Option<Target>,
        /// Set when it comes from an earlier session.
        restored: Option<SessionTab>,
    },
    Open(Box<OpenFile>),
}

pub(crate) struct Tab {
    pub(crate) id: TabId,
    pub(crate) state: TabState,
}

pub struct App {
    pub(crate) tabs: Vec<Tab>,
    pub(crate) active: usize,
    next_id: TabId,
    pub(crate) texts: Texts,
    /// Shown one at a time, in order.
    prompts: VecDeque<Prompt>,
    /// The window closes once no document needs saving.
    quitting: bool,
    /// The tab to close as soon as its text is safe.
    closing: Option<TabId>,
    had_window_focus: bool,
    title: String,
    /// `None` if the system gave no place to keep the session, nor to know of other windows.
    instance: Option<Instance>,
    pub(crate) window: window::Tracker,
    /// `None` if this window has no session: then it asks before closing.
    pub(crate) keeper: Option<Keeper>,
    /// The user already knows that the last save of the session failed.
    knows_backup_failed: bool,
    pub(crate) focus_menu: bool,
    pub(crate) reveal_tab: bool,
}

impl App {
    pub fn new(
        context: &egui::Context,
        args: Args,
        texts: Texts,
        instance: Option<io::Result<Instance>>,
    ) -> Self {
        let mut app = Self {
            tabs: Vec::new(),
            active: 0,
            next_id: 0,
            texts,
            prompts: VecDeque::new(),
            quitting: false,
            closing: None,
            had_window_focus: true,
            title: String::new(),
            instance: None,
            window: window::Tracker::new(None),
            keeper: None,
            knows_backup_failed: false,
            focus_menu: false,
            reveal_tab: false,
        };
        match instance {
            Some(Ok(instance)) => app.start_session(context, instance),
            Some(Err(error)) => app.report_backup_failure(&explain_io(&error, &app.texts)),
            None => {}
        }
        if app.tabs.is_empty() {
            app.new_file();
        }
        app.open_arguments(context, args);
        app
    }

    fn open_arguments(&mut self, context: &egui::Context, args: Args) {
        for (path, target) in args.files {
            self.open(context, &path, target);
        }
        for option in args.unknown_options {
            self.prompts.push_back(Prompt::Message {
                title: APP_NAME.to_owned(),
                detail: self
                    .texts
                    .format("error-unknown-option", &[("name", &option)]),
            });
        }
    }

    /// Runs before every frame, and alone while the window is minimized: then nothing calls
    /// `show`, and the window can still be closed.
    pub fn before_frame(&mut self, context: &egui::Context) {
        self.attend_other_processes(context);
        self.handle_close_request(context);
        self.keep_session(context);
    }

    /// One frame. Keyboard first, so the edit it causes is already on this frame.
    pub fn show(&mut self, ui: &mut egui::Ui, picker: &dyn FilePicker) {
        self.receive_loaded_files();
        self.open_dropped_files(ui.ctx());
        self.notice_disk_changes(ui.ctx());
        for action in self.keyboard_actions(ui) {
            self.run(ui.ctx(), action, picker);
        }

        let mut actions = Vec::new();
        self.menu_bar(ui, &mut actions);
        let tab_click = self.tab_bar(ui);
        self.status_bar(ui, &mut actions);
        egui::CentralPanel::no_frame().show(ui, |ui| self.document_area(ui));
        let answer = self.show_prompt(ui.ctx());

        if !actions.is_empty() || tab_click.is_some() || answer.is_some() {
            // These arrive after painting: the result shows on the next frame.
            ui.ctx().request_repaint();
        }
        match tab_click {
            Some(TabClick::Activate(index)) => self.activate(index),
            Some(TabClick::Close(index)) => self.close(index),
            None => {}
        }
        for action in actions {
            self.run(ui.ctx(), action, picker);
        }
        if let Some(answer) = answer {
            self.answer_prompt(answer, picker);
        }
        // Again, because this frame may have brought the last letters before closing.
        self.handle_close_request(ui.ctx());
        self.keep_session(ui.ctx());
        self.continue_closing(ui.ctx());
        self.update_title(ui.ctx());
    }

    pub(crate) fn active_file(&self) -> Option<&OpenFile> {
        match &self.tabs[self.active].state {
            TabState::Open(file) => Some(file),
            TabState::Loading { .. } => None,
        }
    }

    pub(crate) fn active_file_mut(&mut self) -> Option<&mut OpenFile> {
        self.file_mut(self.tabs[self.active].id)
    }

    fn file_mut(&mut self, id: TabId) -> Option<&mut OpenFile> {
        match &mut self.tabs.iter_mut().find(|tab| tab.id == id)?.state {
            TabState::Open(file) => Some(file),
            TabState::Loading { .. } => None,
        }
    }

    fn open_files(&mut self) -> impl Iterator<Item = (TabId, &mut OpenFile)> {
        self.tabs.iter_mut().filter_map(|tab| match &mut tab.state {
            TabState::Open(file) => Some((tab.id, &mut **file)),
            TabState::Loading { .. } => None,
        })
    }

    // --- Keyboard ------------------------------------------------------------------------------

    fn keyboard_actions(&mut self, ui: &egui::Ui) -> Vec<Action> {
        if !self.prompts.is_empty() {
            return Vec::new();
        }
        let editor = editor_id(self.tabs[self.active].id);
        let is_editing = ui.memory(|memory| memory.has_focus(editor));
        let mut actions = Vec::new();
        for event in ui.input(|input| input.events.clone()) {
            if let Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } = event
            {
                if key == Key::F10 && modifiers.is_none() {
                    self.focus_menu = true;
                } else if let Some(action) = shortcuts::action_for(key, modifiers) {
                    actions.push(action);
                } else if is_editing {
                    let command = shortcuts::editing_command(key, modifiers);
                    actions.extend(command.map(Action::Document));
                }
            } else if is_editing {
                actions.extend(self.text_action(event));
            }
        }
        actions
    }

    fn text_action(&mut self, event: Event) -> Option<Action> {
        let file = self.active_file_mut()?;
        match event {
            Event::Copy => Some(Action::Copy),
            Event::Cut => Some(Action::Cut),
            Event::Paste(text) => Some(Action::Document(Command::Paste(text))),
            Event::Text(text) if file.preedit.is_empty() && !text.contains(char::is_control) => {
                Some(Action::Document(Command::InsertText(text)))
            }
            Event::Ime(ImeEvent::Preedit { text, .. }) => {
                file.preedit = text;
                file.scroll.reveal(Reveal::Nearest);
                None
            }
            Event::Ime(ImeEvent::Commit(text)) => {
                file.preedit.clear();
                (!text.is_empty()).then_some(Action::Document(Command::InsertText(text)))
            }
            Event::Ime(ImeEvent::DeleteSurrounding {
                before_chars,
                after_chars,
            }) => {
                let head = file.document.selections(file.view).primary().head;
                let end = (head + after_chars).min(file.document.len_chars());
                let range = head.saturating_sub(before_chars)..end;
                file.document.replace(file.view, range, "");
                None
            }
            _ => None,
        }
    }

    // --- Actions -------------------------------------------------------------------------------

    fn run(&mut self, context: &egui::Context, action: Action, picker: &dyn FilePicker) {
        match action {
            Action::New => self.new_file(),
            Action::Open => {
                for path in picker.pick_files() {
                    self.open(context, &path, None);
                }
            }
            Action::Save => {
                self.save(self.tabs[self.active].id, picker);
            }
            Action::SaveAs => self.save_as(self.tabs[self.active].id, picker),
            Action::SaveAll => self.save_all(picker),
            Action::Close => self.close(self.active),
            Action::Quit => context.send_viewport_cmd(ViewportCommand::Close),
            Action::NextTab => self.activate((self.active + 1) % self.tabs.len()),
            Action::PreviousTab => {
                self.activate((self.active + self.tabs.len() - 1) % self.tabs.len());
            }
            Action::Copy | Action::Cut => self.copy(context, action == Action::Cut),
            Action::Paste => context.send_viewport_cmd(ViewportCommand::RequestPaste),
            Action::ReopenAs(encoding) => {
                self.reload(self.tabs[self.active].id, Some(encoding));
            }
            Action::ConvertTo(encoding) => {
                if let Some(file) = self.active_file_mut() {
                    file.document.set_encoding(encoding);
                }
            }
            Action::Document(command) => {
                if let Some(file) = self.active_file_mut() {
                    file.execute(&command);
                }
            }
        }
    }

    fn copy(&mut self, context: &egui::Context, cut: bool) {
        let Some(file) = self.active_file_mut() else {
            return;
        };
        let text = file.document.copy_text(file.view);
        if text.is_empty() {
            return;
        }
        context.copy_text(text);
        if cut {
            file.document.execute(file.view, &Command::Cut);
            file.scroll.reveal(Reveal::Nearest);
        }
    }

    fn push_tab(&mut self, state: TabState) {
        self.next_id += 1;
        self.push_tab_as(self.next_id - 1, state);
    }

    fn push_tab_as(&mut self, id: TabId, state: TabState) {
        self.tabs.push(Tab { id, state });
        self.activate(self.tabs.len() - 1);
    }

    fn activate(&mut self, index: usize) {
        self.active = index;
        self.reveal_tab = true;
    }

    fn new_file(&mut self) {
        let file = OpenFile::untitled(self.free_untitled_number());
        self.push_tab(TabState::Open(Box::new(file)));
    }

    /// The lowest one, as in Notepad++; counting up would never go back with a kept session.
    fn free_untitled_number(&mut self) -> u32 {
        let used: Vec<u32> = self
            .open_files()
            .filter(|(_, file)| file.path.is_none())
            .map(|(_, file)| file.untitled_number)
            .collect();
        let mut number = 1;
        while used.contains(&number) {
            number += 1;
        }
        number
    }

    fn open(&mut self, context: &egui::Context, path: &Path, target: Option<Target>) {
        // Fails only without a current directory; the path as given still says what to open.
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        if let Some(index) = self.tabs.iter().position(|tab| tab.shows(&path)) {
            self.activate(index);
            if let Some(requested) = target {
                match &mut self.tabs[index].state {
                    TabState::Loading { target, .. } => *target = Some(requested),
                    TabState::Open(file) => file.go_to(requested),
                }
            }
            return;
        }
        let replaces_blank =
            self.tabs.len() == 1 && self.active_file().is_some_and(OpenFile::is_pristine);
        if matches!(disk_stamp(&path), Ok(None)) {
            self.push_tab(TabState::Open(Box::new(OpenFile::missing(path))));
        } else {
            let receiver = load_in_background(path.clone(), context.clone(), None);
            self.push_tab(TabState::Loading {
                path,
                progress: 0.0,
                receiver,
                target,
                restored: None,
            });
        }
        if replaces_blank {
            self.remove_tab(0);
        }
    }

    fn receive_loaded_files(&mut self) {
        let mut failed = Vec::new();
        for tab in &mut self.tabs {
            let TabState::Loading {
                path,
                progress,
                receiver,
                target,
                restored,
            } = &mut tab.state
            else {
                continue;
            };
            let result = loop {
                match receiver.try_recv() {
                    Ok(LoadMessage::Progress(value)) => *progress = value,
                    Ok(LoadMessage::Done(result)) => break Some(result),
                    Err(TryRecvError::Empty) => break None,
                    Err(TryRecvError::Disconnected) => {
                        let error = std::io::Error::other("the loading thread stopped");
                        break Some(Err(LoadError::Io(error)));
                    }
                }
            };
            match result {
                None => {}
                Some(Ok(loaded)) => {
                    let mut file = OpenFile::loaded(std::mem::take(path), loaded);
                    if let Some(target) = *target {
                        file.go_to(target);
                    }
                    tab.state = TabState::Open(Box::new(file));
                }
                Some(Err(error)) => {
                    // Like Notepad++, a session forgets the files that are gone.
                    let is_gone = matches!(&error, LoadError::Io(error)
                        if error.kind() == io::ErrorKind::NotFound);
                    let is_expected = is_gone && restored.is_some();
                    failed.push((tab.id, file_name(path), (!is_expected).then_some(error)));
                }
            }
        }
        for (id, name, error) in failed {
            if let Some(error) = error {
                self.report(
                    "open-failed-title",
                    &name,
                    explain_load(&error, &self.texts),
                );
            }
            if let Some(index) = self.tabs.iter().position(|tab| tab.id == id) {
                self.remove_tab(index);
            }
        }
    }

    fn open_dropped_files(&mut self, context: &egui::Context) {
        for dropped in context.input(|input| input.raw.dropped_files.clone()) {
            self.open(context, dropped.path(), None);
        }
    }

    fn report(&mut self, title: &str, name: &str, detail: String) {
        let title = self.texts.format(title, &[("name", name)]);
        self.prompts.push_back(Prompt::Message { title, detail });
    }

    // --- Saving --------------------------------------------------------------------------------

    /// Returns whether the text is on disk now. If not, a prompt says why or the user canceled.
    fn save(&mut self, id: TabId, picker: &dyn FilePicker) -> bool {
        let Some(file) = self.file_mut(id) else {
            return false;
        };
        let replace = file.stamp.map_or(Replace::Nothing, Replace::Version);
        match file.path.clone() {
            Some(path) => self.write(id, path, replace),
            None => self.pick_and_write(id, picker),
        }
    }

    fn save_as(&mut self, id: TabId, picker: &dyn FilePicker) {
        self.pick_and_write(id, picker);
    }

    fn pick_and_write(&mut self, id: TabId, picker: &dyn FilePicker) -> bool {
        let Some(tab) = self.tabs.iter().find(|tab| tab.id == id) else {
            return false;
        };
        let TabState::Open(file) = &tab.state else {
            return false;
        };
        let name = file.name(&self.texts);
        let Some(path) = picker.pick_save_path(file.path.as_deref(), &name) else {
            return false;
        };
        // The system dialog already asked before choosing an existing file.
        self.write(id, path, Replace::Any)
    }

    /// shortcut: writes on the UI thread; move it to a thread if slow network drives show up.
    fn write(&mut self, id: TabId, path: PathBuf, replace: Replace) -> bool {
        let Some(file) = self.file_mut(id) else {
            return false;
        };
        let bytes = match file.document.to_bytes() {
            Ok(bytes) => bytes,
            Err(error) => {
                let line = file.document.line_of(error.char_index) + 1;
                self.prompts.push_back(Prompt::CannotEncode {
                    tab: id,
                    error,
                    line,
                    path,
                    replace,
                });
                return false;
            }
        };
        match save(&path, &bytes, replace) {
            Ok(stamp) => {
                file.mark_saved(path, stamp);
                true
            }
            Err(SaveError::ChangedOnDisk) => {
                self.prompts.push_back(Prompt::ChangedOnDisk {
                    tab: id,
                    saving: true,
                });
                false
            }
            Err(error) => {
                let detail = explain_save(&error, &self.texts);
                self.report("save-failed-title", &file_name(&path), detail);
                self.stop_closing();
                false
            }
        }
    }

    fn save_all(&mut self, picker: &dyn FilePicker) {
        let unsaved: Vec<TabId> = self
            .open_files()
            .filter(|(_, file)| file.is_unsaved())
            .map(|(id, _)| id)
            .collect();
        for id in unsaved {
            self.save(id, picker);
        }
    }

    /// shortcut: reads on the UI thread; about 40 ms for 10 MB on a local disk.
    fn reload(&mut self, id: TabId, encoding: Option<Encoding>) {
        let Some(file) = self.file_mut(id) else {
            return;
        };
        let Some(path) = file.path.clone() else {
            return;
        };
        match load(&path, encoding, |_| {}) {
            Ok(loaded) => file.reload(loaded),
            Err(error) => {
                let detail = explain_load(&error, &self.texts);
                self.report("open-failed-title", &file_name(&path), detail);
            }
        }
    }

    /// Other programs can only be noticed when the user comes back to the window.
    fn notice_disk_changes(&mut self, context: &egui::Context) {
        let has_focus = context.input(|input| input.raw.focused);
        let came_back = has_focus && !self.had_window_focus;
        self.had_window_focus = has_focus;
        if !came_back {
            return;
        }
        let asked: Vec<TabId> = self.prompts.iter().filter_map(Prompt::tab).collect();
        let mut changed = Vec::new();
        for (id, file) in self.open_files() {
            let (Some(path), Some(stamp)) = (&file.path, file.stamp) else {
                continue;
            };
            match disk_stamp(path) {
                Ok(None) => {
                    file.stamp = None;
                    file.detached = true;
                }
                Ok(Some(found)) if found != stamp && !asked.contains(&id) => changed.push(id),
                // An unreachable drive is not a change; saving will report it if it stays away.
                Ok(Some(_)) | Err(_) => {}
            }
        }
        let prompts = changed
            .into_iter()
            .map(|tab| Prompt::ChangedOnDisk { tab, saving: false });
        self.prompts.extend(prompts);
    }

    // --- Session -------------------------------------------------------------------------------

    fn start_session(&mut self, context: &egui::Context, instance: Instance) {
        let waker = context.clone();
        instance.watch(move || waker.request_repaint());
        match SessionStore::open(&instance) {
            Ok((store, restored)) => {
                self.keeper = Some(Keeper::new(store));
                self.restore(context, restored);
            }
            Err(SessionError::Newer) => {
                let detail = self.texts.text("error-session-newer").to_owned();
                self.report_backup_failure(&detail);
            }
            Err(SessionError::Io(error)) => {
                let detail = explain_io(&error, &self.texts);
                self.report_backup_failure(&detail);
            }
        }
        self.instance = Some(instance);
    }

    /// Amate was started again: this window does what that process was asked to do.
    fn attend_other_processes(&mut self, context: &egui::Context) {
        // A window about to close leaves it to the process that waits, which will open its own.
        if self.quitting || context.input(|input| input.viewport().close_requested()) {
            return;
        }
        let Some(instance) = &self.instance else {
            return;
        };
        let requests = instance.take_requests();
        if requests.is_empty() {
            return;
        }
        for request in requests {
            self.open_arguments(context, Args::from_request(&request));
        }
        bring_to_front(context);
    }

    fn restore(&mut self, context: &egui::Context, restored: Restored) {
        self.window = window::Tracker::new(restored.session.window);
        // Ids name the copies on disk, so new tabs must not reuse the ones of this session.
        self.next_id = restored.next_id;
        for mut tab in restored.session.tabs {
            if let Some(unsaved) = tab.unsaved.take() {
                let id = unsaved.id;
                if tab.path.is_none() && tab.untitled == 0 {
                    tab.untitled = self.free_untitled_number();
                }
                let file = OpenFile::restored(tab, unsaved);
                self.push_tab_as(id, TabState::Open(Box::new(file)));
            } else if let Some(path) = tab.path.clone() {
                let version = tab.encoding.zip(tab.stamp);
                self.push_tab(TabState::Loading {
                    receiver: load_in_background(path.clone(), context.clone(), version),
                    path,
                    progress: 0.0,
                    target: Some(Target {
                        line: tab.line,
                        column: tab.column,
                    }),
                    restored: Some(tab),
                });
            }
        }
        if restored.session.active < self.tabs.len() {
            self.activate(restored.session.active);
        }
        // Other programs may have changed the files while Amate was closed.
        self.had_window_focus = false;
        if !restored.unreadable.is_empty() {
            let paths: Vec<String> = restored
                .unreadable
                .iter()
                .map(|path| path.display().to_string())
                .collect();
            self.prompts.push_back(Prompt::Message {
                title: self.texts.text("unreadable-title").to_owned(),
                detail: self
                    .texts
                    .format("unreadable-detail", &[("paths", &paths.join(", "))]),
            });
        }
    }

    fn session(&self) -> Session {
        let mut session = Session {
            window: self.window.placement(),
            ..Session::default()
        };
        for (index, tab) in self.tabs.iter().enumerate() {
            let Some(kept) = tab.to_session() else {
                continue;
            };
            if index == self.active {
                session.active = session.tabs.len();
            }
            session.tabs.push(kept);
        }
        session
    }

    /// Changes whenever the session is worth saving again. The caret alone is not worth it.
    fn fingerprint(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        (self.active, self.window.placement()).hash(&mut hasher);
        for tab in &self.tabs {
            tab.id.hash(&mut hasher);
            if let TabState::Open(file) = &tab.state {
                let state = (file.document.revision(), file.needs_saving(), file.stamp);
                (state, &file.path).hash(&mut hasher);
            }
        }
        hasher.finish()
    }

    #[cfg(test)]
    pub(crate) fn is_session_up_to_date(&self) -> bool {
        let fingerprint = self.fingerprint();
        let keeper = self.keeper.as_ref();
        keeper.is_some_and(|keeper| keeper.is_up_to_date(fingerprint))
    }

    fn keep_session(&mut self, context: &egui::Context) {
        let Some(mut keeper) = self.keeper.take() else {
            return;
        };
        let result = keeper.tick(context, self.fingerprint(), || self.session());
        self.keeper = Some(keeper);
        if let Some(result) = result {
            self.note_backup(result);
        }
    }

    /// Returns whether the next session will have everything, so nothing needs to be asked.
    fn finish_session(&mut self) -> bool {
        let (fingerprint, session) = (self.fingerprint(), self.session());
        let Some(keeper) = &mut self.keeper else {
            return false;
        };
        let result = keeper.finish(fingerprint, &session);
        let is_kept = result.is_ok();
        self.note_backup(result);
        is_kept
    }

    fn note_backup(&mut self, result: io::Result<()>) {
        match result {
            Ok(()) => self.knows_backup_failed = false,
            Err(error) if !self.knows_backup_failed => {
                self.knows_backup_failed = true;
                let detail = explain_io(&error, &self.texts);
                self.report_backup_failure(&detail);
            }
            Err(_) => {} // Said once is enough; it is tried again on its own.
        }
    }

    fn report_backup_failure(&mut self, detail: &str) {
        self.prompts.push_back(Prompt::Message {
            title: self.texts.text("backup-failed-title").to_owned(),
            detail: self
                .texts
                .format("backup-failed-detail", &[("detail", detail)]),
        });
    }

    // --- Closing -------------------------------------------------------------------------------

    fn close(&mut self, index: usize) {
        self.closing = Some(self.tabs[index].id);
    }

    fn remove_tab(&mut self, index: usize) {
        self.tabs.remove(index);
        if self.tabs.is_empty() {
            self.new_file();
        } else if self.active > index || self.active == self.tabs.len() {
            self.activate(self.active - 1);
        }
    }

    fn handle_close_request(&mut self, context: &egui::Context) {
        if !context.input(|input| input.viewport().close_requested()) {
            return;
        }
        if self.finish_session() || !self.open_files().any(|(_, file)| file.needs_saving()) {
            return;
        }
        context.send_viewport_cmd(ViewportCommand::CancelClose);
        // The questions have to be seen.
        bring_to_front(context);
        self.quitting = true;
    }

    /// Asks about the next document that would be lost; closes when there is none.
    fn continue_closing(&mut self, context: &egui::Context) {
        if !self.prompts.is_empty() {
            return;
        }
        if let Some(id) = self.closing {
            if self.file_mut(id).is_some_and(|file| file.needs_saving()) {
                self.ask_to_save(context, id);
            } else {
                self.closing = None;
                if let Some(index) = self.tabs.iter().position(|tab| tab.id == id) {
                    self.remove_tab(index);
                    context.request_repaint();
                }
            }
        } else if self.quitting {
            let unsaved = self.open_files().find(|(_, file)| file.needs_saving());
            match unsaved.map(|(id, _)| id) {
                Some(id) => self.ask_to_save(context, id),
                None => context.send_viewport_cmd(ViewportCommand::Close),
            }
        }
    }

    fn ask_to_save(&mut self, context: &egui::Context, id: TabId) {
        if let Some(index) = self.tabs.iter().position(|tab| tab.id == id) {
            self.activate(index);
        }
        self.prompts.push_back(Prompt::Unsaved(id));
        context.request_repaint();
    }

    fn stop_closing(&mut self) {
        self.quitting = false;
        self.closing = None;
        for (_, file) in self.open_files() {
            file.discarded = false;
        }
    }

    // --- Prompts -------------------------------------------------------------------------------

    fn show_prompt(&mut self, context: &egui::Context) -> Option<Answer> {
        let prompt = self.prompts.front()?;
        let tab = prompt
            .tab()
            .and_then(|id| self.tabs.iter().find(|tab| tab.id == id));
        let name = match tab.map(|tab| &tab.state) {
            Some(TabState::Open(file)) => file.name(&self.texts),
            Some(TabState::Loading { path, .. }) => file_name(path),
            None => String::new(),
        };
        prompt.show(context, &self.texts, &name)
    }

    fn answer_prompt(&mut self, answer: Answer, picker: &dyn FilePicker) {
        let Some(prompt) = self.prompts.pop_front() else {
            return;
        };
        let Some(id) = prompt.tab() else {
            return; // A message has nothing to decide.
        };
        let queued = self.prompts.len();
        let done = match answer {
            Answer::Save => self.save(id, picker),
            Answer::Discard => {
                if let Some(file) = self.file_mut(id) {
                    file.discarded = true;
                }
                true
            }
            Answer::Overwrite => {
                let path = self.file_mut(id).and_then(|file| file.path.clone());
                path.is_some_and(|path| self.write(id, path, Replace::Any))
            }
            Answer::SaveAsUtf8 => {
                if let Some(file) = self.file_mut(id) {
                    file.document.set_encoding(Encoding::Utf8);
                }
                match prompt {
                    Prompt::CannotEncode { path, replace, .. } => self.write(id, path, replace),
                    _ => false,
                }
            }
            Answer::Reload => {
                self.reload(id, None);
                // Closing now would take away the chance to undo it.
                self.stop_closing();
                true
            }
            Answer::Keep => {
                if let Some(file) = self.file_mut(id) {
                    let path = file.path.as_deref();
                    file.stamp = path.and_then(|path| disk_stamp(path).ok().flatten());
                    file.detached = true;
                }
                true
            }
            Answer::Cancel => false,
        };
        // A save that raised another question keeps closing; that question decides.
        if !done && self.prompts.len() == queued {
            self.stop_closing();
        }
    }

    // --- Screen --------------------------------------------------------------------------------

    fn document_area(&mut self, ui: &mut egui::Ui) {
        let Self {
            tabs,
            active,
            texts,
            prompts,
            focus_menu,
            ..
        } = self;
        let tab = &mut tabs[*active];
        match &mut tab.state {
            TabState::Loading { path, progress, .. } => {
                ui.vertical_centered(|ui| {
                    ui.add_space(ui.available_height() / 3.0);
                    ui.label(texts.format("loading", &[("name", &file_name(path))]));
                    ui.add(egui::ProgressBar::new(*progress).show_percentage());
                });
            }
            TabState::Open(file) => {
                let name = file.name(texts);
                let label = texts.format("editor-label", &[("name", &name)]);
                let response = editor_view::show(ui, editor_id(tab.id), &label, file);
                // The text is where the user wants to be unless they went somewhere else.
                let is_idle = ui.memory(|memory| memory.focused().is_none())
                    && !egui::Popup::is_any_open(ui.ctx());
                if is_idle && prompts.is_empty() && !*focus_menu {
                    response.request_focus();
                    ui.ctx().request_repaint();
                }
            }
        }
    }

    fn update_title(&mut self, context: &egui::Context) {
        let title = match &self.tabs[self.active].state {
            TabState::Loading { path, .. } => format!("{} - {APP_NAME}", file_name(path)),
            TabState::Open(file) => {
                let mark = if file.is_unsaved() { "● " } else { "" };
                format!("{mark}{} - {APP_NAME}", file.name(&self.texts))
            }
        };
        if title != self.title {
            context.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }
}

impl Tab {
    fn to_session(&self) -> Option<SessionTab> {
        match &self.state {
            TabState::Open(file) => file.to_session(self.id),
            TabState::Loading {
                path,
                target,
                restored,
                ..
            } => Some(restored.clone().unwrap_or_else(|| SessionTab {
                path: Some(path.clone()),
                line: target.map_or(1, |target| target.line),
                column: target.map_or(1, |target| target.column),
                ..SessionTab::default()
            })),
        }
    }

    fn shows(&self, path: &Path) -> bool {
        let own = match &self.state {
            TabState::Loading { path, .. } => Some(path),
            TabState::Open(file) => file.path.as_ref(),
        };
        // Resolved, so that two names of the same file share one tab.
        own.is_some_and(|own| {
            own == path
                || matches!(
                    (own.canonicalize(), path.canonicalize()),
                    (Ok(own), Ok(path)) if own == path
                )
        })
    }
}

/// Also when the window is minimized or behind another one.
fn bring_to_front(context: &egui::Context) {
    if context.input(|input| input.viewport().minimized == Some(true)) {
        context.send_viewport_cmd(ViewportCommand::Minimized(false));
    }
    context.send_viewport_cmd(ViewportCommand::Focus);
    context.request_repaint();
}

fn editor_id(tab: TabId) -> egui::Id {
    egui::Id::unique(("editor", tab))
}

/// `version` is the encoding the user read the file with in an earlier session. It only holds for
/// that version of the file; another one gets its encoding detected again.
fn load_in_background(
    path: PathBuf,
    context: egui::Context,
    version: Option<(Encoding, DiskStamp)>,
) -> Receiver<LoadMessage> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let encoding = version
            .filter(|(_, stamp)| matches!(disk_stamp(&path), Ok(Some(found)) if found == *stamp))
            .map(|(encoding, _)| encoding);
        let result = load(&path, encoding, |progress| {
            // A closed tab stops listening; the file is then read for nobody and dropped.
            let _ = sender.send(LoadMessage::Progress(progress));
            context.request_repaint();
        });
        let _ = sender.send(LoadMessage::Done(result));
        context.request_repaint();
    });
    receiver
}

impl eframe::App for App {
    fn logic(&mut self, context: &egui::Context, frame: &mut eframe::Frame) {
        if let Some(window) = frame.winit_window() {
            self.window.observe(window);
        }
        self.before_frame(context);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.show(ui, &NativePicker(frame));
    }
}
