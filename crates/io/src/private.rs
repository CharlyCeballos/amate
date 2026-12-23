//! Files that only their owner may read: unsaved text and the names of open files can be private.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::Path;

use crate::save::write_and_sync;

/// A file still being written; it gets its real name once it is complete.
pub const PARTIAL_EXTENSION: &str = "tmp";

pub fn create_directory(directory: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(directory)
}

/// An empty file, new or not.
pub fn create_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

/// The file has either its old content or the new one, never a part.
pub fn replace_file<'a>(path: &Path, chunks: impl IntoIterator<Item = &'a [u8]>) -> io::Result<()> {
    let partial = path.with_extension(PARTIAL_EXTENSION);
    write_and_sync(create_file(&partial)?, chunks)
        .and_then(|()| fs::rename(&partial, path))
        .inspect_err(|_| {
            // Only litter, and the next save writes over it; the first error matters more.
            let _ = fs::remove_file(&partial);
        })
}
