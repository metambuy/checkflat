//! Schema migrations tracked with `PRAGMA user_version` via rusqlite_migration.
//! Migration 1 creates every v1 table (plan §3 data model), including the ones later sprints use.
use std::path::Path;

use rusqlite::Connection;
use rusqlite_migration::{Migrations, M, SchemaVersion};

use crate::Result;

/// All v1 tables. IDs are UUID v7 strings, timestamps are UTC RFC 3339 strings.
///
/// FK policy: `project` -> children ON DELETE CASCADE. `observation.plan_id` deliberately has no
/// ON DELETE clause (default NO ACTION, checked at end of statement) so that deleting a project
/// succeeds whatever order the cascade removes plans and observations in, while a direct plan
/// delete with observations still fails (the app checks first and reports `plan_has_observations`).
/// The two visit back-references on `observation` are SET NULL: deleting a visit must never delete
/// observations that carried over from it.
pub const SQL_V1: &str = r#"
CREATE TABLE project (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  address TEXT NOT NULL DEFAULT '',
  logo_path TEXT,
  next_ref_no INTEGER NOT NULL DEFAULT 1,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE TABLE plan (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES project(id) ON DELETE CASCADE,
  file_path TEXT NOT NULL,
  title TEXT NOT NULL,
  width_pt REAL NOT NULL,
  height_pt REAL NOT NULL,
  created_at TEXT NOT NULL,
  UNIQUE (id, project_id)
);
CREATE TABLE visit (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES project(id) ON DELETE CASCADE,
  date TEXT NOT NULL,
  attendees TEXT NOT NULL DEFAULT '',
  notes TEXT NOT NULL DEFAULT '',
  report_lang TEXT NOT NULL DEFAULT 'en' CHECK (report_lang IN ('en','pt')),
  created_at TEXT NOT NULL
);
CREATE TABLE observation (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES project(id) ON DELETE CASCADE,
  plan_id TEXT NOT NULL,
  ref_no INTEGER NOT NULL,
  x_norm REAL NOT NULL CHECK (x_norm BETWEEN 0 AND 1),
  y_norm REAL NOT NULL CHECK (y_norm BETWEEN 0 AND 1),
  description TEXT NOT NULL DEFAULT '',
  created_visit_id TEXT REFERENCES visit(id) ON DELETE SET NULL,
  resolved_visit_id TEXT REFERENCES visit(id) ON DELETE SET NULL,
  resolved_at TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  UNIQUE (project_id, ref_no),
  FOREIGN KEY (plan_id, project_id) REFERENCES plan(id, project_id)
);
CREATE TABLE photo (
  id TEXT PRIMARY KEY,
  observation_id TEXT NOT NULL REFERENCES observation(id) ON DELETE CASCADE,
  visit_id TEXT REFERENCES visit(id) ON DELETE SET NULL,
  file_path TEXT NOT NULL,
  taken_at TEXT NOT NULL,
  annotation_json TEXT,
  created_at TEXT NOT NULL
);
CREATE TABLE setting (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);
CREATE INDEX idx_plan_project ON plan(project_id);
CREATE INDEX idx_visit_project ON visit(project_id, date);
CREATE INDEX idx_observation_plan ON observation(plan_id);
CREATE INDEX idx_photo_observation ON photo(observation_id);
"#;

/// Migration 2 (Sprint 3a, D-020): per-project ref format. `project` gains `code`, `ref_template`,
/// `seq_scope`, `next_seq` and loses `logo_path` / `next_ref_no`; a per-project `fraction` table;
/// `observation.ref_no` becomes `fraction` + `seq` + `seq_key`, with `UNIQUE (project_id, seq_key,
/// seq)` enforcing both sequence scopes (`seq_key` = fraction code or '' depending on the
/// project's scope; the scope is locked once a number has been issued, so the key never changes).
///
/// Both rebuilt tables follow the SQLite "other kinds of table schema changes" procedure:
/// create new, copy, drop old, rename, recreate indexes. `PRAGMA foreign_keys` must be OFF around
/// the transaction (`apply_with` does it; with it ON, `DROP TABLE project` would cascade-delete
/// every child row) and `foreign_key_check()` runs before the commit. `photo.observation_id` keeps
/// referencing `observation` by name across the drop/rename.
pub const SQL_V2: &str = r#"
CREATE TABLE project_new (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  address TEXT NOT NULL DEFAULT '',
  code TEXT NOT NULL DEFAULT '',
  ref_template TEXT NOT NULL DEFAULT '{PROJ}-{FRAC}-{SEQ:2}',
  seq_scope TEXT NOT NULL DEFAULT 'project' CHECK (seq_scope IN ('project','fraction')),
  next_seq INTEGER NOT NULL DEFAULT 1,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
INSERT INTO project_new (id, name, address, next_seq, created_at, updated_at)
  SELECT id, name, address, next_ref_no, created_at, updated_at FROM project;
DROP TABLE project;
ALTER TABLE project_new RENAME TO project;

CREATE TABLE fraction (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES project(id) ON DELETE CASCADE,
  code TEXT NOT NULL COLLATE NOCASE,
  next_seq INTEGER NOT NULL DEFAULT 1,
  created_at TEXT NOT NULL,
  UNIQUE (project_id, code)
);

CREATE TABLE observation_new (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES project(id) ON DELETE CASCADE,
  plan_id TEXT NOT NULL,
  fraction TEXT NOT NULL DEFAULT '' COLLATE NOCASE,
  seq INTEGER NOT NULL CHECK (seq >= 1),
  seq_key TEXT NOT NULL DEFAULT '' COLLATE NOCASE,
  x_norm REAL NOT NULL CHECK (x_norm BETWEEN 0 AND 1),
  y_norm REAL NOT NULL CHECK (y_norm BETWEEN 0 AND 1),
  description TEXT NOT NULL DEFAULT '',
  created_visit_id TEXT REFERENCES visit(id) ON DELETE SET NULL,
  resolved_visit_id TEXT REFERENCES visit(id) ON DELETE SET NULL,
  resolved_at TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  CHECK (seq_key = '' OR seq_key = fraction),
  UNIQUE (project_id, seq_key, seq),
  FOREIGN KEY (plan_id, project_id) REFERENCES plan(id, project_id)
);
INSERT INTO observation_new (id, project_id, plan_id, fraction, seq, seq_key, x_norm, y_norm, description,
                             created_visit_id, resolved_visit_id, resolved_at, created_at, updated_at)
  SELECT id, project_id, plan_id, '', ref_no, '', x_norm, y_norm, description,
         created_visit_id, resolved_visit_id, resolved_at, created_at, updated_at FROM observation;
DROP TABLE observation;
ALTER TABLE observation_new RENAME TO observation;
CREATE INDEX idx_observation_plan ON observation(plan_id);
"#;

/// Migration 3 (Sprint 7b, D-031): which numbering sequences are frozen. A sequence is a project's
/// `(project_id, seq_key)` (`''` for numbers per project and for the blank fraction, the fraction
/// code otherwise), the same key as `UNIQUE (project_id, seq_key, seq)`, with the same `NOCASE`
/// collation, so `A` and `a` are one sequence here as they are there. Until a generated report
/// includes a sequence, deleting an observation renumbers the rest of it gaplessly; from then on
/// (a row here) its numbers are fixed and a deleted number is never reused (D-017). Nothing ever
/// deletes a row except the project's cascade: deleting a report does not unfreeze.
///
/// Additive (no rebuild, so no `foreign_key_check()`: a v2 file with an old dangling row must not
/// stop the app from starting). The backfill freezes every sequence that has issued a number (it
/// has an observation, or its counter is past 1), because reports of v0.1/7a may have been sent
/// and the database has no record of them (Martín's decision 2, 2026-12-14).
pub const SQL_V3: &str = r#"
CREATE TABLE sequence_freeze (
  project_id TEXT NOT NULL REFERENCES project(id) ON DELETE CASCADE,
  seq_key TEXT NOT NULL COLLATE NOCASE,
  frozen_at TEXT NOT NULL,
  source TEXT NOT NULL CHECK (source IN ('report','migration')),
  PRIMARY KEY (project_id, seq_key)
);
INSERT OR IGNORE INTO sequence_freeze (project_id, seq_key, frozen_at, source)
  SELECT DISTINCT project_id, seq_key, strftime('%Y-%m-%dT%H:%M:%fZ','now'), 'migration' FROM observation;
INSERT OR IGNORE INTO sequence_freeze (project_id, seq_key, frozen_at, source)
  SELECT id, '', strftime('%Y-%m-%dT%H:%M:%fZ','now'), 'migration' FROM project WHERE next_seq > 1;
INSERT OR IGNORE INTO sequence_freeze (project_id, seq_key, frozen_at, source)
  SELECT f.project_id, f.code, strftime('%Y-%m-%dT%H:%M:%fZ','now'), 'migration'
  FROM fraction f JOIN project p ON p.id = f.project_id
  WHERE p.seq_scope = 'fraction' AND f.next_seq > 1;
"#;

/// Migration 4 (Sprint 7c, D-032): visits. v1 already has `visit`, `observation.created_visit_id`,
/// `resolved_visit_id`, `resolved_at` and `photo.visit_id`, none of them written before this
/// sprint. `visit` gains `number` (the "Visita 2" a printed report names, fixed per project) and
/// `closed_at`; a partial unique index allows one open visit per project.
///
/// Existing data gets an implicit **Visita 1**: for each project that has observations with no
/// visit, one visit dated the UTC day of the first of them (`date('now')` when its time cannot be
/// read), and only the NULLs are filled (`created_visit_id` of those observations, `visit_id` of
/// their photos): no row is deleted, no value that is set is overwritten and `updated_at` is not
/// touched. Every visit is then numbered per project by `(created_at, id)` and **closed**, so the
/// next "+" asks to start a visit instead of recording the next trip in Visita 1.
///
/// Additive (no rebuild, so no `foreign_key_check()`, as in migration 3). The temp table is
/// dropped before the end; the whole migration is one transaction, so a failure leaves v3.
pub const SQL_V4: &str = r#"
ALTER TABLE visit ADD COLUMN number INTEGER NOT NULL DEFAULT 0;
ALTER TABLE visit ADD COLUMN closed_at TEXT;

CREATE TEMP TABLE v4_first AS
  SELECT project_id,
         lower(hex(randomblob(4))) || '-' || lower(hex(randomblob(2))) || '-4' || substr(lower(hex(randomblob(2))), 2) || '-'
           || substr('89ab', 1 + (abs(random()) % 4), 1) || substr(lower(hex(randomblob(2))), 2) || '-' || lower(hex(randomblob(6))) AS visit_id,
         min(created_at) AS first_at
  FROM observation WHERE created_visit_id IS NULL GROUP BY project_id;
INSERT INTO visit (id, project_id, date, attendees, notes, report_lang, created_at, number, closed_at)
  SELECT visit_id, project_id, COALESCE(date(first_at), date('now')), '', '', 'en', first_at, 0, NULL FROM v4_first;
UPDATE observation SET created_visit_id = (SELECT f.visit_id FROM v4_first f WHERE f.project_id = observation.project_id)
  WHERE created_visit_id IS NULL;
UPDATE photo SET visit_id = (SELECT o.created_visit_id FROM observation o WHERE o.id = photo.observation_id)
  WHERE visit_id IS NULL
    AND observation_id IN (SELECT o.id FROM observation o WHERE o.created_visit_id IN (SELECT visit_id FROM v4_first));
DROP TABLE v4_first;

UPDATE visit SET number = (
  SELECT count(*) FROM visit v WHERE v.project_id = visit.project_id
    AND (v.created_at < visit.created_at OR (v.created_at = visit.created_at AND v.id <= visit.id)));
UPDATE visit SET closed_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now');
CREATE UNIQUE INDEX idx_visit_number ON visit(project_id, number);
CREATE UNIQUE INDEX idx_visit_one_open ON visit(project_id) WHERE closed_at IS NULL;
"#;

/// The production migration list. Append, never edit, released entries.
pub fn migrations() -> Migrations<'static> {
    Migrations::new(vec![M::up(SQL_V1), M::up(SQL_V2).foreign_key_check(), M::up(SQL_V3), M::up(SQL_V4)])
}

pub const LATEST_VERSION: usize = 4;

/// Current `user_version` of the connection (0 for a fresh database).
pub fn current_version(conn: &Connection) -> Result<usize> {
    let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    Ok(usize::try_from(v).unwrap_or(0))
}

/// Apply the production migrations; see [`apply_with`].
pub fn apply(conn: &mut Connection, db_path: Option<&Path>) -> Result<()> {
    apply_with(conn, db_path, &migrations())
}

/// Migrate `conn` to the latest version of `migrations`.
///
/// If the database already has a schema (`0 < user_version < latest`) and lives in a file,
/// a consistent copy is written next to it first as `<db>.bak-v<old>` (WAL checkpoint, then
/// `VACUUM INTO`), overwriting an older backup of the same version. Fresh and up-to-date
/// databases are never copied.
///
/// Foreign-key enforcement is switched off around the migrations and back on afterwards (also
/// on failure): rusqlite_migration runs every pending migration inside one transaction, where
/// `PRAGMA foreign_keys` is a no-op, and table rebuilds (`SQL_V2`) drop tables that children
/// reference. Migrations that rebuild tables call `foreign_key_check()` before the commit.
pub fn apply_with(conn: &mut Connection, db_path: Option<&Path>, migrations: &Migrations<'_>) -> Result<()> {
    let current = current_version(conn)?;
    let latest = migrations_len(migrations);
    if current > 0 && current < latest {
        if let Some(path) = db_path {
            backup(conn, path, current)?;
        }
    }
    conn.pragma_update(None, "foreign_keys", "OFF")?;
    let result = migrations.to_latest(conn);
    // Restore first; a migration error is the one worth reporting if both fail.
    let restored = conn.pragma_update(None, "foreign_keys", "ON");
    result?;
    restored?;
    Ok(())
}

fn migrations_len(migrations: &Migrations<'_>) -> usize {
    // `Migrations` does not expose its length directly; `pending_migrations` on a scratch
    // in-memory connection at version 0 equals the total count.
    let scratch = Connection::open_in_memory().expect("in-memory connection");
    migrations.pending_migrations(&scratch).map(|n| usize::try_from(n).unwrap_or(0)).unwrap_or(0)
}

fn backup(conn: &Connection, db_path: &Path, version: usize) -> Result<()> {
    let mut target = db_path.as_os_str().to_owned();
    target.push(format!(".bak-v{version}"));
    let target = std::path::PathBuf::from(target);
    if target.exists() {
        std::fs::remove_file(&target)?;
    }
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
    conn.execute("VACUUM INTO ?1", [target.to_string_lossy().as_ref()])?;
    log::info!("database backup written to {}", target.display());
    Ok(())
}

/// Whether the schema is at the latest version of the production list.
pub fn is_latest(conn: &Connection) -> Result<bool> {
    Ok(matches!(migrations().current_version(conn)?, SchemaVersion::Inside(_)) && current_version(conn)? == LATEST_VERSION)
}
