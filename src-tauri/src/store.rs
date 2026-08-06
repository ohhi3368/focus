//! Session persistence.
//!
//! Local JSON today, cloud storage later. The `SessionStore` trait is the
//! seam: a `CloudStore` implementing it slots in without any caller changing,
//! and the record shape already carries the fields that migration would
//! otherwise force a schema bump to add.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionRecord {
    /// UUID rather than an index, so records from several devices can be
    /// merged without renumbering.
    pub id: String,
    /// What the user was working on. Added after the first records were
    /// written, so `default` is what keeps those older entries loadable —
    /// without it every pre-existing session would fail to deserialize and
    /// the whole history would read as empty.
    #[serde(default)]
    pub task: String,
    pub started_at: String,
    pub ended_at: String,
    pub focus_us: u64,
    pub paused_us: u64,
    pub pause_count: u32,
    /// Unused locally. Present so the first cloud sync is an incremental
    /// upload rather than a schema migration.
    pub synced: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Archive {
    pub schema_version: u32,
    /// Identifies this installation for later multi-device conflict handling.
    pub device_id: String,
    pub sessions: Vec<SessionRecord>,
}

impl Archive {
    fn empty() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            device_id: uuid::Uuid::new_v4().to_string(),
            sessions: Vec::new(),
        }
    }
}

pub trait SessionStore: Send + Sync {
    fn append(&self, rec: SessionRecord) -> Result<(), String>;
    fn list(&self) -> Result<Vec<SessionRecord>, String>;
}

pub struct JsonStore {
    path: PathBuf,
}

impl JsonStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    fn read(&self) -> Result<Archive, String> {
        if !self.path.exists() {
            return Ok(Archive::empty());
        }
        let raw = fs::read_to_string(&self.path).map_err(|e| e.to_string())?;
        if raw.trim().is_empty() {
            return Ok(Archive::empty());
        }
        serde_json::from_str(&raw).map_err(|e| e.to_string())
    }

    /// Write to a sibling temp file, flush, fsync, then rename over the target.
    ///
    /// A session can represent hours of someone's day. Losing it to a partial
    /// write because the process died mid-`write_all` is not acceptable, and
    /// rename is atomic on both NTFS and POSIX filesystems.
    fn write(&self, archive: &Archive) -> Result<(), String> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let json = serde_json::to_string_pretty(archive).map_err(|e| e.to_string())?;

        let tmp = tmp_path(&self.path);
        {
            let mut f = fs::File::create(&tmp).map_err(|e| e.to_string())?;
            f.write_all(json.as_bytes()).map_err(|e| e.to_string())?;
            f.sync_all().map_err(|e| e.to_string())?;
        }
        // std::fs::rename replaces an existing destination on Windows too.
        fs::rename(&tmp, &self.path).map_err(|e| e.to_string())
    }
}

fn tmp_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    path.with_file_name(name)
}

impl SessionStore for JsonStore {
    fn append(&self, rec: SessionRecord) -> Result<(), String> {
        let mut archive = self.read()?;
        archive.sessions.push(rec);
        self.write(&archive)
    }

    fn list(&self) -> Result<Vec<SessionRecord>, String> {
        Ok(self.read()?.sessions)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("focus-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir.join("sessions.json")
    }

    fn record(id: &str, focus_us: u64) -> SessionRecord {
        SessionRecord {
            id: id.to_string(),
            task: "수학 공부".into(),
            started_at: "2026-08-04T12:00:00.000Z".into(),
            ended_at: "2026-08-04T12:52:13.482Z".into(),
            focus_us,
            paused_us: 0,
            pause_count: 0,
            synced: false,
        }
    }

    #[test]
    fn missing_file_reads_as_empty() {
        let store = JsonStore::new(scratch("missing"));
        assert_eq!(store.list().unwrap(), vec![]);
    }

    #[test]
    fn append_then_list_round_trips() {
        let path = scratch("roundtrip");
        let store = JsonStore::new(&path);

        store.append(record("a", 1_000)).unwrap();
        store.append(record("b", 2_000)).unwrap();

        let got = store.list().unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].id, "a");
        assert_eq!(got[1].focus_us, 2_000);

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn device_id_is_stable_across_appends() {
        let path = scratch("device");
        let store = JsonStore::new(&path);

        store.append(record("a", 1)).unwrap();
        let first: Archive =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        store.append(record("b", 2)).unwrap();
        let second: Archive =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();

        assert_eq!(first.device_id, second.device_id);
        assert_eq!(second.schema_version, SCHEMA_VERSION);

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn empty_or_blank_file_does_not_wedge_the_app() {
        let path = scratch("blank");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "   \n").unwrap();

        let store = JsonStore::new(&path);
        assert_eq!(store.list().unwrap(), vec![]);
        store.append(record("a", 5)).unwrap();
        assert_eq!(store.list().unwrap().len(), 1);

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    /// Guards the four sessions that were already on disk when `task` was
    /// added. Losing them to a deserialization error would be silent — `list`
    /// would just start returning an empty history.
    #[test]
    fn records_written_before_task_existed_still_load() {
        let path = scratch("legacy");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            r#"{
              "schema_version": 1,
              "device_id": "bd80c05d-f328-4086-9acd-183278182b9e",
              "sessions": [{
                "id": "7f03944c-9a39-4ece-a581-f1efb7701610",
                "started_at": "2026-08-03T17:04:34.557Z",
                "ended_at": "2026-08-03T19:23:15.166Z",
                "focus_us": 7681524328,
                "paused_us": 639084373,
                "pause_count": 28,
                "synced": false
              }]
            }"#,
        )
        .unwrap();

        let store = JsonStore::new(&path);
        let got = store.list().expect("legacy archive must still parse");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].focus_us, 7_681_524_328);
        assert_eq!(got[0].task, "", "missing task reads as empty, not an error");

        // And appending alongside them must not disturb the old entry.
        store.append(record("new", 42)).unwrap();
        let got = store.list().unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].pause_count, 28);
        assert_eq!(got[1].task, "수학 공부");

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn no_temp_file_is_left_behind() {
        let path = scratch("tmp");
        let store = JsonStore::new(&path);
        store.append(record("a", 1)).unwrap();
        assert!(!tmp_path(&path).exists());

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
}
