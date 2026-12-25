//! The text nobody saved: whatever happens to the directory, it comes back.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use amate_core::encoding::Encoding;
use amate_io::disk_stamp;
use amate_io::instance::{Claim, Instance, Request};
use amate_io::session::{
    Placement, Restored, Session, SessionError, SessionStore, SessionTab, Unsaved,
};

/// On a monitor to the left of the main one.
const WINDOW: Placement = Placement {
    position: Some((-1500, 20)),
    size: (960, 640),
    maximized: true,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("amate-session-{}-{unique}", std::process::id());
        Self(std::env::temp_dir().join(name))
    }

    fn open(&self) -> Result<(SessionStore, Restored), SessionError> {
        let request = Request {
            directory: PathBuf::new(),
            arguments: Vec::new(),
        };
        match Instance::claim(&self.0, &request).unwrap() {
            Claim::Owner(instance) => SessionStore::open(&instance),
            other => panic!("{other:?}"),
        }
    }

    /// What the next run of Amate gets.
    fn reopen(&self) -> Restored {
        self.open().unwrap().1
    }

    fn save(&self, tabs: Vec<SessionTab>) {
        let (mut store, _) = self.open().unwrap();
        let session = Session {
            tabs,
            ..Session::default()
        };
        store.save(&session).unwrap();
    }

    fn texts(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name.ends_with(".txt") || name.ends_with(".tmp"))
            .collect();
        names.sort();
        names
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // Best effort: a leftover temporary directory must not hide the test's own result.
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn unsaved(id: u64, text: &str) -> SessionTab {
    SessionTab {
        untitled: 1,
        encoding: Some(Encoding::Utf8),
        line: 1,
        column: 1,
        unsaved: Some(Unsaved {
            id,
            revision: 1,
            text: text.into(),
        }),
        ..SessionTab::default()
    }
}

fn text_of(tab: &SessionTab) -> String {
    let unsaved = tab.unsaved.as_ref().expect("unsaved text");
    unsaved.text.chunks().collect()
}

fn all_texts(restored: &Restored) -> Vec<String> {
    let mut texts: Vec<String> = restored
        .session
        .tabs
        .iter()
        .filter(|tab| tab.unsaved.is_some())
        .map(text_of)
        .collect();
    texts.sort();
    texts
}

#[test]
fn everything_comes_back_as_it_was() {
    let directory = TempDir::new();
    let text = "mixed\r\nlines\rand\n → 日本語 👨‍👩‍👧 \0 \u{FEFF}end";
    let own_path = std::env::current_exe().unwrap();
    let odd_path = Path::new("/tmp/quote\" back\\slash\ttab\nline ñ 日本 😀 = [x] # y.txt");
    let first = SessionTab {
        path: Some(odd_path.to_owned()),
        encoding: Some(Encoding::Windows1252),
        stamp: disk_stamp(&own_path).unwrap(),
        line: 12,
        column: 7,
        ..unsaved(5, text)
    };
    let clean = SessionTab {
        path: Some(own_path.clone()),
        stamp: disk_stamp(&own_path).unwrap(),
        line: 1,
        column: 1,
        ..SessionTab::default()
    };
    {
        let (mut store, restored) = directory.open().unwrap();
        assert!(restored.session.tabs.is_empty());
        let session = Session {
            tabs: vec![first.clone(), clean, unsaved(9, "")],
            active: 1,
            window: Some(WINDOW),
        };
        store.save(&session).unwrap();
    }

    let restored = directory.reopen();
    let [a, b, c] = restored.session.tabs.as_slice() else {
        panic!("{restored:?}");
    };
    assert_eq!(text_of(a), text);
    assert_eq!(a.path, first.path);
    assert_eq!(a.encoding, first.encoding);
    assert_eq!(a.stamp, first.stamp);
    assert_eq!((a.line, a.column), (12, 7));
    assert_eq!(b.path.as_deref(), Some(own_path.as_path()));
    assert_eq!(b.stamp, first.stamp);
    assert!(b.unsaved.is_none());
    assert_eq!((c.untitled, text_of(c).as_str()), (1, ""));
    assert_eq!(restored.session.active, 1);
    assert_eq!(restored.session.window, Some(WINDOW));
    assert_eq!(restored.next_id, 10);
    assert!(restored.unreadable.is_empty());
}

#[test]
fn only_texts_that_are_still_unsaved_stay_on_disk() {
    let directory = TempDir::new();
    let (mut store, _) = directory.open().unwrap();
    let mut session = Session {
        tabs: vec![unsaved(1, "one"), unsaved(2, "two")],
        ..Session::default()
    };
    store.save(&session).unwrap();
    assert_eq!(directory.texts(), ["1.txt", "2.txt"]);

    session.tabs.remove(0);
    session.tabs[0].unsaved = Some(Unsaved {
        id: 2,
        revision: 2,
        text: "two, edited".into(),
    });
    store.save(&session).unwrap();
    assert_eq!(directory.texts(), ["2.txt"]);
    drop(store);
    assert_eq!(all_texts(&directory.reopen()), ["two, edited"]);
}

#[test]
fn a_damaged_index_does_not_cost_any_text() {
    let intact = {
        let directory = TempDir::new();
        directory.save(vec![unsaved(1, "one"), unsaved(2, "two")]);
        fs::read(directory.0.join("session.toml")).unwrap()
    };
    let mut damaged: Vec<Vec<u8>> = (0..intact.len())
        .map(|end| intact[..end].to_vec())
        .collect();
    damaged.push(b"\xFF\xFE\0garbage \" = [[tab]]\n= = =".to_vec());
    damaged.push(
        String::from_utf8(intact.clone())
            .unwrap()
            .replace("backup = 2", "backup = 1")
            .into(),
    );
    damaged.push(
        String::from_utf8(intact)
            .unwrap()
            .replace("active = 0", "active = 99")
            .into(),
    );
    for index in damaged {
        let directory = TempDir::new();
        directory.save(vec![unsaved(1, "one"), unsaved(2, "two")]);
        fs::write(directory.0.join("session.toml"), &index).unwrap();
        let restored = directory.reopen();
        let shown = String::from_utf8_lossy(&index);
        assert_eq!(all_texts(&restored), ["one", "two"], "{shown}");
        assert!(
            restored.session.active < restored.session.tabs.len(),
            "{shown}"
        );
        assert!(restored.next_id > 2, "{shown}");
    }
}

#[test]
fn a_text_the_index_does_not_mention_comes_back_too() {
    let directory = TempDir::new();
    directory.save(vec![unsaved(1, "one")]);
    // Amate died after writing the text and before writing the index.
    fs::write(directory.0.join("7.txt"), "written just before the crash").unwrap();
    fs::write(directory.0.join("8.tmp"), "half writ").unwrap();
    fs::write(directory.0.join("notes.md"), "not from Amate").unwrap();
    let (mut store, restored) = directory.open().unwrap();
    assert_eq!(
        all_texts(&restored),
        ["one", "written just before the crash"]
    );
    assert_eq!(restored.next_id, 8);

    store.save(&restored.session).unwrap();
    assert_eq!(directory.texts(), ["1.txt", "7.txt"]);
    assert!(directory.0.join("notes.md").exists());
}

#[test]
fn a_text_that_cannot_be_read_is_reported_and_kept() {
    let directory = TempDir::new();
    directory.save(vec![unsaved(1, "one"), unsaved(2, "two")]);
    // A directory in its place fails to read on every system.
    let broken = directory.0.join("2.txt");
    fs::remove_file(&broken).unwrap();
    fs::create_dir(&broken).unwrap();
    let (mut store, restored) = directory.open().unwrap();
    assert_eq!(all_texts(&restored), ["one"]);
    assert_eq!(restored.unreadable, std::slice::from_ref(&broken));
    assert_eq!(restored.next_id, 3);

    // Whatever was in the way is gone, and a later save still leaves the text alone.
    fs::remove_dir(&broken).unwrap();
    fs::write(&broken, "two").unwrap();
    store.save(&restored.session).unwrap();
    drop(store);
    assert_eq!(all_texts(&directory.reopen()), ["one", "two"]);
}

#[test]
fn a_text_that_is_not_utf8_still_opens() {
    let directory = TempDir::new();
    directory.save(vec![unsaved(1, "one")]);
    fs::write(directory.0.join("1.txt"), b"a\xF1o").unwrap();
    assert_eq!(all_texts(&directory.reopen()), ["año"]);
}

#[test]
fn a_session_from_a_newer_version_is_left_alone() {
    let directory = TempDir::new();
    directory.save(vec![unsaved(1, "one")]);
    let index = directory.0.join("session.toml");
    let newer = fs::read_to_string(&index)
        .unwrap()
        .replace("schema_version = 1", "schema_version = 2");
    fs::write(&index, &newer).unwrap();
    let error = directory.open().unwrap_err();
    assert!(matches!(error, SessionError::Newer), "{error}");
    assert_eq!(fs::read_to_string(&index).unwrap(), newer);
    assert_eq!(directory.texts(), ["1.txt"]);
}

#[test]
fn a_store_keeps_the_directory_taken_until_it_is_gone() {
    let directory = TempDir::new();
    let (store, _) = directory.open().unwrap();
    // The instance is gone, but the store could still be writing from another thread.
    let lock = fs::File::open(directory.0.join("lock")).unwrap();
    assert!(lock.try_lock().is_err());
    drop(store);
    lock.try_lock().unwrap();
}

#[test]
fn the_place_of_the_window_is_optional_and_never_half_read() {
    let window_after = |lines: &str| {
        let directory = TempDir::new();
        directory.save(vec![unsaved(1, "one")]);
        let index = directory.0.join("session.toml");
        let source = fs::read_to_string(&index).unwrap();
        let source = source.replace("active = 0\n", &format!("active = 0\n{lines}\n"));
        fs::write(&index, source).unwrap();
        let restored = directory.reopen();
        assert_eq!(all_texts(&restored), ["one"], "{lines}");
        restored.session.window
    };
    // As the versions before it wrote.
    assert_eq!(window_after(""), None);
    let wayland = Placement {
        position: None,
        maximized: false,
        ..WINDOW
    };
    assert_eq!(window_after("window_size = [960, 640]"), Some(wayland));
    for damaged in ["[960, -640]", "[960]", "960, 640", "[1e9, 640]", "[, ]", ""] {
        let lines = format!("window_position = [1, 2]\nwindow_size = {damaged}");
        assert_eq!(window_after(&lines), None, "{damaged}");
    }
}

#[test]
fn a_failed_save_keeps_what_was_there_and_can_be_repeated() {
    let directory = TempDir::new();
    let (mut store, _) = directory.open().unwrap();
    let mut session = Session {
        tabs: vec![unsaved(1, "one"), unsaved(2, "two")],
        ..Session::default()
    };
    store.save(&session).unwrap();

    // The new text cannot be written: something else has its name.
    fs::create_dir_all(directory.0.join("3.txt/x")).unwrap();
    session.tabs.remove(0);
    session.tabs.push(unsaved(3, "three"));
    store.save(&session).unwrap_err();
    assert_eq!(
        fs::read_to_string(directory.0.join("1.txt")).unwrap(),
        "one"
    );

    fs::remove_dir_all(directory.0.join("3.txt")).unwrap();
    store.save(&session).unwrap();
    drop(store);
    assert_eq!(all_texts(&directory.reopen()), ["three", "two"]);
}

#[cfg(unix)]
#[test]
fn nobody_else_can_read_the_unsaved_text() {
    use std::os::unix::fs::PermissionsExt;
    let directory = TempDir::new();
    directory.save(vec![unsaved(1, "secret")]);
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&directory.0), 0o700);
    assert_eq!(mode(&directory.0.join("1.txt")), 0o600);
    assert_eq!(mode(&directory.0.join("session.toml")), 0o600);
}
