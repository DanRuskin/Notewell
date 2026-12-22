//! `DiskSearchFiles`: the disk for a search across a folder on its own thread
//! (`notewell_core::folder_search`, `Platform::search_files`).
//!
//! It differs from `NativePlatform` where a walk of a whole tree needs it to:
//!
//! - a listing takes each entry's kind from the folder itself (`DirEntry::file_type`), with a
//!   look at the file system only for a link, to tell a link to a folder (a junction too), which
//!   the search counts but does not follow, from one to a file. A link leading nowhere is listed as a
//!   file, so the search counts it as unreadable;
//! - a read looks at a file's length and first bytes before the rest, so a large or binary file
//!   costs one small read, and it refuses anything but a regular file. On Unix that is checked
//!   before the open as well, which on a FIFO would wait for a writer.

use std::fs::{File, FileType};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use notewell_core::folder_search::{
    looks_binary, EntryKind, FileRead, SearchEntry, SearchFiles, BINARY_HEAD,
};
use notewell_core::platform::not_a_regular_file;

use crate::platform::canonical_path;

/// The disk (see the module header).
pub struct DiskSearchFiles;

impl SearchFiles for DiskSearchFiles {
    fn list_dir(&self, path: &Path) -> io::Result<Vec<SearchEntry>> {
        let mut entries = Vec::new();
        for entry in std::fs::read_dir(path)? {
            let entry = entry?;
            entries.push(SearchEntry {
                name: entry.file_name().to_string_lossy().into_owned(),
                kind: kind_of(entry.file_type()?, &entry.path()),
            });
        }
        Ok(entries)
    }

    fn read_file(&self, path: &Path, cap: u64) -> io::Result<FileRead> {
        if cfg!(unix) && !std::fs::metadata(path)?.is_file() {
            return Err(not_a_regular_file(path));
        }
        let mut file = File::open(path)?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(not_a_regular_file(path));
        }
        if meta.len() > cap {
            return Ok(FileRead::TooLarge);
        }
        // One byte more than the file has, so the read that finds its end needs no more room.
        let mut bytes = Vec::with_capacity(meta.len() as usize + 1);
        (&mut file)
            .take(BINARY_HEAD as u64)
            .read_to_end(&mut bytes)?;
        if looks_binary(&bytes) {
            return Ok(FileRead::Binary);
        }
        // The file can have grown since its length was looked at.
        let rest = cap.saturating_add(1).saturating_sub(bytes.len() as u64);
        file.take(rest).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > cap {
            return Ok(FileRead::TooLarge);
        }
        Ok(FileRead::Bytes(bytes))
    }

    fn canonical_path(&self, path: &Path) -> PathBuf {
        canonical_path(path)
    }
}

fn kind_of(file_type: FileType, path: &Path) -> EntryKind {
    if file_type.is_symlink() {
        return match std::fs::metadata(path) {
            Ok(meta) if meta.is_dir() => EntryKind::LinkedFolder,
            Ok(meta) if !meta.is_file() => EntryKind::Other,
            _ => EntryKind::LinkedFile,
        };
    }
    if file_type.is_dir() {
        EntryKind::Folder
    } else if file_type.is_file() {
        EntryKind::File
    } else {
        EntryKind::Other
    }
}

#[cfg(test)]
mod tests;
