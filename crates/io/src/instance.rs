//! One window per user (ADR 0006). The first process owns the directory; the ones that start later
//! leave it a note with what they were asked to open, and end.

use std::ffi::OsString;
use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use crate::private::{create_directory, create_file, replace_file};

const LOCK_NAME: &str = "lock";
const REQUEST_EXTENSION: &str = "open";
/// How often the owner looks for requests, and a process that waits looks for the answer.
const OWNER_INTERVAL: Duration = Duration::from_millis(200);
const WAIT_INTERVAL: Duration = Duration::from_millis(50);
/// No path nor argument can have it, on any system.
const SEPARATOR: char = '\0';

/// How a process was started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    /// Where the relative paths in the arguments start.
    pub directory: PathBuf,
    pub arguments: Vec<OsString>,
}

#[derive(Debug)]
pub enum Claim {
    Owner(Instance),
    /// The owner took care of the request.
    Delivered,
    /// Another process is the owner, and it cannot be told anything.
    Undelivered(io::Error),
}

/// The right to have a window and to use the directory of the session.
#[derive(Debug)]
pub struct Instance {
    directory: PathBuf,
    /// Set by the thread that looks for requests.
    has_requests: Arc<AtomicBool>,
    /// The system releases the lock when the file closes, also if the process dies.
    lock: Arc<File>,
}

impl Instance {
    /// Takes the directory, creating it if needed. If another process has it, waits until that one
    /// attends the request or ends, whichever comes first: so the request is never lost.
    /// Fails only if there is no way to know whether there is an owner.
    pub fn claim(directory: &Path, request: &Request) -> io::Result<Claim> {
        create_directory(directory)?;
        let lock = create_file(&directory.join(LOCK_NAME))?;
        let note = directory
            .join(format!("request-{}", std::process::id()))
            .with_extension(REQUEST_EXTENSION);
        if try_lock(&lock)? {
            return Ok(Claim::Owner(Self::new(directory, lock)));
        }
        if let Err(error) = replace_file(&note, [request.render().as_bytes()]) {
            return Ok(Claim::Undelivered(error));
        }
        // There was an owner, so an error from now on is no reason to open another window.
        while note.try_exists().unwrap_or(true) {
            if !try_lock(&lock).unwrap_or(false) {
                thread::sleep(WAIT_INTERVAL);
                continue;
            }
            return match fs::remove_file(&note) {
                // The owner attended it just before it ended.
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Claim::Delivered),
                // If it stays, it only opens the same file again.
                _ => Ok(Claim::Owner(Self::new(directory, lock))),
            };
        }
        Ok(Claim::Delivered)
    }

    fn new(directory: &Path, lock: File) -> Self {
        Self {
            directory: directory.to_owned(),
            has_requests: Arc::default(),
            lock: Arc::new(lock),
        }
    }

    pub(crate) fn directory(&self) -> &Path {
        &self.directory
    }

    /// Keeps the directory taken for as long as somebody writes in it.
    pub(crate) fn lock(&self) -> Arc<File> {
        Arc::clone(&self.lock)
    }

    /// Calls `wake` from another thread while there are requests to take.
    ///
    /// shortcut: looks at the directory a few times per second, because the standard library has no
    /// stable local sockets on Windows; use them when it does.
    pub fn watch(&self, wake: impl Fn() + Send + 'static) {
        let directory = self.directory.clone();
        let has_requests = Arc::downgrade(&self.has_requests);
        thread::spawn(move || {
            while let Some(has_requests) = has_requests.upgrade() {
                // A directory that cannot be read now is tried again soon.
                if pending(&directory).is_ok_and(|notes| !notes.is_empty()) {
                    has_requests.store(true, Ordering::Relaxed);
                    wake();
                }
                drop(has_requests);
                thread::sleep(OWNER_INTERVAL);
            }
        });
    }

    /// What `watch` found. Whoever calls it has to attend it: the process that asked ends now.
    pub fn take_requests(&self) -> Vec<Request> {
        if !self.has_requests.swap(false, Ordering::Relaxed) {
            return Vec::new();
        }
        let notes = pending(&self.directory).unwrap_or_default();
        notes.iter().filter_map(|note| take(note).ok()).collect()
    }
}

fn try_lock(lock: &File) -> io::Result<bool> {
    match lock.try_lock() {
        Ok(()) => Ok(true),
        Err(TryLockError::WouldBlock) => Ok(false),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

fn pending(directory: &Path) -> io::Result<Vec<PathBuf>> {
    let mut notes = Vec::new();
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.extension().is_some_and(|it| it == REQUEST_EXTENSION) {
            notes.push(path);
        }
    }
    Ok(notes)
}

/// A note that cannot be removed is not attended yet, or it would be attended again and again.
fn take(note: &Path) -> io::Result<Request> {
    let bytes = fs::read(note)?;
    fs::remove_file(note)?;
    Ok(Request::parse(&String::from_utf8_lossy(&bytes)))
}

impl Request {
    /// shortcut: a path that is not valid Unicode arrives changed, and the window says that it does
    /// not exist; the standard library cannot rebuild it safely on every system.
    fn render(&self) -> String {
        let mut text = self.directory.to_string_lossy().into_owned();
        for argument in &self.arguments {
            text.push(SEPARATOR);
            text.push_str(&argument.to_string_lossy());
        }
        text
    }

    fn parse(text: &str) -> Self {
        let mut parts = text.split(SEPARATOR);
        Self {
            directory: parts.next().unwrap_or_default().into(),
            arguments: parts.map(OsString::from).collect(),
        }
    }
}
