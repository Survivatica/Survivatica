//! Totals across every work and project.

use std::collections::BTreeMap;

use crate::{Result, StepSummary, Store};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct GlobalStats {
    pub works: u64,
    /// Edits kept in saved works (undone ones excluded).
    pub edits: u64,
    pub blocks_removed_by_app: u64,
    pub blocks_changed_by_app: u64,
    pub blocks_added_by_app: u64,
    /// Block ids removed by the app, most first (blocks not to gather).
    pub removed_by_block: Vec<(String, u64)>,
    /// Items no longer needed thanks to the edits (as opened minus as saved).
    pub items_not_farmed: u64,
    /// Item types a work needed as opened and no longer needs, most works first.
    pub dropped_item_types: Vec<(String, u64)>,
    pub projects: u64,
    pub projects_building: u64,
    pub projects_done: u64,
    /// Blocks of all builds in place now.
    pub blocks_built: u64,
    /// Blocks of the builds placed during the recorded sessions.
    pub blocks_placed: u64,
    pub sessions: u64,
    pub play_ms: i64,
    pub schematics_opened: u64,
    pub exports: u64,
}

impl Store {
    pub fn global_stats(&self) -> Result<GlobalStats> {
        let c = &self.conn;
        let mut s =
            GlobalStats { works: c.query_row("SELECT COUNT(*) FROM works", [], |r| r.get(0))?, ..Default::default() };
        (s.edits, s.blocks_removed_by_app, s.blocks_changed_by_app, s.blocks_added_by_app) = c.query_row(
            "SELECT COUNT(*), COALESCE(SUM(s.removed), 0), COALESCE(SUM(s.changed), 0), COALESCE(SUM(s.added), 0)
             FROM work_steps s JOIN works w ON w.id = s.work_id WHERE s.seq <= w.head",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        let mut by_block: BTreeMap<String, u64> = BTreeMap::new();
        let mut q = c.prepare(
            "SELECT s.summary FROM work_steps s JOIN works w ON w.id = s.work_id WHERE s.seq <= w.head AND s.removed > 0",
        )?;
        for json in q.query_map([], |r| r.get::<_, String>(0))? {
            if let Ok(summary) = serde_json::from_str::<StepSummary>(&json?) {
                for (id, n) in summary.removed {
                    *by_block.entry(id).or_default() += n;
                }
            }
        }
        s.removed_by_block = by_block.into_iter().collect();
        s.removed_by_block.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let mut dropped: BTreeMap<String, u64> = BTreeMap::new();
        let mut q = c.prepare("SELECT base_items, items, dropped_items FROM works")?;
        for row in q.query_map([], |r| Ok((r.get::<_, u64>(0)?, r.get::<_, u64>(1)?, r.get::<_, String>(2)?)))? {
            let (base, now, ids) = row?;
            s.items_not_farmed += base.saturating_sub(now);
            for id in serde_json::from_str::<Vec<String>>(&ids).unwrap_or_default() {
                *dropped.entry(id).or_default() += 1;
            }
        }
        s.dropped_item_types = dropped.into_iter().collect();
        s.dropped_item_types.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        (s.projects, s.projects_building, s.projects_done, s.blocks_built) = c.query_row(
            "SELECT COUNT(*), COALESCE(SUM(status = 'building'), 0), COALESCE(SUM(status = 'done'), 0),
             COALESCE(SUM(built), 0) FROM projects",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        (s.sessions, s.blocks_placed, s.play_ms) = c.query_row(
            "SELECT COUNT(*), COALESCE(SUM(placed), 0), COALESCE(SUM(play_ms), 0) FROM sessions WHERE hidden = 0",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        s.schematics_opened = self.event_count("open")?;
        s.exports = self.event_count("export")?;
        Ok(s)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use crate::test_util::temp_store;
    use crate::{StepInfo, StepSummary, WorkInfo};

    #[test]
    fn totals_skip_undone_steps() {
        let mut t = temp_store();
        let w = WorkInfo {
            id: "w".into(),
            name: "w".into(),
            source_path: "w.litematic".into(),
            created_at: 0,
            saved_at: 0,
            head: 1,
            base_blocks: 10,
            blocks: 5,
            base_items: 12,
            items: 5,
            dropped_items: vec!["minecraft:dirt".into()],
        };
        let step = |seq, n| StepInfo {
            seq,
            label: "x".into(),
            kind: "prune".into(),
            created_at: 0,
            blocks_before: 10,
            blocks_after: 10 - n,
            summary: StepSummary { removed: BTreeMap::from([("minecraft:dirt".into(), n)]), ..Default::default() },
        };
        t.store.save_work(&w, &[step(1, 5), step(2, 3)]).unwrap();
        t.store.log_event("open", &serde_json::json!({})).unwrap();
        let s = t.store.global_stats().unwrap();
        assert_eq!((s.works, s.edits, s.blocks_removed_by_app), (1, 1, 5));
        assert_eq!(s.removed_by_block, vec![("minecraft:dirt".to_owned(), 5)]);
        assert_eq!(s.schematics_opened, 1);
        assert_eq!(s.items_not_farmed, 7);
        assert_eq!(s.dropped_item_types, vec![("minecraft:dirt".to_owned(), 1)]);
        assert_eq!(s.projects, 0);
    }
}
