use std::fmt;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use amate_core::document::Document;
use amate_core::encoding::{DecodeError, Encoding, decode, decode_as};

use crate::DiskStamp;

const READ_CHUNK_BYTES: usize = 1024 * 1024;
/// Files of several GB are out of scope (Q11); refusing one beats running out of memory.
const MAX_FILE_BYTES: u64 = 1024 * 1024 * 1024;

pub struct LoadedFile {
    pub document: Document,
    pub stamp: DiskStamp,
}

#[derive(Debug)]
pub enum LoadError {
    Io(io::Error),
    /// A directory, a device or a pipe.
    NotAFile,
    TooLarge,
    Decode(DecodeError),
}

impl fmt::Display for LoadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => error.fmt(formatter),
            Self::NotAFile => formatter.write_str("not a regular file"),
            Self::TooLarge => write!(formatter, "larger than {MAX_FILE_BYTES} bytes"),
            Self::Decode(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for LoadError {}

impl From<io::Error> for LoadError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Reads a whole file. Without `encoding`, detects it. `on_progress` goes from 0.0 to 1.0.
pub fn load(
    path: &Path,
    encoding: Option<Encoding>,
    mut on_progress: impl FnMut(f32),
) -> Result<LoadedFile, LoadError> {
    // Checked before opening: opening a pipe would block, and opening a directory fails obscurely.
    if !std::fs::metadata(path)?.is_file() {
        return Err(LoadError::NotAFile);
    }
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    if metadata.len() > MAX_FILE_BYTES {
        return Err(LoadError::TooLarge);
    }
    let bytes = read_all(file, metadata.len(), &mut on_progress)?;
    let (text, encoding) = match encoding {
        Some(encoding) => decode_as(&bytes, encoding).map_err(LoadError::Decode)?,
        None => decode(&bytes),
    };
    on_progress(1.0);
    Ok(LoadedFile {
        document: Document::new(&text, encoding),
        // Taken before reading: a write during the read shows up as a change, never as unnoticed.
        stamp: DiskStamp::of(&metadata),
    })
}

fn read_all(
    file: File,
    expected_len: u64,
    on_progress: &mut impl FnMut(f32),
) -> Result<Vec<u8>, LoadError> {
    let mut bytes = Vec::with_capacity(usize::try_from(expected_len).unwrap_or(0));
    // One byte past the limit is enough to notice a file that keeps growing.
    let mut file = file.take(MAX_FILE_BYTES + 1);
    loop {
        let read = file
            .by_ref()
            .take(READ_CHUNK_BYTES as u64)
            .read_to_end(&mut bytes)?;
        if read == 0 {
            break;
        }
        on_progress((bytes.len() as f32 / expected_len.max(1) as f32).min(1.0));
    }
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(LoadError::TooLarge);
    }
    Ok(bytes)
}
