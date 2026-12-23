//! What was open when Amate closed, with the text of every document that was not saved.
//!
//! The directory holds `session.toml` and one `<id>.txt` per unsaved document: plain UTF-8, so
//! that a person can rescue them by hand. See ADR 0005.

use std::collections::{HashMap, HashSet};
use std::fmt::{self, Write as _};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use amate_core::document::Snapshot;
use amate_core::encoding::{Encoding, decode};

use crate::DiskStamp;
use crate::instance::Instance;
use crate::private::{PARTIAL_EXTENSION, replace_file};

const INDEX_NAME: &str = "session.toml";
const TEXT_EXTENSION: &str = "txt";
const SCHEMA_VERSION: i64 = 1;

#[derive(Debug, Default)]
pub struct Session {
    pub tabs: Vec<SessionTab>,
    /// Index in `tabs`.
    pub active: usize,
    /// `None` if it was never known.
    pub window: Option<Placement>,
}

/// Where the window is when it is neither minimized nor maximized, in the unit in which the system
/// places windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Placement {
    /// Of the outer corner. `None` where programs cannot know it, as on Wayland.
    pub position: Option<(i32, i32)>,
    /// Of the inside, without the title bar.
    pub size: (u32, u32),
    pub maximized: bool,
}

#[derive(Clone, Debug, Default)]
pub struct SessionTab {
    pub path: Option<PathBuf>,
    /// Number in the name of a document without a path; 0 if it has none.
    pub untitled: u32,
    pub encoding: Option<Encoding>,
    /// The version on disk the text came from.
    pub stamp: Option<DiskStamp>,
    /// Place of the caret, one-based.
    pub line: usize,
    pub column: usize,
    /// `None` when the file on disk already holds the text.
    pub unsaved: Option<Unsaved>,
}

#[derive(Clone, Debug)]
pub struct Unsaved {
    /// Names the file with the text; no other document may use it.
    pub id: u64,
    /// The text is written again only when this changes.
    pub revision: u64,
    pub text: Snapshot,
}

/// What an earlier run left.
#[derive(Debug)]
pub struct Restored {
    pub session: Session,
    /// Files with unsaved text that could not be read. They stay where they are.
    pub unreadable: Vec<PathBuf>,
    /// The first id no file uses.
    pub next_id: u64,
}

#[derive(Debug)]
pub enum SessionError {
    /// A newer Amate wrote it. Touching it could lose what this version does not understand.
    Newer,
    Io(io::Error),
}

impl fmt::Display for SessionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Newer => formatter.write_str("a newer version wrote the session"),
            Self::Io(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for SessionError {}

impl From<io::Error> for SessionError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// The files of the session.
#[derive(Debug)]
pub struct SessionStore {
    directory: PathBuf,
    /// Revision of each text on disk, by id.
    written: HashMap<u64, u64>,
    /// Texts that could not be read, which must not be deleted.
    unreadable: HashSet<u64>,
    /// Nobody else may use the directory while this can still write in it.
    _lock: Arc<File>,
}

impl SessionStore {
    /// Reads what the directory of the instance holds.
    pub fn open(instance: &Instance) -> Result<(Self, Restored), SessionError> {
        let directory = instance.directory();
        let index = match fs::read(directory.join(INDEX_NAME)) {
            Ok(bytes) => parse_index(&String::from_utf8_lossy(&bytes))?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Index::default(),
            Err(error) => return Err(error.into()),
        };
        let mut store = Self {
            directory: directory.to_owned(),
            written: HashMap::new(),
            unreadable: HashSet::new(),
            _lock: instance.lock(),
        };
        let restored = store.read_texts(index)?;
        Ok((store, restored))
    }

    fn read_texts(&mut self, index: Index) -> io::Result<Restored> {
        let mut on_disk = self.stored_ids(TEXT_EXTENSION)?;
        on_disk.sort_unstable();
        let mut used = HashSet::new();
        let mut session = Session {
            window: index.window(),
            ..Session::default()
        };
        for (position, (mut tab, backup)) in index.tabs.into_iter().enumerate() {
            // Two documents with one text can only come from a damaged index.
            if let Some(id) = backup.filter(|id| used.insert(*id)) {
                tab.unsaved = self.read_text(id);
            }
            if tab.path.is_none() && tab.unsaved.is_none() {
                continue;
            }
            if position == index.active {
                session.active = session.tabs.len();
            }
            session.tabs.push(tab);
        }
        // Written just before a crash, or lost by a damaged index.
        for id in &on_disk {
            if used.insert(*id) {
                let unsaved = self.read_text(*id);
                session.tabs.extend(unsaved.map(|unsaved| SessionTab {
                    line: 1,
                    column: 1,
                    unsaved: Some(unsaved),
                    ..SessionTab::default()
                }));
            }
        }
        let mut unreadable: Vec<PathBuf> = self
            .unreadable
            .iter()
            .map(|id| self.text_path(*id))
            .collect();
        unreadable.sort();
        Ok(Restored {
            session,
            unreadable,
            next_id: used.iter().max().map_or(0, |id| id + 1),
        })
    }

    fn read_text(&mut self, id: u64) -> Option<Unsaved> {
        let Ok(bytes) = fs::read(self.text_path(id)) else {
            self.unreadable.insert(id);
            return None;
        };
        let text = match std::str::from_utf8(&bytes) {
            Ok(text) => text.into(),
            // Something else changed the file. Any bytes open as some text.
            Err(_) => Snapshot::from(&*decode(&bytes).0),
        };
        Some(Unsaved {
            id,
            revision: 0,
            text,
        })
    }

    /// Replaces the stored session. Whatever fails, every text stored before is still there.
    pub fn save(&mut self, session: &Session) -> io::Result<()> {
        // In this order: a crash halfway leaves a text too many, never one too few.
        for unsaved in session.tabs.iter().filter_map(|tab| tab.unsaved.as_ref()) {
            if self.written.get(&unsaved.id) == Some(&unsaved.revision) {
                continue;
            }
            let chunks = unsaved.text.chunks().map(str::as_bytes);
            replace_file(&self.text_path(unsaved.id), chunks)?;
            self.written.insert(unsaved.id, unsaved.revision);
        }
        let index = render_index(session);
        replace_file(&self.directory.join(INDEX_NAME), [index.as_bytes()])?;
        sync_directory(&self.directory);
        // The session is safe. What cannot be deleted now is tried again on the next save, and at
        // worst comes back as one more tab.
        let _ = self.remove_saved_texts(session);
        Ok(())
    }

    fn remove_saved_texts(&mut self, session: &Session) -> io::Result<()> {
        let unsaved = session.tabs.iter().filter_map(|tab| tab.unsaved.as_ref());
        let needed: HashSet<u64> = unsaved.map(|unsaved| unsaved.id).collect();
        self.written.retain(|id, _| needed.contains(id));
        for id in self.stored_ids(TEXT_EXTENSION)? {
            if !needed.contains(&id) && !self.unreadable.contains(&id) {
                fs::remove_file(self.text_path(id))?;
            }
        }
        // Left by a crash while writing them.
        for id in self.stored_ids(PARTIAL_EXTENSION)? {
            fs::remove_file(self.directory.join(file_name(id, PARTIAL_EXTENSION)))?;
        }
        Ok(())
    }

    /// Files that Amate writes, `<id>.<extension>`. Names such as "007.txt" are not its own.
    fn stored_ids(&self, extension: &str) -> io::Result<Vec<u64>> {
        let mut ids = Vec::new();
        for entry in fs::read_dir(&self.directory)? {
            let name = PathBuf::from(entry?.file_name());
            let stem = name.file_stem().and_then(|stem| stem.to_str());
            let id = stem.and_then(|stem| stem.parse().ok());
            ids.extend(id.filter(|id| name == file_name(*id, extension)));
        }
        Ok(ids)
    }

    fn text_path(&self, id: u64) -> PathBuf {
        self.directory.join(file_name(id, TEXT_EXTENSION))
    }
}

fn file_name(id: u64, extension: &str) -> PathBuf {
    format!("{id}.{extension}").into()
}

// --- Files ---------------------------------------------------------------------------------------

/// Makes the new names survive a power cut. Windows does it on its own, and cannot open folders.
fn sync_directory(directory: &Path) {
    #[cfg(unix)]
    let _ = File::open(directory).and_then(|directory| directory.sync_all());
    #[cfg(not(unix))]
    let _ = directory;
}

// --- Index ---------------------------------------------------------------------------------------
//
// shortcut: reads and writes only the TOML that Amate itself writes; switch to a TOML crate, with
// the same file, when the settings bring one.

#[derive(Default)]
struct Index {
    /// Each tab with the id of its text.
    tabs: Vec<(SessionTab, Option<u64>)>,
    active: usize,
    window_position: Option<(i32, i32)>,
    window_size: Option<(u32, u32)>,
    window_maximized: bool,
}

impl Index {
    fn read_field(&mut self, key: &str, value: &str) {
        match key {
            "active" => self.active = value.parse().unwrap_or(0),
            "window_position" => self.window_position = read_pair(value),
            "window_size" => self.window_size = read_pair(value),
            "window_maximized" => self.window_maximized = value == "true",
            _ => {}
        }
    }

    fn window(&self) -> Option<Placement> {
        Some(Placement {
            position: self.window_position,
            size: self.window_size?,
            maximized: self.window_maximized,
        })
    }
}

fn render_index(session: &Session) -> String {
    let mut index = format!(
        "schema_version = {SCHEMA_VERSION}\nactive = {}\n",
        session.active
    );
    if let Some(window) = &session.window {
        if let Some((x, y)) = window.position {
            put(&mut index, "window_position", format_args!("[{x}, {y}]"));
        }
        let (width, height) = window.size;
        put(
            &mut index,
            "window_size",
            format_args!("[{width}, {height}]"),
        );
        put(&mut index, "window_maximized", window.maximized);
    }
    for tab in &session.tabs {
        index.push_str("\n[[tab]]\n");
        // shortcut: a path that is not valid Unicode is forgotten. Its unsaved text is not.
        let path = tab.path.as_deref().and_then(Path::to_str);
        if let Some(path) = path {
            put(&mut index, "path", quote(path));
        }
        put(&mut index, "untitled", tab.untitled);
        if let Some(encoding) = tab.encoding {
            put(&mut index, "encoding", quote(encoding.name()));
        }
        if let Some(stamp) = tab.stamp {
            put(&mut index, "disk_len", stamp.len);
            let since_epoch = stamp
                .modified
                .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok());
            if let Some(since_epoch) = since_epoch {
                put(&mut index, "disk_modified_ns", since_epoch.as_nanos());
            }
        }
        put(&mut index, "line", tab.line);
        put(&mut index, "column", tab.column);
        if let Some(unsaved) = &tab.unsaved {
            put(&mut index, "backup", unsaved.id);
        }
    }
    index
}

fn put(index: &mut String, key: &str, value: impl fmt::Display) {
    // Writing to a String cannot fail.
    let _ = writeln!(index, "{key} = {value}");
}

fn quote(text: &str) -> String {
    let mut quoted = String::from('"');
    for character in text.chars() {
        match character {
            '"' | '\\' => quoted.extend(['\\', character]),
            _ if character.is_control() => {
                let _ = write!(quoted, "\\u{:04X}", u32::from(character));
            }
            _ => quoted.push(character),
        }
    }
    quoted.push('"');
    quoted
}

/// Understands as much as it can: the texts of whatever it cannot place come back anyway.
fn parse_index(source: &str) -> Result<Index, SessionError> {
    let mut index = Index::default();
    let mut lines = source.lines();
    let version = lines
        .next()
        .and_then(|line| line.strip_prefix("schema_version = "))
        .and_then(|version| version.parse::<i64>().ok());
    match version {
        Some(SCHEMA_VERSION) => {}
        Some(newer) if newer > SCHEMA_VERSION => return Err(SessionError::Newer),
        _ => return Ok(index),
    }
    for line in lines {
        if line == "[[tab]]" {
            let tab = SessionTab {
                line: 1,
                column: 1,
                ..SessionTab::default()
            };
            index.tabs.push((tab, None));
        } else if let Some((key, value)) = line.split_once(" = ") {
            match index.tabs.last_mut() {
                Some((tab, backup)) => read_field(tab, backup, key, value),
                None => index.read_field(key, value),
            }
        }
    }
    Ok(index)
}

fn read_pair<T: FromStr>(value: &str) -> Option<(T, T)> {
    let (first, second) = value
        .strip_prefix('[')?
        .strip_suffix(']')?
        .split_once(", ")?;
    Some((first.parse().ok()?, second.parse().ok()?))
}

fn read_field(tab: &mut SessionTab, backup: &mut Option<u64>, key: &str, value: &str) {
    match key {
        "path" => tab.path = unquote(value).map(PathBuf::from),
        "untitled" => tab.untitled = value.parse().unwrap_or(0),
        "encoding" => tab.encoding = unquote(value).and_then(|name| Encoding::from_name(&name)),
        "disk_len" => {
            tab.stamp = value.parse().ok().map(|len| DiskStamp {
                modified: None,
                len,
            });
        }
        "disk_modified_ns" => {
            if let (Some(stamp), Ok(nanoseconds)) = (&mut tab.stamp, value.parse()) {
                stamp.modified =
                    SystemTime::UNIX_EPOCH.checked_add(Duration::from_nanos(nanoseconds));
            }
        }
        "line" => tab.line = value.parse().unwrap_or(1).max(1),
        "column" => tab.column = value.parse().unwrap_or(1).max(1),
        "backup" => *backup = value.parse().ok(),
        _ => {}
    }
}

fn unquote(value: &str) -> Option<String> {
    let mut characters = value.strip_prefix('"')?.strip_suffix('"')?.chars();
    let mut text = String::new();
    while let Some(character) = characters.next() {
        if character != '\\' {
            text.push(character);
            continue;
        }
        match characters.next()? {
            'u' => {
                let digits: String = characters.by_ref().take(4).collect();
                text.push(char::from_u32(u32::from_str_radix(&digits, 16).ok()?)?);
            }
            escaped => text.push(escaped),
        }
    }
    Some(text)
}
