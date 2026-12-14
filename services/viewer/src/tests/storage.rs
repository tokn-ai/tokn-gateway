use std::fs;
use std::path::Path;

use crate::{storage_summary, DbPaths, RequestDayStorage, StorageSummary};

fn paths(root: &Path) -> DbPaths {
  DbPaths {
    usage_db: root.join("usage.sqlite"),
    sessions_db: root.join("sessions.db"),
    requests_dir: root.join("requests"),
  }
}

#[test]
fn storage_counts_live_files_and_all_published_archives_by_day_without_decoding() {
  let dir = tempfile::tempdir().unwrap();
  let paths = paths(dir.path());
  fs::write(&paths.usage_db, [0; 12]).unwrap();
  fs::write(dir.path().join("usage.sqlite-wal"), [0; 5]).unwrap();
  fs::write(&paths.sessions_db, [0; 3]).unwrap();
  fs::write(dir.path().join("sessions.db-shm"), [0; 1024]).unwrap();
  let requests = &paths.requests_dir;
  fs::create_dir(requests).unwrap();
  for (file, bytes) in [
    ("2026-03-01.db", 40),
    ("2026-03-01.db-wal", 3),
    ("2026-03-01.db-shm", 99),
    ("2026-03-01.db.zstd", 7),
    ("2026-03-01.pack.zst", 9),
    ("2026-02-28.db.xz", 11),
    ("2026-02-28.db-wal", 99),
    ("2026-02-29.db", 99),
    ("2026-03-02.db.bak", 99),
    ("other.db", 99),
    ("2026-03-01.pack.zst.tmp", 99),
  ] {
    fs::write(requests.join(file), vec![0; bytes]).unwrap();
  }
  fs::create_dir(requests.join("2026-03-05.db")).unwrap();
  #[cfg(unix)]
  std::os::unix::fs::symlink(&paths.usage_db, requests.join("2026-03-04.db")).unwrap();
  #[cfg(feature = "lzma")]
  fs::write(requests.join("2026-02-28.pack.xz"), [0; 5]).unwrap();
  let older = if cfg!(feature = "lzma") { 16 } else { 11 };
  let summary = storage_summary(&paths).unwrap();
  assert_eq!(summary.usage_bytes, 17);
  assert_eq!(summary.sessions_bytes, 3);
  assert_eq!(summary.request_bytes, 43);
  assert_eq!(summary.archive_bytes, 16 + older);
  assert_eq!(
    summary.days,
    [
      RequestDayStorage {
        day: "2026-03-01".to_owned(),
        request_bytes: 43,
        archive_bytes: 16,
      },
      RequestDayStorage {
        day: "2026-02-28".to_owned(),
        request_bytes: 0,
        archive_bytes: older,
      },
    ]
  );
}

#[test]
fn missing_storage_is_empty_without_creating_paths_and_unreadable_directories_fail() {
  let dir = tempfile::tempdir().unwrap();
  let paths = paths(dir.path());
  assert_eq!(storage_summary(&paths).unwrap(), StorageSummary::default());
  assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
  fs::write(&paths.requests_dir, []).unwrap();
  assert!(storage_summary(&paths).is_err());
}
