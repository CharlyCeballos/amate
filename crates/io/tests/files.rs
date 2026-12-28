//! Real files on disk: nothing is lost, and nothing changes that the user did not change.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use amate_core::command::Command;
use amate_core::encoding::Encoding;
use amate_io::{LoadError, Replace, SaveError, disk_stamp, load, save};

/// A directory of its own per test, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("amate-io-{}-{unique}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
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

fn open(path: &Path) -> amate_io::LoadedFile {
    load(path, None, |_| {}).unwrap()
}

/// Opens and saves without edits; the file must keep its exact bytes.
fn assert_untouched_by_saving(path: &Path) {
    let before = fs::read(path).unwrap();
    let loaded = open(path);
    let bytes = loaded.document.to_bytes().unwrap();
    save(path, &bytes, Replace::Version(loaded.stamp)).unwrap();
    assert!(
        fs::read(path).unwrap() == before,
        "{} changed",
        path.display()
    );
}

#[test]
fn the_hostile_corpus_survives_open_and_save() {
    let dir = TempDir::new();
    let long_line = vec![b'x'; 10 * 1024 * 1024];
    let every_byte: Vec<u8> = (0..=255).cycle().take(4096).collect();
    let corpus: [(&str, &[u8]); 14] = [
        ("empty.txt", b""),
        ("utf8.txt", "año 日本 😀\n".as_bytes()),
        ("utf8-bom.txt", b"\xEF\xBB\xBFhola\r\n"),
        ("utf16-le.txt", b"\xFF\xFEa\0\r\0\n\0"),
        ("utf16-be.txt", b"\xFE\xFF\0a\0\r\0\n"),
        ("utf16-broken.txt", b"\xFF\xFEa\0\x00"),
        ("cp1252.txt", b"a\xF1o \x80\r\n"),
        ("latin1.txt", b"a\xF1o\n"),
        ("shift-jis.txt", b"\x93\xFA\x96\x7B\x8C\xEA\r\n"),
        ("mixed-endings.txt", b"a\r\nb\nc\rd\n\r"),
        ("no-final-newline.txt", b"a\nb"),
        ("binary.bin", &every_byte),
        ("ten-megabytes-one-line.txt", &long_line),
        ("emoji-📝-ñ.txt", b"hola\n"),
    ];
    for (name, bytes) in corpus {
        assert_untouched_by_saving(&dir.file(name, bytes));
    }
    assert_eq!(
        dir.names().len(),
        corpus.len(),
        "no temporary file is left behind"
    );
}

#[test]
fn paths_longer_than_260_characters_work() {
    let dir = TempDir::new();
    let deep = dir.0.join("d".repeat(120)).join("e".repeat(120));
    fs::create_dir_all(&deep).unwrap();
    let path = deep.join("archivo-con-nombre-largo.txt");
    assert!(path.as_os_str().len() > 260);
    fs::write(&path, "hola\n").unwrap();
    assert_untouched_by_saving(&path);
}

#[test]
fn edits_reach_the_disk_and_shorter_text_leaves_no_tail() {
    let dir = TempDir::new();
    let path = dir.file("a.txt", b"un texto largo\n");
    let mut loaded = open(&path);
    let view = loaded.document.add_view();
    loaded.document.execute(view, &Command::SelectAll);
    loaded
        .document
        .execute(view, &Command::InsertText("ñ".into()));
    save(
        &path,
        &loaded.document.to_bytes().unwrap(),
        Replace::Version(loaded.stamp),
    )
    .unwrap();
    assert_eq!(fs::read(&path).unwrap(), "ñ".as_bytes());
}

#[test]
fn a_new_file_is_created() {
    let dir = TempDir::new();
    let path = dir.0.join("nuevo.txt");
    let stamp = save(&path, b"hola", Replace::Any).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"hola");
    assert_eq!(disk_stamp(&path).unwrap(), Some(stamp));
}

#[test]
fn a_file_changed_by_another_program_is_not_overwritten_unasked() {
    let dir = TempDir::new();
    let path = dir.file("a.txt", b"original");
    let loaded = open(&path);
    fs::write(&path, b"cambio ajeno").unwrap();
    let error = save(&path, b"mio", Replace::Version(loaded.stamp)).unwrap_err();
    assert!(matches!(error, SaveError::ChangedOnDisk), "{error:?}");
    assert_eq!(fs::read(&path).unwrap(), b"cambio ajeno");
    save(&path, b"mio", Replace::Any).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"mio");
}

#[test]
fn a_file_that_appeared_meanwhile_is_not_overwritten_unasked() {
    let dir = TempDir::new();
    let path = dir.file("a.txt", b"de otro programa");
    let error = save(&path, b"mio", Replace::Nothing).unwrap_err();
    assert!(matches!(error, SaveError::ChangedOnDisk), "{error:?}");
    assert_eq!(fs::read(&path).unwrap(), b"de otro programa");
}

#[test]
fn a_deleted_file_can_be_saved_again() {
    let dir = TempDir::new();
    let path = dir.file("a.txt", b"original");
    let loaded = open(&path);
    fs::remove_file(&path).unwrap();
    assert_eq!(disk_stamp(&path).unwrap(), None);
    save(&path, b"original", Replace::Version(loaded.stamp)).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"original");
}

#[test]
fn a_read_only_file_is_refused_and_left_alone() {
    let dir = TempDir::new();
    let path = dir.file("a.txt", b"protegido");
    let writable = fs::metadata(&path).unwrap().permissions();
    let mut read_only = writable.clone();
    read_only.set_readonly(true);
    fs::set_permissions(&path, read_only).unwrap();
    let error = save(&path, b"otro", Replace::Any).unwrap_err();
    fs::set_permissions(&path, writable).unwrap();
    assert!(matches!(error, SaveError::ReadOnly), "{error:?}");
    assert_eq!(fs::read(&path).unwrap(), b"protegido");
    assert_eq!(dir.names(), ["a.txt"]);
}

#[test]
fn hard_links_keep_pointing_to_the_same_file() {
    let dir = TempDir::new();
    let path = dir.file("a.txt", b"uno");
    let twin = dir.0.join("b.txt");
    fs::hard_link(&path, &twin).unwrap();
    save(&path, b"dos", Replace::Any).unwrap();
    assert_eq!(fs::read(&twin).unwrap(), b"dos");
}

#[test]
fn a_directory_is_not_a_document() {
    let dir = TempDir::new();
    assert!(matches!(
        load(&dir.0, None, |_| {}),
        Err(LoadError::NotAFile)
    ));
}

#[test]
fn reopening_with_the_wrong_encoding_fails_instead_of_guessing() {
    let dir = TempDir::new();
    let path = dir.file("a.txt", b"a\xF1o");
    assert!(matches!(
        load(&path, Some(Encoding::Utf8), |_| {}),
        Err(LoadError::Decode(_))
    ));
    let latin1 = load(&path, Some(Encoding::Iso8859_1), |_| {}).unwrap();
    assert_eq!(latin1.document.text(), "año");
}

#[test]
fn progress_reaches_the_end() {
    let dir = TempDir::new();
    let path = dir.file("a.txt", &vec![b'a'; 3 * 1024 * 1024]);
    let mut seen = Vec::new();
    load(&path, None, |progress| seen.push(progress)).unwrap();
    assert!(
        seen.len() > 1 && seen.is_sorted() && seen.last() == Some(&1.0),
        "{seen:?}"
    );
}

#[cfg(windows)]
#[test]
fn a_file_locked_by_another_program_stays_intact() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = TempDir::new();
    let path = dir.file("a.txt", b"original");
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&path)
        .unwrap();
    assert!(matches!(
        save(&path, b"otro", Replace::Any),
        Err(SaveError::Io(_))
    ));
    drop(lock);
    assert_eq!(fs::read(&path).unwrap(), b"original");
    assert_eq!(dir.names(), ["a.txt"]);
}

#[cfg(unix)]
#[test]
fn symbolic_links_and_permissions_survive() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new();
    let path = dir.file("real.sh", b"uno");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o750)).unwrap();
    let link = dir.0.join("link.sh");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    save(&link, b"dos", Replace::Any).unwrap();
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!(fs::read(&path).unwrap(), b"dos");
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o750
    );
}
