//! Survival projects: a schematic being built in a world, where it stands,
//! readings of its progress and the play sessions derived from them.

use std::path::PathBuf;

use rusqlite::{OptionalExtension, Row, params};

use crate::{Result, SESSION_GAP_MS, Store};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Status {
    Planned,
    Building,
    Done,
}

impl Status {
    pub const ALL: [Status; 3] = [Status::Building, Status::Planned, Status::Done];

    pub fn as_str(self) -> &'static str {
        match self {
            Status::Planned => "planned",
            Status::Building => "building",
            Status::Done => "done",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "building" => Status::Building,
            "done" => Status::Done,
            _ => Status::Planned,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub status: Status,
    /// Card colour (sRGB); `color_auto` = picked from the preview.
    pub color: Option<[u8; 3]>,
    pub color_auto: bool,
    /// The saved work it was exported from, and at which step.
    pub work_id: Option<String>,
    pub work_seq: Option<u32>,
    /// The file placed in the world, last known location.
    pub schematic_path: Option<PathBuf>,
    /// Hash of the block content, to recognise the schematic under another name.
    pub fingerprint: String,
    pub total_blocks: u64,
    pub size: [i32; 3],
    pub created_at: i64,
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
    /// Blocks of the build in place at the last reading.
    pub built: u64,
    pub last_reading_at: Option<i64>,
    pub notes: String,
}

impl Project {
    pub fn completion(&self) -> f64 {
        if self.total_blocks == 0 { 0.0 } else { (self.built as f64 / self.total_blocks as f64).min(1.0) }
    }
}

/// Where a project stands in a world.
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub world_path: PathBuf,
    pub world_name: String,
    /// `overworld`, `the_nether`, `the_end`.
    pub dimension: String,
    /// World position of the schematic's origin.
    pub origin: [i32; 3],
    /// Clockwise quarter turns.
    pub quarter_turns: u8,
    /// `NONE`, `LEFT_RIGHT`, `FRONT_BACK` (Litematica's names).
    pub mirror: String,
    /// `litematica` (found in its placements) or `manual`.
    pub source: String,
    pub linked_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionSource {
    /// Followed while playing.
    Live,
    /// Everything since the last reading, found when the app started again.
    CatchUp,
    /// Entered by the user.
    Manual,
}

impl SessionSource {
    pub fn as_str(self) -> &'static str {
        match self {
            SessionSource::Live => "live",
            SessionSource::CatchUp => "catch_up",
            SessionSource::Manual => "manual",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "catch_up" => SessionSource::CatchUp,
            "manual" => SessionSource::Manual,
            _ => SessionSource::Live,
        }
    }
}

/// A reading of the world to record.
#[derive(Debug, Clone)]
pub struct NewReading {
    pub t: i64,
    /// `initial`, `live`, `manual`, `catch_up`.
    pub trigger: String,
    pub built: u64,
    pub remaining: u64,
    pub wrong: u64,
    pub extra: u64,
    pub completion: f64,
    /// Player's total play time (ticks), when known.
    pub play_ticks: Option<i64>,
    /// Blocks of the build that got built / stopped being built since the
    /// previous reading (other blocks never count).
    pub placed: u64,
    pub removed: u64,
    /// Anything else worth keeping (blocks by id, read time…), as JSON.
    pub detail: serde_json::Value,
    pub source: SessionSource,
    /// When the play this reading covers ended (e.g. the world's last save),
    /// for a catch-up reading.
    pub played_until: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub id: i64,
    pub t: i64,
    pub trigger: String,
    pub built: u64,
    pub remaining: u64,
    pub wrong: u64,
    pub extra: u64,
    pub completion: f64,
    pub play_ticks: Option<i64>,
    pub placed: u64,
    pub removed: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub id: i64,
    pub start: i64,
    pub end: i64,
    pub built_before: u64,
    pub built_after: u64,
    pub placed: u64,
    pub removed: u64,
    /// Play time during the session, when known.
    pub play_ms: Option<i64>,
    pub source: SessionSource,
    /// Changed by the user: never extended automatically again.
    pub edited: bool,
    /// Deleted by the user (kept, out of every total).
    pub hidden: bool,
    pub note: String,
}

impl Session {
    pub fn net(&self) -> i64 {
        self.built_after as i64 - self.built_before as i64
    }

    /// Net blocks per hour of play (or of wall-clock time when play time is unknown).
    pub fn rate_per_hour(&self) -> Option<f64> {
        let ms = self.play_ms.unwrap_or(self.end - self.start);
        (ms >= 60_000).then(|| self.net() as f64 / (ms as f64 / 3_600_000.0))
    }
}

const PROJECT_COLUMNS: &str = "id, name, status, color, color_auto, work_id, work_seq, schematic_path, fingerprint,
    total_blocks, size_x, size_y, size_z, created_at, started_at, finished_at, built, last_reading_at, notes";

fn project_from(r: &Row) -> rusqlite::Result<Project> {
    Ok(Project {
        id: r.get(0)?,
        name: r.get(1)?,
        status: Status::parse(&r.get::<_, String>(2)?),
        color: r.get::<_, Option<String>>(3)?.as_deref().and_then(parse_color),
        color_auto: r.get(4)?,
        work_id: r.get(5)?,
        work_seq: r.get(6)?,
        schematic_path: r.get::<_, Option<String>>(7)?.map(PathBuf::from),
        fingerprint: r.get(8)?,
        total_blocks: r.get(9)?,
        size: [r.get(10)?, r.get(11)?, r.get(12)?],
        created_at: r.get(13)?,
        started_at: r.get(14)?,
        finished_at: r.get(15)?,
        built: r.get(16)?,
        last_reading_at: r.get(17)?,
        notes: r.get(18)?,
    })
}

pub fn color_hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

fn parse_color(s: &str) -> Option<[u8; 3]> {
    let s = s.strip_prefix('#')?;
    if s.len() != 6 {
        return None;
    }
    let b = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).ok();
    Some([b(0)?, b(2)?, b(4)?])
}

const SESSION_COLUMNS: &str =
    "id, start, end, built_before, built_after, placed, removed, play_ms, source, edited, hidden, note";

fn session_from(r: &Row) -> rusqlite::Result<Session> {
    Ok(Session {
        id: r.get(0)?,
        start: r.get(1)?,
        end: r.get(2)?,
        built_before: r.get(3)?,
        built_after: r.get(4)?,
        placed: r.get(5)?,
        removed: r.get(6)?,
        play_ms: r.get(7)?,
        source: SessionSource::parse(&r.get::<_, String>(8)?),
        edited: r.get(9)?,
        hidden: r.get(10)?,
        note: r.get(11)?,
    })
}

const READING_COLUMNS: &str = "id, t, trigger, built, remaining, wrong, extra, completion, play_ticks, placed, removed";

fn reading_from(r: &Row) -> rusqlite::Result<Reading> {
    Ok(Reading {
        id: r.get(0)?,
        t: r.get(1)?,
        trigger: r.get(2)?,
        built: r.get(3)?,
        remaining: r.get(4)?,
        wrong: r.get(5)?,
        extra: r.get(6)?,
        completion: r.get(7)?,
        play_ticks: r.get(8)?,
        placed: r.get(9)?,
        removed: r.get(10)?,
    })
}

impl Store {
    pub fn project_target(&self, id: &str) -> PathBuf {
        self.project_dir(id).join("target.litematic")
    }

    pub fn project_preview(&self, id: &str) -> PathBuf {
        self.project_dir(id).join("preview.png")
    }

    /// Insert or replace every field of `p`.
    pub fn save_project(&self, p: &Project) -> Result<()> {
        self.conn.execute(
            &format!(
                "INSERT OR REPLACE INTO projects ({PROJECT_COLUMNS})
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)"
            ),
            params![
                p.id,
                p.name,
                p.status.as_str(),
                p.color.map(color_hex),
                p.color_auto,
                p.work_id,
                p.work_seq,
                p.schematic_path.as_ref().map(|s| s.to_string_lossy().into_owned()),
                p.fingerprint,
                p.total_blocks,
                p.size[0],
                p.size[1],
                p.size[2],
                p.created_at,
                p.started_at,
                p.finished_at,
                p.built,
                p.last_reading_at,
                p.notes
            ],
        )?;
        Ok(())
    }

    pub fn projects(&self) -> Result<Vec<Project>> {
        let mut q = self.conn.prepare(&format!(
            "SELECT {PROJECT_COLUMNS} FROM projects ORDER BY COALESCE(last_reading_at, created_at) DESC"
        ))?;
        let rows = q.query_map([], project_from)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn project(&self, id: &str) -> Result<Option<Project>> {
        Ok(self
            .conn
            .query_row(&format!("SELECT {PROJECT_COLUMNS} FROM projects WHERE id = ?1"), [id], project_from)
            .optional()?)
    }

    pub fn project_by_fingerprint(&self, fingerprint: &str) -> Result<Option<Project>> {
        Ok(self
            .conn
            .query_row(
                &format!(
                    "SELECT {PROJECT_COLUMNS} FROM projects WHERE fingerprint = ?1 ORDER BY created_at DESC LIMIT 1"
                ),
                [fingerprint],
                project_from,
            )
            .optional()?)
    }

    /// Forget a project, its readings and sessions, and delete its files.
    pub fn delete_project(&self, id: &str) -> Result<()> {
        self.conn.execute("DELETE FROM projects WHERE id = ?1", [id])?;
        let dir = self.project_dir(id);
        if dir.exists() {
            std::fs::remove_dir_all(dir)?;
        }
        Ok(())
    }

    pub fn set_link(&self, project: &str, link: Option<&Link>) -> Result<()> {
        match link {
            None => {
                self.conn.execute("DELETE FROM project_links WHERE project_id = ?1", [project])?;
            }
            Some(l) => {
                self.conn.execute(
                    "INSERT OR REPLACE INTO project_links (project_id, world_path, world_name, dimension,
                     origin_x, origin_y, origin_z, quarter_turns, mirror, source, linked_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                    params![
                        project,
                        l.world_path.to_string_lossy(),
                        l.world_name,
                        l.dimension,
                        l.origin[0],
                        l.origin[1],
                        l.origin[2],
                        l.quarter_turns,
                        l.mirror,
                        l.source,
                        l.linked_at
                    ],
                )?;
            }
        }
        Ok(())
    }

    /// Every linked project: (project id, link).
    pub fn links(&self) -> Result<Vec<(String, Link)>> {
        let mut q = self.conn.prepare(
            "SELECT project_id, world_path, world_name, dimension, origin_x, origin_y, origin_z,
             quarter_turns, mirror, source, linked_at FROM project_links",
        )?;
        let rows = q.query_map([], |r| {
            Ok((
                r.get(0)?,
                Link {
                    world_path: PathBuf::from(r.get::<_, String>(1)?),
                    world_name: r.get(2)?,
                    dimension: r.get(3)?,
                    origin: [r.get(4)?, r.get(5)?, r.get(6)?],
                    quarter_turns: r.get(7)?,
                    mirror: r.get(8)?,
                    source: r.get(9)?,
                    linked_at: r.get(10)?,
                },
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn link(&self, project: &str) -> Result<Option<Link>> {
        Ok(self.links()?.into_iter().find(|(id, _)| id == project).map(|(_, l)| l))
    }

    pub fn last_reading(&self, project: &str) -> Result<Option<Reading>> {
        Ok(self
            .conn
            .query_row(
                &format!(
                    "SELECT {READING_COLUMNS} FROM readings WHERE project_id = ?1 ORDER BY t DESC, id DESC LIMIT 1"
                ),
                [project],
                reading_from,
            )
            .optional()?)
    }

    /// Oldest first.
    pub fn readings(&self, project: &str) -> Result<Vec<Reading>> {
        let mut q = self
            .conn
            .prepare(&format!("SELECT {READING_COLUMNS} FROM readings WHERE project_id = ?1 ORDER BY t, id"))?;
        let rows = q.query_map([project], reading_from)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Record a reading, move the project's status forward (planned →
    /// building → done) and add the progress to the play sessions.
    pub fn record_reading(&mut self, project: &str, r: &NewReading) -> Result<i64> {
        let prev = self.last_reading(project)?;
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO readings (project_id, t, trigger, built, remaining, wrong, extra, completion,
             play_ticks, placed, removed, detail) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                project,
                r.t,
                r.trigger,
                r.built,
                r.remaining,
                r.wrong,
                r.extra,
                r.completion,
                r.play_ticks,
                r.placed,
                r.removed,
                r.detail.to_string()
            ],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "UPDATE projects SET built = ?2, last_reading_at = ?3 WHERE id = ?1",
            params![project, r.built, r.t],
        )?;
        if r.built > 0 {
            tx.execute(
                "UPDATE projects SET status = 'building', started_at = COALESCE(started_at, ?2)
                 WHERE id = ?1 AND status = 'planned'",
                params![project, r.t],
            )?;
        }
        // Finished when the last block goes in (not when a finished project is read again).
        if r.remaining == 0 && r.wrong == 0 && prev.as_ref().is_some_and(|p| p.remaining > 0) {
            tx.execute(
                "UPDATE projects SET status = 'done', finished_at = ?2 WHERE id = ?1 AND status = 'building'",
                params![project, r.t],
            )?;
        }

        if r.placed + r.removed > 0 {
            let play_ms = match (r.play_ticks, prev.as_ref().and_then(|p| p.play_ticks)) {
                (Some(now), Some(before)) if now >= before => Some((now - before) * 50),
                _ => None,
            };
            let before = prev.as_ref().map_or(0, |p| p.built);
            let last: Option<Session> = tx
                .query_row(
                    &format!(
                        "SELECT {SESSION_COLUMNS} FROM sessions WHERE project_id = ?1 AND hidden = 0
                         ORDER BY end DESC LIMIT 1"
                    ),
                    [project],
                    session_from,
                )
                .optional()?;
            let extend = last.filter(|s| {
                r.source == SessionSource::Live
                    && s.source == SessionSource::Live
                    && !s.edited
                    && r.t - s.end <= SESSION_GAP_MS
            });
            match extend {
                Some(s) => {
                    tx.execute(
                        "UPDATE sessions SET end = ?2, built_after = ?3, placed = placed + ?4, removed = removed + ?5,
                         play_ms = CASE WHEN ?6 IS NULL THEN play_ms ELSE COALESCE(play_ms, 0) + ?6 END
                         WHERE id = ?1",
                        params![s.id, r.t, r.built, r.placed, r.removed, play_ms],
                    )?;
                }
                None => {
                    // A live session starts at the reading before, if it is recent.
                    let start = match (r.source, &prev) {
                        (SessionSource::CatchUp, Some(p)) => p.t,
                        (_, Some(p)) if r.t - p.t <= SESSION_GAP_MS => p.t,
                        _ => r.t,
                    };
                    let end = r.played_until.filter(|&e| e >= start).unwrap_or(r.t);
                    tx.execute(
                        "INSERT INTO sessions (project_id, start, end, built_before, built_after, placed, removed,
                         play_ms, source) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                        params![project, start, end, before, r.built, r.placed, r.removed, play_ms, r.source.as_str()],
                    )?;
                }
            }
        }
        tx.commit()?;
        Ok(id)
    }

    /// Oldest first.
    pub fn sessions(&self, project: &str, include_hidden: bool) -> Result<Vec<Session>> {
        let mut q = self.conn.prepare(&format!(
            "SELECT {SESSION_COLUMNS} FROM sessions WHERE project_id = ?1 AND (hidden = 0 OR ?2) ORDER BY start, id"
        ))?;
        let rows = q.query_map(params![project, include_hidden], session_from)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Save the user's corrections to a session (it is never extended again).
    pub fn update_session(&self, s: &Session) -> Result<()> {
        self.conn.execute(
            "UPDATE sessions SET start = ?2, end = ?3, built_before = ?4, built_after = ?5, placed = ?6,
             removed = ?7, play_ms = ?8, note = ?9, hidden = ?10, edited = 1 WHERE id = ?1",
            params![
                s.id,
                s.start,
                s.end,
                s.built_before,
                s.built_after,
                s.placed,
                s.removed,
                s.play_ms,
                s.note,
                s.hidden
            ],
        )?;
        Ok(())
    }

    /// A session entered by hand. Returns its id.
    pub fn add_session(&self, project: &str, s: &Session) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO sessions (project_id, start, end, built_before, built_after, placed, removed, play_ms,
             source, edited, note) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'manual', 1, ?9)",
            params![project, s.start, s.end, s.built_before, s.built_after, s.placed, s.removed, s.play_ms, s.note],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn set_session_hidden(&self, id: i64, hidden: bool) -> Result<()> {
        self.conn.execute("UPDATE sessions SET hidden = ?2 WHERE id = ?1", params![id, hidden])?;
        Ok(())
    }

    pub fn delete_session(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM sessions WHERE id = ?1", [id])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::temp_store;

    pub(crate) fn project(id: &str) -> Project {
        Project {
            id: id.into(),
            name: "Tower".into(),
            status: Status::Planned,
            color: Some([10, 20, 30]),
            color_auto: true,
            work_id: None,
            work_seq: None,
            schematic_path: Some("/tmp/tower.litematic".into()),
            fingerprint: "abc".into(),
            total_blocks: 100,
            size: [5, 10, 5],
            created_at: 0,
            started_at: None,
            finished_at: None,
            built: 0,
            last_reading_at: None,
            notes: String::new(),
        }
    }

    fn reading(t: i64, built: u64, placed: u64, play_ticks: Option<i64>) -> NewReading {
        NewReading {
            t,
            trigger: "live".into(),
            built,
            remaining: 100 - built,
            wrong: 0,
            extra: 0,
            completion: built as f64 / 100.0,
            play_ticks,
            placed,
            removed: 0,
            detail: serde_json::json!({}),
            source: SessionSource::Live,
            played_until: None,
        }
    }

    #[test]
    fn readings_make_sessions_and_move_the_status() {
        let mut t = temp_store();
        let s = &mut t.store;
        s.save_project(&project("p")).unwrap();
        assert_eq!(s.projects().unwrap()[0].color, Some([10, 20, 30]));
        let min = 60_000;
        // First reading: nothing built, no session.
        s.record_reading("p", &NewReading { trigger: "initial".into(), ..reading(0, 0, 0, Some(0)) }).unwrap();
        assert!(s.sessions("p", false).unwrap().is_empty());
        s.record_reading("p", &reading(min, 10, 10, Some(1200))).unwrap();
        s.record_reading("p", &reading(5 * min, 30, 20, Some(6000))).unwrap();
        let p = s.project("p").unwrap().unwrap();
        assert_eq!((p.status, p.built, p.started_at), (Status::Building, 30, Some(min)));
        let sessions = s.sessions("p", false).unwrap();
        assert_eq!(sessions.len(), 1, "close readings extend the session");
        let first = &sessions[0];
        assert_eq!((first.start, first.end, first.built_before, first.built_after), (0, 5 * min, 0, 30));
        assert_eq!(first.placed, 30);
        assert_eq!(first.play_ms, Some(6000 * 50));
        assert!(first.rate_per_hour().unwrap() > 0.0);

        // An hour later: a new session; the user corrects it, then the
        // next reading must not extend it.
        s.record_reading("p", &reading(65 * min, 50, 20, Some(7000))).unwrap();
        let mut second = s.sessions("p", false).unwrap()[1].clone();
        assert_eq!(second.start, 65 * min);
        second.note = "with friends".into();
        s.update_session(&second).unwrap();
        s.record_reading("p", &reading(66 * min, 99, 49, None)).unwrap();
        assert_eq!(s.sessions("p", false).unwrap().len(), 3);

        // Hidden sessions are out of the list (and totals).
        s.set_session_hidden(second.id, true).unwrap();
        assert_eq!(s.sessions("p", false).unwrap().len(), 2);
        assert_eq!(s.sessions("p", true).unwrap().len(), 3);

        s.record_reading("p", &reading(67 * min, 100, 1, None)).unwrap();
        let p = s.project("p").unwrap().unwrap();
        assert_eq!((p.status, p.finished_at), (Status::Done, Some(67 * min)));
        assert_eq!(s.readings("p").unwrap().len(), 6);

        s.delete_project("p").unwrap();
        assert!(s.readings("p").unwrap().is_empty());
        assert!(s.sessions("p", true).unwrap().is_empty());
    }

    #[test]
    fn catch_up_covers_the_time_away() {
        let mut t = temp_store();
        let s = &mut t.store;
        s.save_project(&project("p")).unwrap();
        s.record_reading("p", &reading(1000, 10, 0, Some(100))).unwrap();
        let catch_up = NewReading {
            trigger: "catch_up".into(),
            source: SessionSource::CatchUp,
            played_until: Some(9000),
            ..reading(50_000_000, 40, 30, Some(300))
        };
        s.record_reading("p", &catch_up).unwrap();
        let sessions = s.sessions("p", false).unwrap();
        assert_eq!(sessions.len(), 1);
        let c = &sessions[0];
        assert_eq!((c.start, c.end, c.source, c.play_ms), (1000, 9000, SessionSource::CatchUp, Some(200 * 50)));
    }

    #[test]
    fn links() {
        let t = temp_store();
        let s = &t.store;
        s.save_project(&project("p")).unwrap();
        let l = Link {
            world_path: "/saves/World".into(),
            world_name: "World".into(),
            dimension: "overworld".into(),
            origin: [1, 64, -3],
            quarter_turns: 1,
            mirror: "NONE".into(),
            source: "litematica".into(),
            linked_at: 5,
        };
        s.set_link("p", Some(&l)).unwrap();
        assert_eq!(s.link("p").unwrap(), Some(l));
        s.set_link("p", None).unwrap();
        assert!(s.links().unwrap().is_empty());
        assert_eq!(s.project_by_fingerprint("abc").unwrap().unwrap().id, "p");
    }
}
