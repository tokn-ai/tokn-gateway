use serde::Serialize;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use crate::days::{identify_day_file, DayFileKind};
use crate::{DbPaths, Result};

/// Current file lengths in bytes. Live databases include their SQLite WAL.
/// An archive counts at its compressed size, even while a live copy exists.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct StorageSummary {
  pub usage_bytes: u64,
  pub sessions_bytes: u64,
  pub request_bytes: u64,
  pub archive_bytes: u64,
  pub days: Vec<RequestDayStorage>,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct RequestDayStorage {
  pub day: String,
  pub request_bytes: u64,
  pub archive_bytes: u64,
}

/// Measure published data files without opening SQLite or unpacking archives.
/// Skip transient SQLite shared memory, locks, staging files and symlinks.
pub fn storage_summary(paths: &DbPaths) -> Result<StorageSummary> {
  let mut summary = StorageSummary {
    usage_bytes: database_bytes(&paths.usage_db)?,
    sessions_bytes: database_bytes(&paths.sessions_db)?,
    ..StorageSummary::default()
  };
  let entries = match fs::read_dir(&paths.requests_dir) {
    Ok(entries) => entries,
    Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(summary),
    Err(error) => return Err(error.into()),
  };
  let mut days = BTreeMap::new();
  for entry in entries {
    let path = entry?.path();
    let Some((day, kind)) = identify_day_file(&path) else {
      continue;
    };
    let Some(bytes) = regular_file_bytes(&path)? else {
      continue;
    };
    let storage = days.entry(day.to_owned()).or_insert_with(|| RequestDayStorage {
      day: day.to_owned(),
      ..RequestDayStorage::default()
    });
    match kind {
      DayFileKind::Live => {
        let bytes = bytes + wal_bytes(&path)?;
        storage.request_bytes += bytes;
        summary.request_bytes += bytes;
      }
      DayFileKind::Archive => {
        storage.archive_bytes += bytes;
        summary.archive_bytes += bytes;
      }
    }
  }
  summary.days = days.into_values().rev().collect();
  Ok(summary)
}

fn regular_file_bytes(path: &Path) -> io::Result<Option<u64>> {
  match fs::symlink_metadata(path) {
    Ok(metadata) => Ok(metadata.is_file().then_some(metadata.len())),
    // A WAL can disappear between reading the directory and measuring it.
    Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
    Err(error) => Err(error),
  }
}

fn wal_bytes(path: &Path) -> io::Result<u64> {
  let mut wal = path.as_os_str().to_owned();
  wal.push("-wal");
  Ok(regular_file_bytes(Path::new(&wal))?.unwrap_or(0))
}

fn database_bytes(path: &Path) -> io::Result<u64> {
  match regular_file_bytes(path)? {
    Some(bytes) => Ok(bytes + wal_bytes(path)?),
    None => Ok(0),
  }
}
