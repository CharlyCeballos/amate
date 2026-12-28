//! Keeps the session on disk while the user works, so that nothing depends on saving (ADR 0005).

use std::path::PathBuf;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use std::{env, io, mem};

use amate_io::session::{Session, SessionStore};
use eframe::egui;

/// The same as Notepad++: the most work that a crash can cost.
const BACKUP_INTERVAL: Duration = Duration::from_secs(7);

/// Where the session lives, apart from the settings: it can be large and belongs to one computer.
pub fn default_directory() -> Option<PathBuf> {
    let absolute = |name| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    if cfg!(windows) {
        Some(absolute("LOCALAPPDATA")?.join("Amate").join("session"))
    } else if cfg!(target_os = "macos") {
        Some(env::home_dir()?.join("Library/Application Support/Amate/session"))
    } else {
        let state =
            absolute("XDG_STATE_HOME").or_else(|| Some(env::home_dir()?.join(".local/state")));
        Some(state?.join("amate/session"))
    }
}

/// Saves the session in the background, and one last time when closing.
pub struct Keeper {
    writer: Writer,
    /// Fingerprint of the last session saved, or being saved.
    kept: Option<u64>,
    due: Instant,
    pub interval: Duration,
}

enum Writer {
    Idle(SessionStore),
    Busy(JoinHandle<(SessionStore, io::Result<()>)>),
    /// The thread died and took the store with it.
    Lost,
}

impl Keeper {
    pub fn new(store: SessionStore) -> Self {
        Self {
            writer: Writer::Idle(store),
            kept: None,
            due: Instant::now() + BACKUP_INTERVAL,
            interval: BACKUP_INTERVAL,
        }
    }

    /// Call it on every frame: it does nothing unless something changed and it is time.
    /// `fingerprint` tells one session from another without building it. Returns the result of a
    /// save that just ended.
    pub fn tick(
        &mut self,
        context: &egui::Context,
        fingerprint: u64,
        session: impl FnOnce() -> Session,
    ) -> Option<io::Result<()>> {
        let result = match &self.writer {
            Writer::Busy(thread) if thread.is_finished() => Some(self.wait()),
            _ => None,
        };
        if self.kept == Some(fingerprint) {
            return result;
        }
        let now = Instant::now();
        if now < self.due {
            context.request_repaint_after(self.due - now);
            return result;
        }
        match mem::replace(&mut self.writer, Writer::Lost) {
            Writer::Idle(mut store) => {
                let (session, context) = (session(), context.clone());
                self.writer = Writer::Busy(std::thread::spawn(move || {
                    let result = store.save(&session);
                    context.request_repaint();
                    (store, result)
                }));
                self.kept = Some(fingerprint);
                self.due = now + self.interval;
            }
            // A busy thread asks for a frame when it ends.
            writer => self.writer = writer,
        }
        result
    }

    /// Saves now and waits until it is on disk.
    pub fn finish(&mut self, fingerprint: u64, session: &Session) -> io::Result<()> {
        // This save replaces the one that was running, whatever its result.
        let _ = self.wait();
        let Writer::Idle(store) = &mut self.writer else {
            return Err(lost());
        };
        store.save(session)?;
        self.kept = Some(fingerprint);
        Ok(())
    }

    fn wait(&mut self) -> io::Result<()> {
        let thread = match mem::replace(&mut self.writer, Writer::Lost) {
            Writer::Busy(thread) => thread,
            writer => {
                self.writer = writer;
                return Ok(());
            }
        };
        let (store, result) = thread.join().map_err(|_| lost())?;
        self.writer = Writer::Idle(store);
        if result.is_err() {
            self.kept = None;
        }
        result
    }

    #[cfg(test)]
    pub fn save_now(&mut self) {
        self.due = Instant::now();
    }

    #[cfg(test)]
    pub fn is_up_to_date(&self, fingerprint: u64) -> bool {
        matches!(self.writer, Writer::Idle(_)) && self.kept == Some(fingerprint)
    }
}

fn lost() -> io::Error {
    io::Error::other("the thread that saves the session stopped")
}
