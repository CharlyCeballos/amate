//! Opens and saves files. The rule: a crash, a full disk or another program never costs the user
//! their text.

pub mod instance;
mod load;
mod private;
mod save;
pub mod session;

pub use load::{LoadError, LoadedFile, load};
pub use save::{Replace, SaveError, save};

use std::path::Path;
use std::time::SystemTime;
use std::{fs, io};

/// Identifies one version of a file on disk, to notice changes made by other programs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DiskStamp {
    modified: Option<SystemTime>,
    len: u64,
}

impl DiskStamp {
    fn of(metadata: &fs::Metadata) -> Self {
        Self {
            // Some file systems keep no modification time; the length still says something.
            modified: metadata.modified().ok(),
            len: metadata.len(),
        }
    }
}

/// The file's current stamp, or `None` if it no longer exists.
pub fn disk_stamp(path: &Path) -> io::Result<Option<DiskStamp>> {
    match fs::metadata(path) {
        Ok(metadata) => Ok(Some(DiskStamp::of(&metadata))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}
