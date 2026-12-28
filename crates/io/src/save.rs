use std::fmt;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use crate::{DiskStamp, disk_stamp};

/// What a save may overwrite. Anything else on disk means another program wrote there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Replace {
    /// The user already agreed to overwrite.
    Any,
    /// Only the version that was opened.
    Version(DiskStamp),
    /// The file is not supposed to exist.
    Nothing,
}

impl Replace {
    fn allows(self, found: DiskStamp) -> bool {
        match self {
            Self::Any => true,
            Self::Version(opened) => opened == found,
            Self::Nothing => false,
        }
    }
}

#[derive(Debug)]
pub enum SaveError {
    Io(io::Error),
    ReadOnly,
    /// Another program wrote the file since it was opened.
    ChangedOnDisk,
    /// The file may be half written; `copy` holds the complete new text.
    Interrupted {
        source: io::Error,
        copy: PathBuf,
    },
}

impl fmt::Display for SaveError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => error.fmt(formatter),
            Self::ReadOnly => formatter.write_str("the file is read-only"),
            Self::ChangedOnDisk => formatter.write_str("another program changed the file"),
            Self::Interrupted { source, copy } => {
                write!(
                    formatter,
                    "{source}; the text is safe in {}",
                    copy.display()
                )
            }
        }
    }
}

impl std::error::Error for SaveError {}

impl From<io::Error> for SaveError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Writes `bytes` to `path`, creating the file if it does not exist.
pub fn save(path: &Path, bytes: &[u8], replace: Replace) -> Result<DiskStamp, SaveError> {
    // Follow symbolic links, so the link survives and its target gets the text.
    let target = match fs::canonicalize(path) {
        Ok(target) => target,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            write_new(path, bytes)?;
            return current_stamp(path);
        }
        Err(error) => return Err(error.into()),
    };
    let metadata = fs::metadata(&target)?;
    if metadata.permissions().readonly() {
        return Err(SaveError::ReadOnly);
    }
    if !replace.allows(DiskStamp::of(&metadata)) {
        return Err(SaveError::ChangedOnDisk);
    }
    overwrite(&target, bytes, &metadata)?;
    current_stamp(&target)
}

fn current_stamp(path: &Path) -> Result<DiskStamp, SaveError> {
    disk_stamp(path)?.ok_or_else(|| io::Error::from(io::ErrorKind::NotFound).into())
}

fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let file = OpenOptions::new().write(true).create_new(true).open(path)?;
    write_and_sync(file, [bytes]).inspect_err(|_| {
        // Nothing existed before, so a partial file is only litter; the write error matters more.
        let _ = fs::remove_file(path);
    })
}

/// Writes a complete copy first, then either swaps it in or copies it over the original.
fn overwrite(target: &Path, bytes: &[u8], metadata: &Metadata) -> Result<(), SaveError> {
    // Fails here, before touching anything, if this user may not write the file.
    let original = OpenOptions::new().write(true).open(target)?;
    let sibling = target
        .parent()
        .map(|directory| write_copy(directory, bytes));
    let (copy, is_sibling) = match sibling {
        Some(Ok(copy)) => (copy, true),
        // The folder can be closed to new files even though the file itself is writable.
        Some(Err(error)) if error.kind() != io::ErrorKind::PermissionDenied => {
            return Err(error.into());
        }
        _ => (write_copy(&std::env::temp_dir(), bytes)?, false),
    };
    if is_sibling && can_swap(&copy, metadata) && swap(&copy, target, metadata).is_ok() {
        return Ok(());
    }
    match write_in_place(original, bytes) {
        Ok(()) => {
            // The file is safe; a copy that cannot be removed is not worth an error.
            let _ = fs::remove_file(&copy);
            Ok(())
        }
        Err(source) => Err(SaveError::Interrupted { source, copy }),
    }
}

fn write_copy(directory: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let unique = NEXT.fetch_add(1, Ordering::Relaxed);
    let copy = directory.join(format!(".amate-{}-{unique}.tmp", std::process::id()));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        // The original may be private; its copy must never be more open than that.
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    write_and_sync(options.open(&copy)?, [bytes]).inspect_err(|_| {
        let _ = fs::remove_file(&copy);
    })?;
    Ok(copy)
}

pub(crate) fn write_and_sync<'a>(
    file: File,
    chunks: impl IntoIterator<Item = &'a [u8]>,
) -> io::Result<()> {
    let mut writer = BufWriter::new(file);
    for chunk in chunks {
        writer.write_all(chunk)?;
    }
    writer.into_inner()?.sync_all()
}

/// Keeps the file's identity: hard links, access lists, alternate streams and owner.
fn write_in_place(mut original: File, bytes: &[u8]) -> io::Result<()> {
    original.write_all(bytes)?;
    original.set_len(bytes.len() as u64)?;
    original.sync_all()
}

/// An atomic rename replaces the file's identity, so it is only for files where that shows
/// nowhere: a single name, and the same owner and group as the copy.
#[cfg(unix)]
fn can_swap(copy: &Path, metadata: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    metadata.nlink() == 1
        && fs::metadata(copy)
            .is_ok_and(|copy| copy.uid() == metadata.uid() && copy.gid() == metadata.gid())
}

/// On Windows a rename drops the access list and the alternate streams. `ReplaceFileW` keeps them
/// but needs `unsafe`, which the workspace forbids.
#[cfg(not(unix))]
fn can_swap(_copy: &Path, _metadata: &Metadata) -> bool {
    false
}

fn swap(copy: &Path, target: &Path, metadata: &Metadata) -> io::Result<()> {
    fs::set_permissions(copy, metadata.permissions())?;
    fs::rename(copy, target)?;
    #[cfg(unix)]
    if let Some(directory) = target.parent() {
        // The rename already happened; syncing the folder only makes it survive a power cut.
        let _ = File::open(directory).and_then(|directory| directory.sync_all());
    }
    Ok(())
}
