//! Uses the application the way a person does, without a window: keys, clicks on what a screen
//! reader sees, and files on disk.

use std::cell::RefCell;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use std::{fs, io};

use amate_io::instance::{Claim, Instance, Request};
use amate_io::session::Placement;
use eframe::egui;
use egui::accesskit::{Node, NodeId, Role};
use egui::{
    Event, ImeEvent, Key, Modifiers, OutputCommand, PointerButton, Pos2, RawInput, Rect,
    ViewportCommand, ViewportEvent, ViewportId, pos2, vec2,
};

use egui_system_font_provider::SystemFontProvider;

use crate::app::{App, FilePicker, TabState};
use crate::args::Args;
use crate::i18n::Texts;
use crate::window::Tracker;

const LOAD_TIMEOUT: Duration = Duration::from_secs(20);
const COMMAND: Modifiers = if cfg!(target_os = "macos") {
    Modifiers::MAC_CMD.plus(Modifiers::COMMAND)
} else {
    Modifiers::CTRL.plus(Modifiers::COMMAND)
};

/// Answers the system dialogs with what the test prepared.
#[derive(Default)]
struct FakePicker {
    to_open: RefCell<Vec<PathBuf>>,
    to_save: RefCell<Option<PathBuf>>,
}

impl FilePicker for FakePicker {
    fn pick_files(&self) -> Vec<PathBuf> {
        self.to_open.take()
    }

    fn pick_save_path(&self, _current: Option<&Path>, _name: &str) -> Option<PathBuf> {
        self.to_save.take()
    }
}

struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "amate-app-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn session(&self) -> PathBuf {
        self.0.join("session")
    }

    /// The copies of unsaved text on disk.
    fn copies(&self) -> usize {
        let entries = fs::read_dir(self.session()).unwrap();
        let is_copy = |name: PathBuf| name.extension().is_some_and(|extension| extension == "txt");
        entries
            .filter(|entry| is_copy(entry.as_ref().unwrap().path()))
            .count()
    }

    /// Somebody starts Amate from this directory.
    fn start_amate(&self, arguments: &[&str]) -> JoinHandle<Claim> {
        let session = self.session();
        let request = self.request(arguments);
        thread::spawn(move || Instance::claim(&session, &request).unwrap())
    }

    fn request(&self, arguments: &[&str]) -> Request {
        Request {
            directory: self.0.clone(),
            arguments: arguments.iter().map(OsString::from).collect(),
        }
    }

    fn file(&self, name: &str, content: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, content).unwrap();
        path
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct User {
    context: egui::Context,
    app: App,
    picker: FakePicker,
    has_window_focus: bool,
    title: String,
    /// The next frame carries a request to close the window.
    is_closing: bool,
    is_minimized: bool,
    was_brought_to_front: bool,
    /// The window closed; nothing runs after that.
    closed: bool,
    clipboard: String,
    nodes: Vec<(NodeId, Node)>,
    time: f64,
}

impl User {
    /// A window without a session, when there is nowhere to keep it: it asks before closing.
    fn start(args: Args) -> Self {
        Self::open_window(args, None)
    }

    /// Opens Amate again on the session of the last time.
    fn with_session(dir: &TestDir, args: Args) -> Self {
        let Claim::Owner(instance) = dir.start_amate(&[]).join().unwrap() else {
            panic!("another window is open");
        };
        Self::with_instance(instance, args)
    }

    fn with_instance(instance: Instance, args: Args) -> Self {
        let mut user = Self::open_window(args, Some(Ok(instance)));
        if let Some(keeper) = &mut user.app.keeper {
            keeper.interval = Duration::ZERO;
            keeper.save_now();
        }
        user
    }

    fn open_window(args: Args, instance: Option<io::Result<Instance>>) -> Self {
        let context = egui::Context::default();
        context.enable_accesskit();
        context.add_font_provider(Arc::new(SystemFontProvider::new()));
        let mut user = Self {
            app: App::new(&context, args, Texts::english(), instance),
            context,
            picker: FakePicker::default(),
            has_window_focus: true,
            title: String::new(),
            is_closing: false,
            is_minimized: false,
            was_brought_to_front: false,
            closed: false,
            clipboard: String::new(),
            nodes: Vec::new(),
            time: 0.0,
        };
        user.wait_for_files();
        user
    }

    fn with_files(paths: &[&Path]) -> Self {
        Self::start(Args {
            files: paths
                .iter()
                .map(|path| (path.to_path_buf(), None))
                .collect(),
            unknown_options: Vec::new(),
        })
    }

    fn frame(&mut self, input: RawInput) {
        const FRAME_SECONDS: f64 = 1.0;
        if self.closed {
            return;
        }
        self.time += FRAME_SECONDS;
        let mut input = input;
        let was_closing = std::mem::take(&mut self.is_closing);
        if was_closing {
            let viewport = input.viewports.entry(ViewportId::ROOT).or_default();
            viewport.events.push(ViewportEvent::Close);
        }
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 600.0))),
            focused: self.has_window_focus,
            time: Some(self.time),
            ..input
        };
        if self.is_minimized {
            self.minimized_frame(input, was_closing);
            return;
        }
        let mut output = self.context.run_ui(input, |ui| {
            self.app.before_frame(ui.ctx());
            self.app.show(ui, &self.picker);
        });
        if let Some(update) = output.platform_output.accesskit_update.take() {
            self.nodes = update.nodes;
        }
        for command in std::mem::take(&mut output.platform_output.commands) {
            if let OutputCommand::CopyText(text) = command {
                self.clipboard = text;
            }
        }
        let viewport = output.viewport_output.remove(&ViewportId::ROOT).unwrap();
        output.drop_without_applying_deltas();
        self.obey(was_closing, viewport.commands);
    }

    /// eframe draws nothing in a minimized window; only the logic runs.
    fn minimized_frame(&mut self, mut input: RawInput, was_closing: bool) {
        let viewport = input.viewports.entry(ViewportId::ROOT).or_default();
        viewport.minimized = Some(true);
        let app = &mut self.app;
        let mut output = self
            .context
            .run_logic(&input, |context| app.before_frame(context));
        let commands = output.viewport_commands.remove(&ViewportId::ROOT);
        self.obey(was_closing, commands.unwrap_or_default());
    }

    fn obey(&mut self, was_closing: bool, commands: Vec<ViewportCommand>) {
        self.closed = was_closing;
        for command in commands {
            match command {
                ViewportCommand::Title(title) => self.title = title,
                ViewportCommand::Close => self.is_closing = true,
                ViewportCommand::CancelClose => self.closed = false,
                ViewportCommand::Minimized(minimized) => self.is_minimized = minimized,
                // The system ignores it on a minimized window.
                ViewportCommand::Focus if !self.is_minimized => self.was_brought_to_front = true,
                _ => {}
            }
        }
    }

    /// What eframe does when the window's X is pressed or the program asks to close.
    fn close_window(&mut self) {
        self.is_closing = true;
        self.settle();
    }

    /// Closes without any question and opens again.
    fn restart(mut self, dir: &TestDir) -> Self {
        self.close_window();
        assert!(self.closed, "it asked: {:?}", self.all_labels());
        drop(self);
        Self::with_session(dir, Args::default())
    }

    /// The process dies after the session had time to be saved in the background.
    fn crash_and_restart(mut self, dir: &TestDir) -> Self {
        self.wait_for_backup();
        drop(self);
        Self::with_session(dir, Args::default())
    }

    fn wait_for_backup(&mut self) {
        let start = Instant::now();
        while !self.app.is_session_up_to_date() {
            assert!(
                start.elapsed() < LOAD_TIMEOUT,
                "the session was never saved"
            );
            std::thread::sleep(Duration::from_millis(1));
            self.settle();
        }
    }

    /// Uses the window until the other process ends or wants to open its own.
    fn wait_for(&mut self, other: JoinHandle<Claim>) -> Claim {
        let start = Instant::now();
        while !other.is_finished() {
            assert!(start.elapsed() < LOAD_TIMEOUT, "the other never ended");
            thread::sleep(Duration::from_millis(5));
            self.settle();
        }
        self.wait_for_files();
        other.join().unwrap()
    }

    fn settle(&mut self) {
        for _ in 0..3 {
            self.frame(RawInput::default());
        }
    }

    fn send(&mut self, events: Vec<Event>) {
        self.frame(RawInput {
            events,
            ..RawInput::default()
        });
        self.settle();
    }

    fn press(&mut self, modifiers: Modifiers, key: Key) {
        self.send(vec![key_event(modifiers, key)]);
    }

    fn type_text(&mut self, text: &str) {
        self.send(vec![Event::Text(text.to_owned())]);
    }

    fn wait_for_files(&mut self) {
        let start = Instant::now();
        self.settle();
        // Also the tabs behind the active one, which show no progress bar.
        while self
            .app
            .tabs
            .iter()
            .any(|tab| matches!(tab.state, TabState::Loading { .. }))
        {
            assert!(
                start.elapsed() < LOAD_TIMEOUT,
                "the file never finished loading"
            );
            std::thread::sleep(Duration::from_millis(5));
            self.settle();
        }
    }

    fn return_to_window(&mut self) {
        self.has_window_focus = false;
        self.settle();
        self.has_window_focus = true;
        self.settle();
    }

    fn find(&self, label: &str) -> Option<&Node> {
        let matches = |text: Option<&str>| text.is_some_and(|text| without_shortcut(text) == label);
        self.nodes
            .iter()
            .map(|(_, node)| node)
            .find(|node| matches(node.label()) || matches(node.value()))
    }

    fn sees(&self, text: &str) -> bool {
        self.find(text).is_some()
    }

    fn all_labels(&self) -> Vec<&str> {
        self.nodes
            .iter()
            .filter_map(|(_, node)| node.label().or(node.value()))
            .collect()
    }

    fn click(&mut self, label: &str) {
        let Some(bounds) = self.find(label).and_then(Node::bounds) else {
            panic!("no {label:?} on screen, only {:?}", self.all_labels());
        };
        let center = pos2(
            f64::midpoint(bounds.x0, bounds.x1) as f32,
            f64::midpoint(bounds.y0, bounds.y1) as f32,
        );
        self.click_at(center, PointerButton::Primary, 1);
    }

    fn click_at(&mut self, position: Pos2, button: PointerButton, times: usize) {
        self.send(vec![Event::PointerMoved(position)]);
        let press = |pressed| Event::PointerButton {
            pos: position,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let clicks = (0..times).flat_map(|_| [press(true), press(false)]);
        for event in clicks {
            // Within one second of each other, so that they count as a double click.
            self.time -= 0.95;
            self.frame(RawInput {
                events: vec![event],
                ..RawInput::default()
            });
        }
        self.settle();
    }

    fn editor(&self) -> &Node {
        self.nodes
            .iter()
            .map(|(_, node)| node)
            .find(|node| node.role() == Role::MultilineTextInput)
            .expect("an editor on screen")
    }

    /// The text in the editor, as a screen reader gets it.
    fn text(&self) -> &str {
        self.editor().value().unwrap_or_default()
    }

    fn assert_text(&self, expected: &str) {
        assert_eq!(self.text(), expected);
    }
}

/// Menu items read as "Cut Ctrl+X".
fn without_shortcut(text: &str) -> &str {
    match text.rsplit_once(' ') {
        Some((label, shortcut)) if shortcut.contains('+') || shortcut.contains('⌘') => label,
        _ => text,
    }
}

fn key_event(modifiers: Modifiers, key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn read(path: &Path) -> Vec<u8> {
    fs::read(path).unwrap()
}

#[test]
fn saving_right_after_typing_keeps_the_last_letter() {
    let dir = TestDir::new();
    let path = dir.file("a.txt", b"one\r\ntwo\r\n");
    let mut user = User::with_files(&[&path]);
    assert_eq!(user.title, "a.txt - Amate");
    user.assert_text("one\ntwo\n");

    user.type_text("x");
    assert_eq!(user.title, "● a.txt - Amate");
    // Both arrive in the same frame when the machine is busy.
    user.send(vec![Event::Text("y".into()), key_event(COMMAND, Key::S)]);
    assert_eq!(read(&path), b"xyone\r\ntwo\r\n");
    assert_eq!(user.title, "a.txt - Amate");
}

#[test]
fn closing_a_modified_tab_asks_first() {
    let dir = TestDir::new();
    let path = dir.file("a.txt", b"one");
    let mut user = User::with_files(&[&path]);
    user.type_text("x");

    user.press(COMMAND, Key::W);
    assert!(user.sees("Save changes to “a.txt”?"));
    user.type_text("ignored");
    user.click("Cancel");
    user.assert_text("xone");

    user.press(COMMAND, Key::W);
    user.click("Don't save");
    assert_eq!(read(&path), b"one");
    assert_eq!(user.title, "untitled 1 - Amate");
}

#[test]
fn enter_answers_the_question_with_the_safe_choice() {
    let dir = TestDir::new();
    let path = dir.file("a.txt", b"one");
    let mut user = User::with_files(&[&path]);
    user.type_text("x");
    user.press(COMMAND, Key::W);
    user.press(Modifiers::NONE, Key::Enter);
    assert_eq!(read(&path), b"xone");
    assert!(!user.sees("Close a.txt"));

    user.type_text("y");
    user.press(COMMAND, Key::W);
    user.press(Modifiers::NONE, Key::Escape);
    user.assert_text("y");
}

#[test]
fn quitting_asks_about_each_modified_file() {
    let dir = TestDir::new();
    let (a, b) = (dir.file("a.txt", b"a"), dir.file("b.txt", b"b"));
    let mut user = User::with_files(&[&a, &b]);
    user.type_text("2");
    user.press(Modifiers::CTRL, Key::Tab);
    user.type_text("1");

    user.close_window();
    assert!(!user.closed);
    user.click("Don't save");
    user.click("Cancel");
    assert!(!user.closed);
    assert!(user.sees("a.txt (unsaved)") && user.sees("b.txt (unsaved)"));

    // Changing one's mind also takes back the first answer.
    user.close_window();
    user.click("Save");
    assert!(!user.closed);
    user.click("Save");
    assert!(user.closed);
    assert_eq!((read(&a), read(&b)), (b"1a".to_vec(), b"2b".to_vec()));
}

#[test]
fn quitting_without_changes_does_not_ask() {
    let dir = TestDir::new();
    let path = dir.file("a.txt", b"one");
    let mut user = User::with_files(&[&path]);
    user.click("File");
    user.click("Quit");
    assert!(user.closed);
}

#[test]
fn a_new_file_asks_where_to_go_and_stays_open_without_an_answer() {
    let dir = TestDir::new();
    let mut user = User::start(Args::default());
    user.type_text("hello");
    user.press(COMMAND, Key::W);
    user.click("Save"); // Canceled in the system dialog.
    user.assert_text("hello");

    let path = dir.0.join("new.txt");
    user.picker.to_save.replace(Some(path.clone()));
    user.press(COMMAND, Key::S);
    assert_eq!(read(&path), b"hello");
    assert_eq!(user.title, "new.txt - Amate");
}

#[test]
fn a_character_outside_the_encoding_is_never_replaced() {
    let dir = TestDir::new();
    let path = dir.file("a.txt", b"a\xF1o\n");
    let mut user = User::with_files(&[&path]);
    user.assert_text("año\n");
    user.press(Modifiers::NONE, Key::ArrowDown);
    user.type_text("→");

    user.press(COMMAND, Key::S);
    assert!(
        user.sees("“→” does not exist in Windows-1252 (ANSI)"),
        "{:?}",
        user.all_labels()
    );
    user.press(Modifiers::NONE, Key::Escape);
    assert_eq!(read(&path), b"a\xF1o\n");

    // Saving elsewhere goes elsewhere, also after the question.
    let copy = dir.0.join("copy.txt");
    user.picker.to_save.replace(Some(copy.clone()));
    user.press(COMMAND | Modifiers::ALT, Key::S);
    user.click("Save as UTF-8");
    assert_eq!(read(&copy), "año\n→".as_bytes());
    assert_eq!(read(&path), b"a\xF1o\n");
}

#[test]
fn a_file_changed_by_another_program_is_not_overwritten_silently() {
    let dir = TestDir::new();
    let path = dir.file("a.txt", b"mine");
    let mut user = User::with_files(&[&path]);
    user.type_text("x");
    fs::write(&path, b"theirs, longer").unwrap();

    user.press(COMMAND, Key::S);
    assert!(user.sees("“a.txt” changed on disk"));
    user.click("Cancel");
    assert_eq!(read(&path), b"theirs, longer");

    user.press(COMMAND, Key::S);
    user.click("Overwrite");
    assert_eq!(read(&path), b"xmine");
}

#[test]
fn coming_back_to_the_window_notices_other_programs() {
    let dir = TestDir::new();
    let path = dir.file("a.txt", b"mine");
    let mut user = User::with_files(&[&path]);
    user.type_text("x");
    fs::write(&path, b"theirs, longer").unwrap();
    user.return_to_window();
    user.click("Reload from disk");
    user.assert_text("theirs, longer");
    assert_eq!(user.title, "a.txt - Amate");
    user.press(COMMAND, Key::Z);
    user.assert_text("xmine");

    fs::write(&path, b"again, even longer").unwrap();
    user.return_to_window();
    user.click("Keep my version");
    user.press(COMMAND, Key::S);
    assert_eq!(read(&path), b"xmine");

    fs::remove_file(&path).unwrap();
    user.return_to_window();
    assert_eq!(user.title, "● a.txt - Amate");
    user.press(COMMAND, Key::S);
    assert_eq!(read(&path), b"xmine");
}

#[test]
fn reloading_while_closing_keeps_the_tab_so_it_can_be_undone() {
    let dir = TestDir::new();
    let path = dir.file("a.txt", b"mine");
    let mut user = User::with_files(&[&path]);
    user.type_text("x");
    fs::write(&path, b"theirs, longer").unwrap();
    user.press(COMMAND, Key::W);
    user.click("Save");
    user.click("Reload from disk");
    user.press(COMMAND, Key::Z);
    user.assert_text("xmine");
}

#[test]
fn a_failed_save_says_so_and_does_not_close() {
    let dir = TestDir::new();
    let path = dir.file("a.txt", b"one");
    let mut user = User::with_files(&[&path]);
    user.type_text("x");
    let mut permissions = fs::metadata(&path).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&path, permissions.clone()).unwrap();

    user.close_window();
    user.click("Save");
    assert!(user.sees("Could not save “a.txt”"));
    user.click("OK");
    assert!(!user.closed);
    user.assert_text("xone");

    #[expect(
        clippy::permissions_set_readonly_false,
        reason = "a file only this test sees"
    )]
    permissions.set_readonly(false);
    fs::set_permissions(&path, permissions).unwrap();
}

#[test]
fn opening_reuses_the_blank_tab_and_the_tab_of_an_open_file() {
    let dir = TestDir::new();
    let (a, b) = (dir.file("a.txt", b"a"), dir.file("b.txt", b"b"));
    let mut user = User::start(Args::default());
    user.picker.to_open.replace(vec![a.clone(), b]);
    user.press(COMMAND, Key::O);
    user.wait_for_files();
    assert!(!user.sees("untitled 1"));
    assert_eq!(user.title, "b.txt - Amate");

    user.picker.to_open.replace(vec![a]);
    user.press(COMMAND, Key::O);
    user.wait_for_files();
    assert_eq!(user.title, "a.txt - Amate");
    let closers = |user: &User| {
        user.all_labels()
            .iter()
            .filter(|label| label.starts_with("Close "))
            .count()
    };
    assert_eq!(closers(&user), 2);

    user.press(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab);
    assert_eq!(user.title, "b.txt - Amate");
    user.press(COMMAND, Key::PageDown);
    assert_eq!(user.title, "a.txt - Amate");
    let tab = user.find("b.txt").and_then(Node::bounds).unwrap();
    user.click_at(
        pos2(tab.x0 as f32 + 5.0, tab.y0 as f32 + 5.0),
        PointerButton::Middle,
        1,
    );
    assert_eq!(closers(&user), 1);
}

#[test]
fn the_command_line_opens_at_a_line_and_reports_mistakes() {
    let dir = TestDir::new();
    let path = dir.file("a.txt", b"one\ntwo\nthree\n");
    let new = dir.0.join("new.txt");
    let arguments = [&format!("{}:3:2", path.display()), "--wat", "new.txt"];
    let mut user = User::start(Args::from_request(&dir.request(&arguments)));
    assert!(user.sees("Amate does not know the option “--wat”."));
    user.click("OK");

    // Not on disk yet, so saving it creates it even if it stays empty.
    assert_eq!(user.title, "● new.txt - Amate");
    user.press(COMMAND, Key::S);
    assert_eq!(read(&new), b"");

    user.press(Modifiers::CTRL, Key::Tab);
    assert_eq!(user.title, "a.txt - Amate");
    assert!(user.sees("Line 3, column 2"), "{:?}", user.all_labels());
}

#[test]
fn a_file_that_cannot_be_opened_says_why() {
    let dir = TestDir::new();
    let user = User::with_files(&[&dir.0]);
    assert!(
        user.sees("It is a folder or a device, not a file."),
        "{:?}",
        user.all_labels()
    );
}

#[test]
fn the_clipboard_works_from_keys_and_menus() {
    let mut user = User::start(Args::default());
    user.type_text("one two");
    user.press(COMMAND, Key::A);
    assert!(
        user.sees("Line 1, column 8 · 7 selected"),
        "{:?}",
        user.all_labels()
    );
    user.send(vec![Event::Copy]);
    assert_eq!(user.clipboard, "one two");
    user.send(vec![Event::Paste("a\nb".into())]);
    user.assert_text("a\nb");
    user.press(COMMAND, Key::A);
    user.click("Edit");
    user.click("Cut");
    assert_eq!(user.clipboard.replace("\r\n", "\n"), "a\nb");
    user.assert_text("");
    user.click("Edit");
    user.click("Undo");
    user.assert_text("a\nb");
}

#[test]
fn composing_text_is_shown_but_only_the_result_is_written() {
    let mut user = User::start(Args::default());
    let preedit = |text: &str| {
        Event::Ime(ImeEvent::Preedit {
            text: text.to_owned(),
            active_range_chars: None,
        })
    };
    user.send(vec![preedit("に")]);
    user.send(vec![preedit("にほ")]);
    user.assert_text("");
    user.send(vec![
        preedit(""),
        Event::Ime(ImeEvent::Commit("日本".into())),
    ]);
    user.assert_text("日本");
    user.press(COMMAND, Key::Z);
    user.assert_text("");
}

#[test]
fn leaving_a_tab_while_composing_does_not_block_typing_in_it() {
    let mut user = User::start(Args::default());
    let preedit = |text: &str| {
        Event::Ime(ImeEvent::Preedit {
            text: text.to_owned(),
            active_range_chars: None,
        })
    };
    user.type_text("a");
    user.press(COMMAND, Key::N);
    user.press(Modifiers::CTRL, Key::Tab);
    user.send(vec![preedit("に")]);
    user.click("untitled 2");
    user.send(vec![preedit("")]);
    user.click("untitled 1 (unsaved)");
    user.type_text("bcd");
    user.assert_text("abcd");
}

#[test]
fn the_mouse_places_the_caret_and_selects_words_and_lines() {
    let mut user = User::start(Args::default());
    user.type_text("first second");
    user.press(Modifiers::NONE, Key::Enter);
    user.type_text("third");
    let editor = user.editor().bounds().unwrap();
    let first_line = editor.y0 as f32 + 8.0;
    let end = pos2(editor.x1 as f32 - 20.0, first_line);
    let start = pos2(editor.x0 as f32 + 12.0, first_line);

    user.click_at(end, PointerButton::Primary, 1);
    assert!(user.sees("Line 1, column 13"), "{:?}", user.all_labels());
    user.click_at(start, PointerButton::Primary, 2);
    assert!(
        user.sees("Line 1, column 6 · 5 selected"),
        "{:?}",
        user.all_labels()
    );
    user.click_at(start, PointerButton::Primary, 3);
    user.send(vec![Event::Copy]);
    assert_eq!(user.clipboard.trim_end(), "first second");
}

#[test]
fn encodings_and_line_endings_change_from_the_menus() {
    let dir = TestDir::new();
    let path = dir.file("a.txt", b"a\xF1o\n");
    let mut user = User::with_files(&[&path]);
    assert!(user.sees("Windows-1252 (ANSI)") && user.sees("Unix and macOS (LF)"));

    user.click("Encoding");
    user.click("Reopen as");
    user.click("ISO-8859-1");
    assert!(user.sees("ISO-8859-1"));

    user.click("Encoding");
    user.click("Convert to");
    user.click("UTF-8");
    user.click("Edit");
    user.click("Line endings");
    user.click("Windows (CRLF)");
    assert_eq!(user.title, "● a.txt - Amate");
    user.press(COMMAND, Key::S);
    assert_eq!(read(&path), "año\r\n".as_bytes());
}

#[test]
fn undoing_a_reload_saves_the_file_in_its_own_encoding() {
    let dir = TestDir::new();
    let path = dir.file("a.txt", "año".as_bytes());
    let mut user = User::with_files(&[&path]);
    user.click("Encoding");
    user.click("Reopen as");
    user.click("Windows-1252 (ANSI)");
    user.assert_text("aÃ±o");
    user.press(COMMAND, Key::Z);
    user.press(COMMAND, Key::S);
    assert_eq!(read(&path), "año".as_bytes());

    // Another program saved it in another encoding.
    fs::write(&path, b"other\xF1").unwrap();
    user.return_to_window();
    user.click("Reload from disk");
    user.assert_text("otherñ");
    user.press(COMMAND, Key::Z);
    user.press(COMMAND, Key::S);
    assert_eq!(read(&path), "año".as_bytes());
}

#[test]
fn files_can_be_dropped_on_the_window() {
    #[derive(Debug)]
    struct Dropped(PathBuf);
    impl egui::DroppedFile for Dropped {
        fn path(&self) -> &Path {
            &self.0
        }
        fn bytes(&self) -> Result<Vec<u8>, String> {
            unreachable!("Amate reads files itself")
        }
    }
    let dir = TestDir::new();
    let path = dir.file("a.txt", b"dropped");
    let mut user = User::start(Args::default());
    user.frame(RawInput {
        dropped_files: vec![Arc::new(Dropped(path))],
        ..RawInput::default()
    });
    user.wait_for_files();
    user.assert_text("dropped");
}

#[test]
fn moving_far_scrolls_and_draws_only_what_is_visible() {
    let dir = TestDir::new();
    let lines: Vec<String> = (1..=200_000).map(|line| format!("line {line}")).collect();
    let path = dir.file("big.txt", lines.join("\n").as_bytes());
    let mut user = User::with_files(&[&path]);
    assert!(user.text().starts_with("line 1\nline 2\n"));
    assert!(user.text().lines().count() < 100);

    user.press(COMMAND, Key::End);
    if cfg!(target_os = "macos") {
        user.press(COMMAND, Key::ArrowDown);
    }
    assert!(user.text().ends_with("line 200000"), "{}", user.text());
    user.type_text("!");
    user.press(Modifiers::NONE, Key::PageUp);
    assert!(!user.text().ends_with('!'));
}

#[test]
fn a_very_long_line_can_be_edited_at_its_end() {
    let dir = TestDir::new();
    let path = dir.file("long.txt", "ab\tc".repeat(500_000).as_bytes());
    let mut user = User::with_files(&[&path]);
    user.press(Modifiers::NONE, Key::End);
    user.type_text("!");
    user.press(COMMAND, Key::S);
    let saved = read(&path);
    assert_eq!(saved.len(), 2_000_001);
    assert!(saved.ends_with(b"c!"));
}

#[test]
fn menus_work_without_a_mouse() {
    let mut user = User::start(Args::default());
    user.press(Modifiers::NONE, Key::F10);
    user.press(Modifiers::NONE, Key::Enter);
    assert!(user.sees("Save all"), "{:?}", user.all_labels());
    user.press(Modifiers::NONE, Key::ArrowDown);
    user.press(Modifiers::NONE, Key::Enter);
    assert_eq!(user.title, "untitled 2 - Amate");
    assert!(!user.sees("Save all"), "the menu stays open");
    user.type_text("back in the text");
    user.assert_text("back in the text");
}

#[test]
fn typing_goes_on_after_looking_at_a_menu() {
    let mut user = User::start(Args::default());
    user.type_text("a");
    user.click("File");
    user.click("File");
    assert!(!user.sees("Save all"));
    user.type_text("b");
    user.assert_text("ab");

    user.click("File");
    user.press(Modifiers::NONE, Key::Escape);
    assert!(!user.sees("Save all"));
    user.type_text("c");
    user.assert_text("abc");
}

#[test]
fn closing_keeps_every_document_without_asking() {
    let dir = TestDir::new();
    let (a, b) = (
        dir.file("a.txt", b"a\xF1o\r\n"),
        dir.file("b.txt", b"one\ntwo"),
    );
    let mut user = User::with_session(&dir, Args::default());
    user.type_text("never saved 日本");
    user.picker.to_open.replace(vec![a.clone(), b.clone()]);
    user.press(COMMAND, Key::O);
    user.wait_for_files();
    user.press(Modifiers::NONE, Key::ArrowDown);
    user.press(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab);
    user.type_text("→");

    // Three times, because each start rebuilds everything from the last one.
    for _ in 0..3 {
        user = user.restart(&dir);
        assert_eq!(user.title, "● a.txt - Amate");
        user.assert_text("→año\n");
        assert!(user.sees("Line 1, column 2"), "{:?}", user.all_labels());
        assert!(user.sees("Windows-1252 (ANSI)") && user.sees("Windows (CRLF)"));
        assert!(user.sees("untitled 1 (unsaved)") && user.sees("b.txt"));
    }
    assert_eq!(read(&a), b"a\xF1o\r\n");
    assert_eq!(dir.copies(), 2);

    user.press(Modifiers::CTRL, Key::Tab);
    assert_eq!(user.title, "b.txt - Amate");
    assert!(user.sees("Line 2, column 1"), "{:?}", user.all_labels());
    user.press(Modifiers::CTRL, Key::Tab);
    user.assert_text("never saved 日本");
}

#[test]
fn a_crash_loses_nothing_that_was_backed_up() {
    let dir = TestDir::new();
    let path = dir.file("a.txt", b"one");
    let mut user = User::with_session(&dir, Args::default());
    user.type_text("new");
    user.picker.to_open.replace(vec![path]);
    user.press(COMMAND, Key::O);
    user.wait_for_files();
    user.type_text("x");
    let mut user = user.crash_and_restart(&dir);
    user.assert_text("xone");
    user.type_text("y");
    let mut user = user.crash_and_restart(&dir);
    assert!(user.text().contains('y'), "{}", user.text());
    user.press(Modifiers::CTRL, Key::Tab);
    user.assert_text("new");
}

#[test]
fn the_last_letters_before_closing_are_kept() {
    let dir = TestDir::new();
    let mut user = User::with_session(&dir, Args::default());
    user.type_text("a");
    user.is_closing = true;
    user.send(vec![Event::Text("b".into())]);
    assert!(user.closed);
    drop(user);
    User::with_session(&dir, Args::default()).assert_text("ab");
}

#[test]
fn a_minimized_window_closes_without_losing_anything() {
    let dir = TestDir::new();
    let mut user = User::with_session(&dir, Args::default());
    user.type_text("kept");
    user.is_minimized = true;
    let user = user.restart(&dir);
    user.assert_text("kept");

    // Without a session it has to come up and ask.
    let mut user = User::start(Args::default());
    user.type_text("asked");
    user.is_minimized = true;
    user.close_window();
    assert!(!user.closed && !user.is_minimized);
    user.settle();
    assert!(
        user.sees("Save changes to “untitled 1”?"),
        "{:?}",
        user.all_labels()
    );
}

#[test]
fn closing_a_tab_still_asks_and_discarding_deletes_the_copy() {
    let dir = TestDir::new();
    let mut user = User::with_session(&dir, Args::default());
    user.type_text("secret");
    let mut user = user.restart(&dir);
    assert_eq!(dir.copies(), 1);
    user.press(COMMAND, Key::W);
    assert!(
        user.sees("Save changes to “untitled 1”?"),
        "{:?}",
        user.all_labels()
    );
    user.click("Don't save");
    let user = user.restart(&dir);
    user.assert_text("");
    assert_eq!(dir.copies(), 0);
}

#[test]
fn saving_a_kept_document_deletes_its_copy() {
    let dir = TestDir::new();
    let path = dir.file("a.txt", b"one");
    let mut user = User::with_session(&dir, Args::default());
    user.picker.to_open.replace(vec![path.clone()]);
    user.press(COMMAND, Key::O);
    user.wait_for_files();
    user.type_text("x");
    let mut user = user.restart(&dir);
    user.press(COMMAND, Key::S);
    assert_eq!(read(&path), b"xone");
    let user = user.restart(&dir);
    assert_eq!(user.title, "a.txt - Amate");
    assert_eq!(dir.copies(), 0);
}

#[test]
fn files_from_the_command_line_open_beside_the_session() {
    let dir = TestDir::new();
    let path = dir.file("a.txt", b"from the command line");
    let mut user = User::with_session(&dir, Args::default());
    user.type_text("kept");
    user.close_window();
    drop(user);

    let args = Args {
        files: vec![(path, None)],
        unknown_options: Vec::new(),
    };
    let mut user = User::with_session(&dir, args);
    user.assert_text("from the command line");

    // With changes in both, neither copy may take the place of the other.
    user.type_text("x");
    let mut user = user.restart(&dir);
    user.assert_text("xfrom the command line");
    user.press(Modifiers::CTRL, Key::Tab);
    user.assert_text("kept");
}

#[test]
fn a_line_from_the_command_line_wins_over_the_one_of_the_session() {
    let dir = TestDir::new();
    let path = dir.file("a.txt", b"one\ntwo\nthree");
    let mut user = User::with_session(&dir, Args::default());
    user.picker.to_open.replace(vec![path]);
    user.press(COMMAND, Key::O);
    user.wait_for_files();
    user.close_window();
    drop(user);

    let args = Args::from_request(&dir.request(&["a.txt:3"]));
    let user = User::with_session(&dir, args);
    assert!(user.sees("Line 3, column 1"), "{:?}", user.all_labels());
}

#[test]
fn a_file_changed_while_amate_was_closed_asks_which_text_to_keep() {
    let dir = TestDir::new();
    let path = dir.file("a.txt", b"one");
    let mut user = User::with_session(&dir, Args::default());
    user.picker.to_open.replace(vec![path.clone()]);
    user.press(COMMAND, Key::O);
    user.wait_for_files();
    user.type_text("x");
    user.close_window();
    drop(user);
    fs::write(&path, b"theirs, longer").unwrap();

    let mut user = User::with_session(&dir, Args::default());
    assert!(
        user.sees("“a.txt” changed on disk"),
        "{:?}",
        user.all_labels()
    );
    user.click("Reload from disk");
    user.assert_text("theirs, longer");
    user.press(COMMAND, Key::Z);
    user.assert_text("xone");
}

#[test]
fn files_that_are_gone_are_forgotten_unless_they_had_changes() {
    let dir = TestDir::new();
    let (a, b) = (dir.file("a.txt", b"a"), dir.file("b.txt", b"b"));
    let mut user = User::with_session(&dir, Args::default());
    user.picker.to_open.replace(vec![a.clone(), b.clone()]);
    user.press(COMMAND, Key::O);
    user.wait_for_files();
    user.type_text("x");
    user.close_window();
    drop(user);
    fs::remove_file(&a).unwrap();
    fs::remove_file(&b).unwrap();

    let mut user = User::with_session(&dir, Args::default());
    assert!(
        !user.sees("Close a.txt") && !user.sees("OK"),
        "{:?}",
        user.all_labels()
    );
    user.assert_text("xb");
    user.press(COMMAND, Key::S);
    assert_eq!(read(&b), b"xb");
}

#[test]
fn starting_amate_again_opens_its_files_in_this_window() {
    let dir = TestDir::new();
    dir.file("a.txt", b"one\ntwo\nthree");
    dir.file("b.txt", b"b");
    let mut user = User::with_session(&dir, Args::default());
    user.type_text("first");

    // Relative paths, from wherever the other one was started.
    let other = dir.start_amate(&["b.txt", "a.txt:2:3"]);
    assert!(matches!(user.wait_for(other), Claim::Delivered));
    assert!(user.was_brought_to_front);
    assert_eq!(user.title, "a.txt - Amate");
    assert!(user.sees("Line 2, column 3"), "{:?}", user.all_labels());
    assert!(user.sees("b.txt") && user.sees("untitled 1 (unsaved)"));

    let other = dir.start_amate(&["--wat"]);
    assert!(matches!(user.wait_for(other), Claim::Delivered));
    assert!(
        user.sees("Amate does not know the option “--wat”."),
        "{:?}",
        user.all_labels()
    );
}

#[test]
fn starting_amate_again_brings_back_a_minimized_window() {
    let dir = TestDir::new();
    let mut user = User::with_session(&dir, Args::default());
    user.type_text("first");
    user.is_minimized = true;
    let other = dir.start_amate(&[]);
    assert!(matches!(user.wait_for(other), Claim::Delivered));
    assert!(!user.is_minimized && user.was_brought_to_front);
    user.settle();
    user.assert_text("first");
    assert!(!user.sees("untitled 2"), "{:?}", user.all_labels());
}

#[test]
fn whoever_starts_while_the_window_closes_opens_the_next_one() {
    let dir = TestDir::new();
    dir.file("a.txt", b"from the other");
    let mut user = User::with_session(&dir, Args::default());
    user.type_text("first");
    let other = dir.start_amate(&["a.txt"]);
    // Time for the window to notice it, but not to answer.
    thread::sleep(Duration::from_millis(400));
    user.close_window();
    assert!(user.closed);
    drop(user);

    let Claim::Owner(instance) = other.join().unwrap() else {
        panic!("a closed window took the file");
    };
    let args = Args::from_request(&dir.request(&["a.txt"]));
    let mut user = User::with_instance(instance, args);
    user.assert_text("from the other");
    user.press(Modifiers::CTRL, Key::Tab);
    user.assert_text("first");
}

#[test]
fn the_window_opens_where_it_was() {
    let dir = TestDir::new();
    let place = |x| Placement {
        position: Some((x, 77)),
        size: (800, 500),
        maximized: false,
    };
    let mut user = User::with_session(&dir, Args::default());
    assert_eq!(user.app.window.placement(), None);
    user.app.window = Tracker::new(Some(place(-333)));
    let mut user = user.restart(&dir);
    assert_eq!(user.app.window.placement(), Some(place(-333)));

    // Moving it is enough to remember it, even if the computer shuts down.
    user.wait_for_backup();
    user.app.window = Tracker::new(Some(place(12)));
    let user = user.crash_and_restart(&dir);
    assert_eq!(user.app.window.placement(), Some(place(12)));
}

#[test]
fn without_a_place_for_the_session_it_says_so_and_asks() {
    let error = io::ErrorKind::PermissionDenied.into();
    let mut user = User::open_window(Args::default(), Some(Err(error)));
    assert!(
        user.sees("Could not back up your unsaved text"),
        "{:?}",
        user.all_labels()
    );
    user.click("OK");
    user.type_text("precious");
    user.close_window();
    assert!(!user.closed);
    assert!(
        user.sees("Save changes to “untitled 1”?"),
        "{:?}",
        user.all_labels()
    );
}

#[test]
fn a_backup_that_fails_is_announced_once_and_closing_asks_again() {
    let dir = TestDir::new();
    let mut user = User::with_session(&dir, Args::default());
    // Something else has the name of the first copy, so it cannot be written.
    let obstacle = dir.session().join("0.txt");
    fs::create_dir_all(obstacle.join("x")).unwrap();
    user.type_text("precious");
    let start = Instant::now();
    while !user.sees("Could not back up your unsaved text") {
        assert!(start.elapsed() < LOAD_TIMEOUT, "it never said so");
        user.settle();
    }
    user.click("OK");
    user.type_text("!");
    std::thread::sleep(Duration::from_millis(50));
    user.settle();
    assert!(!user.sees("OK"), "{:?}", user.all_labels());

    user.close_window();
    assert!(!user.closed);
    user.click("Cancel");
    user.assert_text("precious!");

    // It tries again by itself, without waiting for another change.
    fs::remove_dir_all(&obstacle).unwrap();
    user.crash_and_restart(&dir).assert_text("precious!");
}

#[test]
fn encodings_chosen_by_hand_are_remembered() {
    let dir = TestDir::new();
    let path = dir.file("a.txt", b"a\xF1o");
    let mut user = User::with_session(&dir, Args::default());
    user.picker.to_open.replace(vec![path.clone()]);
    user.press(COMMAND, Key::O);
    user.wait_for_files();
    user.click("Encoding");
    user.click("Reopen as");
    user.click("ISO-8859-1");
    let mut user = user.restart(&dir);
    assert!(user.sees("ISO-8859-1"), "{:?}", user.all_labels());

    // Only for the version of the file it was chosen for.
    user.close_window();
    drop(user);
    fs::write(&path, "→ año").unwrap();
    let user = User::with_session(&dir, Args::default());
    user.assert_text("→ año");
}
