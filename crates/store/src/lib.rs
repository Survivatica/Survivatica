//! Everything Survivatica keeps about the user's work, in one folder (the
//! "data folder", `Survivatica/` by default):
//!
//! ```text
//! survivatica.db           SQLite: works, projects, readings, sessions, events
//! works/<id>/base.litematic       the schematic as it was opened
//! works/<id>/steps/000001.nbt     one history step each (gzip NBT diff)
//! works/<id>/thumb.png
//! projects/<id>/target.litematic  what the project builds (a copy)
//! projects/<id>/preview.png
//! ```
//!
//! Structured data lives in the database (queries, edits, totals across
//! projects, safe concurrent access by a future background tracker); large
//! blobs stay plain files next to it. Raw readings are never modified: what
//! the user corrects are the sessions derived from them.
//!
//! Nothing here leaves the computer.

mod projects;
mod stats;
mod works;

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, params};

pub use projects::{Link, NewReading, Project, Reading, Session, SessionSource, Status};
pub use stats::GlobalStats;
pub use works::{StepInfo, StepSummary, WorkInfo};

pub const DB_FILE: &str = "survivatica.db";

/// Readings further apart than this start a new play session.
pub const SESSION_GAP_MS: i64 = 20 * 60 * 1000;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("database: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Other(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Milliseconds since the Unix epoch.
pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// A new random identifier (works, projects).
pub fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

pub struct Store {
    conn: Connection,
    root: PathBuf,
}

/// Schema changes, applied in order; `PRAGMA user_version` counts those done.
const MIGRATIONS: &[&str] = &[
    r"
CREATE TABLE works (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    source_path TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    saved_at    INTEGER NOT NULL,
    head        INTEGER NOT NULL,
    base_blocks INTEGER NOT NULL,
    blocks      INTEGER NOT NULL
);
CREATE TABLE work_steps (
    work_id       TEXT NOT NULL REFERENCES works(id) ON DELETE CASCADE,
    seq           INTEGER NOT NULL,
    label         TEXT NOT NULL,
    kind          TEXT NOT NULL,
    created_at    INTEGER NOT NULL,
    blocks_before INTEGER NOT NULL,
    blocks_after  INTEGER NOT NULL,
    removed       INTEGER NOT NULL,
    added         INTEGER NOT NULL,
    changed       INTEGER NOT NULL,
    summary       TEXT NOT NULL,
    PRIMARY KEY (work_id, seq)
);
CREATE TABLE projects (
    id              TEXT PRIMARY KEY,
    name            TEXT NOT NULL,
    status          TEXT NOT NULL,
    color           TEXT,
    color_auto      INTEGER NOT NULL DEFAULT 1,
    work_id         TEXT,
    work_seq        INTEGER,
    schematic_path  TEXT,
    fingerprint     TEXT NOT NULL,
    total_blocks    INTEGER NOT NULL,
    size_x          INTEGER NOT NULL,
    size_y          INTEGER NOT NULL,
    size_z          INTEGER NOT NULL,
    created_at      INTEGER NOT NULL,
    started_at      INTEGER,
    finished_at     INTEGER,
    built           INTEGER NOT NULL DEFAULT 0,
    last_reading_at INTEGER,
    notes           TEXT NOT NULL DEFAULT ''
);
CREATE TABLE project_links (
    project_id   TEXT PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
    world_path   TEXT NOT NULL,
    world_name   TEXT NOT NULL,
    dimension    TEXT NOT NULL,
    origin_x     INTEGER NOT NULL,
    origin_y     INTEGER NOT NULL,
    origin_z     INTEGER NOT NULL,
    quarter_turns INTEGER NOT NULL,
    mirror       TEXT NOT NULL,
    source       TEXT NOT NULL,
    linked_at    INTEGER NOT NULL
);
CREATE TABLE readings (
    id          INTEGER PRIMARY KEY,
    project_id  TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    t           INTEGER NOT NULL,
    trigger     TEXT NOT NULL,
    built       INTEGER NOT NULL,
    remaining   INTEGER NOT NULL,
    wrong       INTEGER NOT NULL,
    extra       INTEGER NOT NULL,
    completion  REAL NOT NULL,
    play_ticks  INTEGER,
    placed      INTEGER NOT NULL,
    removed     INTEGER NOT NULL,
    detail      TEXT NOT NULL
);
CREATE INDEX readings_by_project ON readings(project_id, t);
CREATE TABLE sessions (
    id           INTEGER PRIMARY KEY,
    project_id   TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    start        INTEGER NOT NULL,
    end          INTEGER NOT NULL,
    built_before INTEGER NOT NULL,
    built_after  INTEGER NOT NULL,
    placed       INTEGER NOT NULL,
    removed      INTEGER NOT NULL,
    play_ms      INTEGER,
    source       TEXT NOT NULL,
    edited       INTEGER NOT NULL DEFAULT 0,
    hidden       INTEGER NOT NULL DEFAULT 0,
    note         TEXT NOT NULL DEFAULT ''
);
CREATE INDEX sessions_by_project ON sessions(project_id, start);
CREATE TABLE events (
    id   INTEGER PRIMARY KEY,
    t    INTEGER NOT NULL,
    kind TEXT NOT NULL,
    data TEXT NOT NULL
);
CREATE TABLE dismissed (
    key TEXT PRIMARY KEY,
    t   INTEGER NOT NULL
);
",
    r"
-- Items a player needs for the schematic as opened and as saved, and the
-- item types no longer needed at all (JSON list of item ids).
ALTER TABLE works ADD COLUMN base_items INTEGER NOT NULL DEFAULT 0;
ALTER TABLE works ADD COLUMN items INTEGER NOT NULL DEFAULT 0;
ALTER TABLE works ADD COLUMN dropped_items TEXT NOT NULL DEFAULT '[]';
",
];

impl Store {
    /// Open (or create) the data folder `root`.
    pub fn open(root: &Path) -> Result<Self> {
        std::fs::create_dir_all(root)?;
        let conn = Connection::open(root.join(DB_FILE))?;
        // WAL: readers never block the writer (a background tracker later).
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(3))?;
        let mut store = Self { conn, root: root.to_owned() };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&mut self) -> Result<()> {
        let done: usize = self.conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if done > MIGRATIONS.len() {
            return Err(Error::Other(
                "this data folder was written by a newer version of Survivatica: update the app".into(),
            ));
        }
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(done) {
            let tx = self.conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", i + 1)?;
            tx.commit()?;
        }
        Ok(())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn work_dir(&self, id: &str) -> PathBuf {
        self.root.join("works").join(id)
    }

    pub fn project_dir(&self, id: &str) -> PathBuf {
        self.root.join("projects").join(id)
    }

    /// Something worth counting happened (local usage statistics).
    pub fn log_event(&self, kind: &str, data: &serde_json::Value) -> Result<()> {
        self.conn.execute(
            "INSERT INTO events (t, kind, data) VALUES (?1, ?2, ?3)",
            params![now_ms(), kind, data.to_string()],
        )?;
        Ok(())
    }

    /// Bring in a JSON-lines journal from older versions (one object per line,
    /// with `t` in ms and `event`). Returns the lines imported.
    pub fn import_jsonl_events(&mut self, path: &Path) -> Result<usize> {
        let text = std::fs::read_to_string(path)?;
        let tx = self.conn.transaction()?;
        let mut n = 0;
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
            let t = v.get("t").and_then(serde_json::Value::as_i64).unwrap_or(0);
            let kind = v.get("event").and_then(serde_json::Value::as_str).unwrap_or("imported").to_owned();
            tx.execute("INSERT INTO events (t, kind, data) VALUES (?1, ?2, ?3)", params![t, kind, line])?;
            n += 1;
        }
        tx.commit()?;
        Ok(n)
    }

    pub fn event_count(&self, kind: &str) -> Result<u64> {
        Ok(self.conn.query_row("SELECT COUNT(*) FROM events WHERE kind = ?1", [kind], |r| r.get(0))?)
    }

    /// A question the user answered "no" to (e.g. a placement not to track).
    pub fn dismiss(&self, key: &str) -> Result<()> {
        self.conn.execute("INSERT OR REPLACE INTO dismissed (key, t) VALUES (?1, ?2)", params![key, now_ms()])?;
        Ok(())
    }

    pub fn is_dismissed(&self, key: &str) -> Result<bool> {
        Ok(self.conn.query_row("SELECT EXISTS(SELECT 1 FROM dismissed WHERE key = ?1)", [key], |r| r.get(0))?)
    }
}

#[cfg(test)]
pub(crate) mod test_util {
    use super::*;

    /// A store in a fresh temporary folder (removed when dropped).
    pub struct TempStore {
        pub store: Store,
        dir: PathBuf,
    }

    impl Drop for TempStore {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    pub fn temp_store() -> TempStore {
        let dir = std::env::temp_dir().join(format!("survivatica-store-{}", new_id()));
        TempStore { store: Store::open(&dir).expect("open store"), dir }
    }
}

#[cfg(test)]
mod tests {
    use super::test_util::temp_store;
    use super::*;

    #[test]
    fn opens_twice_and_keeps_data() {
        let t = temp_store();
        t.store.log_event("opened", &serde_json::json!({"file": "a"})).unwrap();
        let again = Store::open(t.store.root()).unwrap();
        assert_eq!(again.event_count("opened").unwrap(), 1);
        t.store.dismiss("x").unwrap();
        assert!(again.is_dismissed("x").unwrap());
        assert!(!again.is_dismissed("y").unwrap());
    }

    #[test]
    fn every_migration_applies() {
        let t = temp_store();
        let v: usize = t.store.conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(v, MIGRATIONS.len());
    }

    #[test]
    fn imports_old_journal() {
        let mut t = temp_store();
        let path = t.store.root().join("old.jsonl");
        std::fs::write(&path, "{\"t\":5,\"event\":\"world_progress\"}\nnot json\n\n{\"t\":6}\n").unwrap();
        assert_eq!(t.store.import_jsonl_events(&path).unwrap(), 2);
        assert_eq!(t.store.event_count("world_progress").unwrap(), 1);
    }
}
