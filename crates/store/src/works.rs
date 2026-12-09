//! Saved works: a schematic as opened plus every edit made to it in the app.
//! The database holds what each step did; the steps themselves are files.

use std::collections::BTreeMap;
use std::path::PathBuf;

use rusqlite::{OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

use crate::{Result, Store};

#[derive(Debug, Clone, PartialEq)]
pub struct WorkInfo {
    pub id: String,
    pub name: String,
    /// The file it was opened from (it may have moved since).
    pub source_path: PathBuf,
    pub created_at: i64,
    pub saved_at: i64,
    /// Steps applied (the ones after it can be redone).
    pub head: u32,
    pub base_blocks: u64,
    /// Blocks at `head`.
    pub blocks: u64,
    /// Items needed to build it as opened, and at `head`.
    pub base_items: u64,
    pub items: u64,
    /// Item ids needed as opened and no longer needed at `head`.
    pub dropped_items: Vec<String>,
}

/// Blocks an edit changed, by block id.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepSummary {
    pub removed: BTreeMap<String, u64>,
    pub added: BTreeMap<String, u64>,
    /// (old id, new id, count).
    pub changed: Vec<(String, String, u64)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StepInfo {
    /// 1-based.
    pub seq: u32,
    pub label: String,
    /// Tool that made it: `prune`, `replace`, `inspect`, `progress`…
    pub kind: String,
    pub created_at: i64,
    pub blocks_before: u64,
    pub blocks_after: u64,
    pub summary: StepSummary,
}

impl StepInfo {
    pub fn removed(&self) -> u64 {
        self.summary.removed.values().sum()
    }
    pub fn added(&self) -> u64 {
        self.summary.added.values().sum()
    }
    pub fn changed(&self) -> u64 {
        self.summary.changed.iter().map(|c| c.2).sum()
    }
}

fn work_from(r: &Row) -> rusqlite::Result<WorkInfo> {
    Ok(WorkInfo {
        id: r.get(0)?,
        name: r.get(1)?,
        source_path: PathBuf::from(r.get::<_, String>(2)?),
        created_at: r.get(3)?,
        saved_at: r.get(4)?,
        head: r.get(5)?,
        base_blocks: r.get(6)?,
        blocks: r.get(7)?,
        base_items: r.get(8)?,
        items: r.get(9)?,
        dropped_items: serde_json::from_str(&r.get::<_, String>(10)?).unwrap_or_default(),
    })
}

const WORK_COLUMNS: &str =
    "id, name, source_path, created_at, saved_at, head, base_blocks, blocks, base_items, items, dropped_items";

impl Store {
    pub fn base_path(&self, work: &str) -> PathBuf {
        self.work_dir(work).join("base.litematic")
    }

    pub fn step_path(&self, work: &str, seq: u32) -> PathBuf {
        self.work_dir(work).join("steps").join(format!("{seq:06}.nbt"))
    }

    pub fn work_thumbnail(&self, work: &str) -> PathBuf {
        self.work_dir(work).join("thumb.png")
    }

    /// Record a work and its whole history (`steps` replace those stored).
    /// The step files must be written already.
    pub fn save_work(&mut self, work: &WorkInfo, steps: &[StepInfo]) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO works (id, name, source_path, created_at, saved_at, head, base_blocks, blocks,
                 base_items, items, dropped_items)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(id) DO UPDATE SET name = ?2, source_path = ?3, saved_at = ?5, head = ?6,
                 base_blocks = ?7, blocks = ?8, base_items = ?9, items = ?10, dropped_items = ?11",
            params![
                work.id,
                work.name,
                work.source_path.to_string_lossy(),
                work.created_at,
                work.saved_at,
                work.head,
                work.base_blocks,
                work.blocks,
                work.base_items,
                work.items,
                serde_json::to_string(&work.dropped_items)?
            ],
        )?;
        tx.execute("DELETE FROM work_steps WHERE work_id = ?1 AND seq > ?2", params![work.id, steps.len()])?;
        for s in steps {
            tx.execute(
                "INSERT OR REPLACE INTO work_steps
                 (work_id, seq, label, kind, created_at, blocks_before, blocks_after, removed, added, changed, summary)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    work.id,
                    s.seq,
                    s.label,
                    s.kind,
                    s.created_at,
                    s.blocks_before,
                    s.blocks_after,
                    s.removed(),
                    s.added(),
                    s.changed(),
                    serde_json::to_string(&s.summary)?
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Most recently saved first.
    pub fn works(&self, limit: usize) -> Result<Vec<WorkInfo>> {
        let mut q = self.conn.prepare(&format!("SELECT {WORK_COLUMNS} FROM works ORDER BY saved_at DESC LIMIT ?1"))?;
        let rows = q.query_map([limit as i64], work_from)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn work(&self, id: &str) -> Result<Option<WorkInfo>> {
        Ok(self
            .conn
            .query_row(&format!("SELECT {WORK_COLUMNS} FROM works WHERE id = ?1"), [id], work_from)
            .optional()?)
    }

    pub fn work_steps(&self, id: &str) -> Result<Vec<StepInfo>> {
        let mut q = self.conn.prepare(
            "SELECT seq, label, kind, created_at, blocks_before, blocks_after, summary
             FROM work_steps WHERE work_id = ?1 ORDER BY seq",
        )?;
        let rows = q.query_map([id], |r| {
            Ok((
                StepInfo {
                    seq: r.get(0)?,
                    label: r.get(1)?,
                    kind: r.get(2)?,
                    created_at: r.get(3)?,
                    blocks_before: r.get(4)?,
                    blocks_after: r.get(5)?,
                    summary: StepSummary::default(),
                },
                r.get::<_, String>(6)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (mut s, json) = row?;
            s.summary = serde_json::from_str(&json).unwrap_or_default();
            out.push(s);
        }
        Ok(out)
    }

    pub fn rename_work(&self, id: &str, name: &str) -> Result<()> {
        self.conn.execute("UPDATE works SET name = ?2 WHERE id = ?1", params![id, name])?;
        Ok(())
    }

    /// Forget a work and delete its files.
    pub fn delete_work(&mut self, id: &str) -> Result<()> {
        self.conn.execute("DELETE FROM works WHERE id = ?1", [id])?;
        let dir = self.work_dir(id);
        if dir.exists() {
            std::fs::remove_dir_all(dir)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::temp_store;

    fn step(seq: u32, removed: u64) -> StepInfo {
        StepInfo {
            seq,
            label: format!("step {seq}"),
            kind: "prune".into(),
            created_at: seq as i64,
            blocks_before: 100,
            blocks_after: 100 - removed,
            summary: StepSummary {
                removed: BTreeMap::from([("minecraft:stone".into(), removed)]),
                ..Default::default()
            },
        }
    }

    #[test]
    fn save_list_and_truncate_history() {
        let mut t = temp_store();
        let mut w = WorkInfo {
            id: crate::new_id(),
            name: "Castle".into(),
            source_path: "/tmp/castle.litematic".into(),
            created_at: 1,
            saved_at: 2,
            head: 3,
            base_blocks: 100,
            blocks: 90,
            base_items: 100,
            items: 90,
            dropped_items: vec!["minecraft:gold_block".into()],
        };
        t.store.save_work(&w, &[step(1, 5), step(2, 3), step(3, 2)]).unwrap();
        assert_eq!(t.store.works(10).unwrap(), vec![w.clone()]);
        assert_eq!(t.store.work_steps(&w.id).unwrap().len(), 3);
        // Undo twice then a new edit: the old steps 2 and 3 are gone.
        w.head = 2;
        w.saved_at = 3;
        t.store.save_work(&w, &[step(1, 5), step(2, 7)]).unwrap();
        let steps = t.store.work_steps(&w.id).unwrap();
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[1].removed(), 7);
        assert_eq!(t.store.work(&w.id).unwrap().unwrap().head, 2);
        t.store.delete_work(&w.id).unwrap();
        assert!(t.store.works(10).unwrap().is_empty());
        assert!(t.store.work_steps(&w.id).unwrap().is_empty());
    }
}
