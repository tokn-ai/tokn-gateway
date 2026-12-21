use rusqlite::Connection;
use std::cell::RefCell;
use std::fs::File;
use std::io::BufReader;
use std::ops::Deref;
use std::path::Path;
use std::time::Duration;

use crate::days::DayFile;
use crate::Result;
use tokn_persistence::indexed_archive::{IndexedArchiveFormat, IndexedArchiveReader};
use tokn_persistence::request_archive::indexed::IndexedPackReader;
use tokn_persistence::request_files::{begin_read, ArchiveFormat, StableFile};
use tokn_persistence::BodyReadCache;

const READ_BUSY_TIMEOUT: Duration = Duration::from_millis(2_500);

type CompressedArchive = IndexedPackReader<IndexedArchiveReader<BufReader<File>>>;

pub(super) fn open_readonly(path: &Path) -> Result<Option<Connection>> {
  if !path.try_exists()? {
    return Ok(None);
  }
  Ok(Some(tokn_persistence::open_readonly(path, READ_BUSY_TIMEOUT)?))
}

pub(super) struct DayConnection {
  storage: DayStorage,
  body_cache: Option<RefCell<BodyReadCache>>,
}

enum DayStorage {
  Sqlite {
    // Drop the connection before removing its private snapshot on Windows.
    conn: Connection,
    has_body_store: bool,
    _snapshot: Option<tempfile::TempDir>,
  },
  Indexed(Box<CompressedArchive>),
}

impl DayConnection {
  fn new(storage: DayStorage) -> Self {
    Self {
      storage,
      body_cache: None,
    }
  }

  pub(super) fn is_live(&self) -> bool {
    matches!(&self.storage, DayStorage::Sqlite { _snapshot: None, .. })
  }

  /// Each capture's SELECT pins its own snapshot through body reconstruction.
  /// Release the day-wide read lock so a long scan lets the writer commit.
  pub(super) fn prepare_body_scan(&mut self) -> Result<()> {
    if self.is_live() {
      self.execute_batch("ROLLBACK")?;
    }
    self.body_cache = Some(RefCell::default());
    Ok(())
  }

  fn sqlite(conn: Connection, snapshot: Option<tempfile::TempDir>) -> Result<Self> {
    begin_read(&conn)?;
    let has_body_store = tokn_persistence::requests::bodies::has_body_store(&conn)?;
    Ok(Self::new(DayStorage::Sqlite {
      conn,
      has_body_store,
      _snapshot: snapshot,
    }))
  }

  pub(super) fn read_body(&self, request_id: &str, slot: u8) -> Result<Option<(Vec<u8>, u8)>> {
    let cache = self.body_cache.as_ref().map(RefCell::borrow_mut);
    match &self.storage {
      DayStorage::Indexed(reader) => Ok(match cache {
        Some(mut cache) => reader.read_body_cached(request_id, slot, &mut cache)?,
        None => reader.read_body(request_id, slot)?,
      }),
      DayStorage::Sqlite {
        conn,
        has_body_store: true,
        ..
      } => Ok(match cache {
        Some(mut cache) => tokn_persistence::requests::bodies::read_cached(conn, request_id, slot, &mut cache)?,
        None => tokn_persistence::requests::bodies::read(conn, request_id, slot)?,
      }),
      DayStorage::Sqlite { .. } => Ok(None),
    }
  }
}

impl Deref for DayConnection {
  type Target = Connection;
  fn deref(&self) -> &Connection {
    match &self.storage {
      DayStorage::Sqlite { conn, .. } => conn,
      DayStorage::Indexed(reader) => reader.connection(),
    }
  }
}

impl DayFile {
  pub(super) fn open(&self) -> Result<Option<DayConnection>> {
    self.open_with_timeout(READ_BUSY_TIMEOUT)
  }

  pub(super) fn open_with_timeout(&self, timeout: Duration) -> Result<Option<DayConnection>> {
    let mut error = match self.open_raw(timeout) {
      Ok(Some(conn)) => return Ok(Some(conn)),
      Ok(None) => None,
      Err(error) => {
        let busy = matches!(&error, crate::Error::Sqlite { source } if matches!(
          source.sqlite_error_code(), Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
        ));
        if !busy && regular_file(&self.path)? {
          return Err(error);
        }
        Some(error)
      }
    };
    // The writer publishes an archive before pruning its raw database. Recheck
    // its actual filenames here even if enumeration saw only the raw file.
    for &format in IndexedArchiveFormat::ALL {
      let path = format.path(&self.path);
      if !regular_file(&path)? {
        continue;
      }
      match open_indexed_archive(&path, format, timeout) {
        Ok(conn) => return Ok(Some(conn)),
        Err(err) => {
          error.get_or_insert(err);
        }
      }
    }
    for format in [ArchiveFormat::Zstd, ArchiveFormat::Xz] {
      let path = self.path.with_extension(format.extension());
      if !regular_file(&path)? {
        continue;
      }
      match open_archive(&path, format, timeout) {
        Ok(conn) => return Ok(Some(conn)),
        Err(err) => {
          error.get_or_insert(err);
        }
      }
    }
    match error {
      Some(err) => Err(err),
      None => Ok(None),
    }
  }

  pub(super) fn open_raw(&self, timeout: Duration) -> Result<Option<DayConnection>> {
    if !regular_file(&self.path)? {
      return Ok(None);
    }
    let conn = tokn_persistence::open_readonly(&self.path, timeout)?;
    Ok(Some(DayConnection::sqlite(conn, None)?))
  }
}

fn regular_file(path: &Path) -> std::io::Result<bool> {
  match path.symlink_metadata() {
    Ok(metadata) => Ok(metadata.is_file()),
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
    Err(error) => Err(error),
  }
}

fn open_indexed_archive(path: &Path, format: IndexedArchiveFormat, timeout: Duration) -> Result<DayConnection> {
  let file = StableFile::open(path)?;
  let input = format.open(BufReader::new(file.file().try_clone()?))?;
  let reader = IndexedPackReader::open(input, timeout)?;
  Ok(DayConnection::new(DayStorage::Indexed(Box::new(reader))))
}

fn open_archive(path: &Path, format: ArchiveFormat, timeout: Duration) -> Result<DayConnection> {
  let input = BufReader::new(File::open(path)?);
  let mut builder = tempfile::Builder::new();
  builder.prefix("tokn-viewer-");
  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt;
    builder.permissions(std::fs::Permissions::from_mode(0o700));
  }
  let directory = builder.tempdir()?;
  let db = directory.path().join("requests.db");
  format.restore(input, &db)?;
  let conn = tokn_persistence::open_readonly(&db, timeout)?;
  DayConnection::sqlite(conn, Some(directory))
}
