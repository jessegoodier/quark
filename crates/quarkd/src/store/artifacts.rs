//! Worker `artifact` messages waiting to be published to the Project's
//! library, and the record that each was handled once.

use rusqlite::params;

use super::{Result, Store};
use crate::now_rfc3339;

/// The status verb a worker's `artifact` message reads as.
pub const ARTIFACT_VERB: &str = "artifact";

/// An `artifact` status line not yet published.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingArtifact {
    pub task_event_id: i64,
    pub task_id: String,
    pub task_title: String,
    pub worktree: Option<String>,
    pub note: String,
    pub raw: String,
}

impl Store {
    /// Every `artifact` line of the Project's tasks that was not handled yet,
    /// oldest first.
    pub fn pending_artifacts(&self, project_id: &str) -> Result<Vec<PendingArtifact>> {
        self.read(|c| {
            let mut stmt = c.prepare(
                "SELECT e.id, t.id, t.title, t.worktree_path, e.note, e.raw
                 FROM task_events e JOIN tasks t ON t.id = e.task_id
                 WHERE e.project_id = ?1 AND e.kind = ?2
                   AND NOT EXISTS (SELECT 1 FROM artifact_publications a WHERE a.task_event_id = e.id)
                 ORDER BY e.id",
            )?;
            let rows = stmt.query_map(params![project_id, ARTIFACT_VERB], |r| {
                Ok(PendingArtifact {
                    task_event_id: r.get(0)?,
                    task_id: r.get(1)?,
                    task_title: r.get(2)?,
                    worktree: r.get(3)?,
                    note: r.get(4)?,
                    raw: r.get(5)?,
                })
            })?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })
    }

    /// Records that a status line was handled: published as `slug`, or not,
    /// for `error`. A second record for the same line is ignored.
    pub fn record_artifact_publication(
        &self,
        task_event_id: i64,
        project_id: &str,
        slug: Option<&str>,
        error: Option<&str>,
    ) -> Result<()> {
        self.write(|tx, _| {
            tx.execute(
                "INSERT OR IGNORE INTO artifact_publications
                     (task_event_id, project_id, slug, error, handled_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![task_event_id, project_id, slug, error, now_rfc3339()],
            )?;
            Ok(())
        })
    }
}
