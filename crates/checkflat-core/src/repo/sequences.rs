//! Numbering sequences and their freeze (Sprint 7b, D-031). A sequence is a project's
//! `(project_id, seq_key)`: `''` when numbers run per project and for the blank fraction, the
//! fraction code when they run per fraction (D-020, D-030). Until a generated report includes a
//! sequence its numbers are provisional, and deleting an observation renumbers the rest of it with
//! no gaps (`observations::delete_pin`). The first report that includes it freezes it
//! ([`freeze`], called by the report's `collect` in the transaction that reads the refs it prints);
//! from then on a deleted number is never reused (D-017). Deleting a report never unfreezes:
//! only the project's delete removes the rows (cascade).
use rusqlite::{params, Connection, OptionalExtension};

use crate::models::Project;
use crate::refs::Scope;
use crate::repo::fractions;
use crate::{clock, Result};

/// Why a sequence was frozen: a generated report, or migration 3's backfill of numbers that
/// existed before Sprint 7b (they may be in reports already sent).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FreezeSource {
    Report,
    Migration,
}

impl FreezeSource {
    pub fn as_str(self) -> &'static str {
        match self {
            FreezeSource::Report => "report",
            FreezeSource::Migration => "migration",
        }
    }
}

/// Freezes the project's sequences with these keys (duplicates are fine). A sequence already
/// frozen keeps its first time and source. Returns how many were newly frozen. Run it inside the
/// caller's transaction when it must be atomic with a read (the report's `collect`).
pub fn freeze<'a>(conn: &Connection, project_id: &str, keys: impl IntoIterator<Item = &'a str>, source: FreezeSource) -> Result<usize> {
    let now = clock::now_iso();
    let mut stmt =
        conn.prepare_cached("INSERT OR IGNORE INTO sequence_freeze(project_id, seq_key, frozen_at, source) VALUES (?1, ?2, ?3, ?4)")?;
    let mut added = 0;
    for key in keys {
        added += stmt.execute(params![project_id, key, now, source.as_str()])?;
    }
    Ok(added)
}

/// Freezes every sequence of the project that has issued a number: it has an observation, or its
/// counter is past 1 (migration 3's rule). A project export does this (D-035): on the computer the
/// numbers may be printed in a report this device never sees.
pub fn freeze_numbered(conn: &Connection, project: &Project, source: FreezeSource) -> Result<usize> {
    let mut stmt = conn.prepare("SELECT DISTINCT seq_key FROM observation WHERE project_id = ?1")?;
    let mut keys: Vec<String> = stmt.query_map([&project.id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    if project.next_seq > 1 {
        keys.push(String::new());
    }
    if project.seq_scope == Scope::Fraction {
        keys.extend(fractions::list(conn, &project.id)?.into_iter().filter(|f| f.next_seq > 1).map(|f| f.code));
    }
    freeze(conn, &project.id, keys.iter().map(String::as_str), source)
}

/// Whether the sequence is frozen (`seq_key` compared `NOCASE`, as the observation UNIQUE does).
pub fn is_frozen(conn: &Connection, project_id: &str, seq_key: &str) -> Result<bool> {
    Ok(conn
        .query_row("SELECT 1 FROM sequence_freeze WHERE project_id = ?1 AND seq_key = ?2", params![project_id, seq_key], |_| Ok(()))
        .optional()?
        .is_some())
}

/// The project's frozen keys, sorted (tests and diagnostics).
pub fn frozen_keys(conn: &Connection, project_id: &str) -> Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT seq_key FROM sequence_freeze WHERE project_id = ?1 ORDER BY seq_key")?;
    let rows = stmt.query_map([project_id], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The counter a sequence draws from: `project.next_seq` for numbers per project and for the
/// blank fraction in either scope (D-030), `fraction.next_seq` for a named fraction under
/// per-fraction numbering. The one place this rule is written; `observations` reads and writes
/// counters through it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Counter {
    Project,
    Fraction(String),
}

impl Counter {
    /// The counter for `fraction` (or a `seq_key`: under per-fraction numbering they are equal,
    /// and under per-project numbering both map to the project's) in `scope`.
    pub fn of(scope: Scope, fraction: &str) -> Counter {
        match scope {
            Scope::Fraction if !fraction.is_empty() => Counter::Fraction(fraction.to_string()),
            _ => Counter::Project,
        }
    }

    /// The stored value; a fraction not in the list yet counts as 1.
    pub fn read(&self, conn: &Connection, project: &Project) -> Result<i64> {
        Ok(match self {
            Counter::Project => project.next_seq,
            Counter::Fraction(code) => fractions::find(conn, &project.id, code)?.map_or(1, |f| f.next_seq),
        })
    }

    /// Sets the counter and touches `project.updated_at` (the projects list is ordered by it).
    /// Returns how many fraction rows changed (1, or 0 for a code not in the list); the project
    /// counter always returns 1.
    pub fn write(&self, conn: &Connection, project_id: &str, value: i64, now: &str) -> Result<usize> {
        match self {
            Counter::Project => {
                conn.execute("UPDATE project SET next_seq = ?2, updated_at = ?3 WHERE id = ?1", params![project_id, value, now])?;
                Ok(1)
            }
            Counter::Fraction(code) => {
                let n = conn.execute("UPDATE fraction SET next_seq = ?3 WHERE project_id = ?1 AND code = ?2", params![project_id, code, value])?;
                conn.execute("UPDATE project SET updated_at = ?2 WHERE id = ?1", params![project_id, now])?;
                Ok(n)
            }
        }
    }
}
