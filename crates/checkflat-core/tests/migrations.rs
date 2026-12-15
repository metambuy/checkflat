mod common;

use checkflat_core::refs::Scope;
use checkflat_core::repo::{fractions, observations, projects, sequences};
use checkflat_core::{db, migrations, CoreError};
use rusqlite::Connection;
use rusqlite_migration::{Migrations, M};
use std::path::Path;

fn table_names(conn: &Connection) -> Vec<String> {
    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
        .unwrap();
    stmt.query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect()
}

#[test]
fn fresh_db_gets_all_v1_tables_and_pragmas() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("checkflat.db");
    let opened = db::open(&path).unwrap();
    assert!(opened.freshly_created);
    let conn = opened.conn;
    assert_eq!(migrations::current_version(&conn).unwrap(), migrations::LATEST_VERSION);
    assert_eq!(
        table_names(&conn),
        ["fraction", "observation", "photo", "plan", "project", "sequence_freeze", "setting", "visit"]
    );
    let fk: i64 = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap();
    assert_eq!(fk, 1);
    let jm: String = conn.query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap();
    assert_eq!(jm.to_lowercase(), "wal");
    assert!(!path.with_extension("db.bak-v0").exists(), "fresh db must not be backed up");
}

#[test]
fn reopening_is_idempotent_and_not_fresh() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("checkflat.db");
    drop(db::open(&path).unwrap());
    let opened = db::open(&path).unwrap();
    assert!(!opened.freshly_created);
    assert_eq!(migrations::current_version(&opened.conn).unwrap(), migrations::LATEST_VERSION);
    assert!(migrations::is_latest(&opened.conn).unwrap());
    let baks: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains(".bak-"))
        .collect();
    assert!(baks.is_empty(), "up-to-date db must not be backed up");
}

#[test]
fn production_migrations_validate() {
    migrations::migrations().validate().unwrap();
}

#[test]
fn backup_is_written_before_migrating_an_existing_db() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("checkflat.db");
    // A v1 database with data (the production list would take it straight to v2).
    {
        let mut conn = Connection::open(&path).unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL;").unwrap();
        migrations::apply_with(&mut conn, Some(&path), &Migrations::new(vec![M::up(migrations::SQL_V1)])).unwrap();
        conn.execute_batch("INSERT INTO setting(key, value) VALUES ('language', 'pt');").unwrap();
    }
    // A stale backup file from an earlier attempt must be overwritten, not block the migration.
    let bak = dir.path().join("checkflat.db.bak-v1");
    std::fs::write(&bak, b"not a database").unwrap();
    // Pretend a v2 exists.
    let list = Migrations::new(vec![
        M::up(migrations::SQL_V1),
        M::up("CREATE TABLE v2_marker (id INTEGER PRIMARY KEY);"),
    ]);
    let mut conn = Connection::open(&path).unwrap();
    conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL;").unwrap();
    migrations::apply_with(&mut conn, Some(&path), &list).unwrap();
    assert_eq!(migrations::current_version(&conn).unwrap(), 2);

    assert!(bak.exists(), "backup of the v1 database must exist");
    let bconn = Connection::open(&bak).unwrap();
    let v: i64 = bconn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert_eq!(v, 1, "backup is the pre-migration schema");
    let lang: String = bconn
        .query_row("SELECT value FROM setting WHERE key='language'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(lang, "pt");
    assert!(table_names(&bconn).iter().all(|t| t != "v2_marker"));
    assert!(!dir.path().join("checkflat.db.bak-v2").exists(), "no backup when already at latest");
    // Applying again at the latest version is a no-op and creates no further backup.
    migrations::apply_with(&mut conn, Some(&path), &list).unwrap();
    assert!(!dir.path().join("checkflat.db.bak-v2").exists());
}

#[test]
fn in_memory_db_has_schema() {
    let conn = db::open_in_memory().unwrap();
    assert_eq!(table_names(&conn).len(), 8);
}

#[test]
fn zero_byte_or_schemaless_db_counts_as_fresh_and_skips_the_sweep() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("checkflat.db");
    std::fs::write(&path, b"").unwrap();
    let dead = dir.path().join(format!("projects/{}/plans/x.pdf", checkflat_core::ids::new_id()));
    std::fs::create_dir_all(dead.parent().unwrap()).unwrap();
    std::fs::write(&dead, b"%PDF").unwrap();

    let opened = db::open(&path).unwrap();
    assert!(opened.freshly_created, "an existing but empty file is a fresh database");
    let report = checkflat_core::paths::sweep_orphans(&opened.conn, dir.path(), opened.freshly_created).unwrap();
    assert!(report.skipped_fresh_db);
    assert!(dead.exists());
    // Once migrated, reopening is not fresh anymore.
    drop(opened);
    assert!(!db::open(&path).unwrap().freshly_created);
}

/// A Sprint 2 (v1) database file with a project (`next_ref_no` 5), a plan, a visit, pins 1, 2
/// and 4 (3 was deleted), a photo and a setting — written through `apply_with` so it is a real
/// v1 file, not a v2 one with columns renamed.
fn write_v1_db(path: &Path) {
    let mut conn = Connection::open(path).unwrap();
    conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL;").unwrap();
    migrations::apply_with(&mut conn, Some(path), &Migrations::new(vec![M::up(migrations::SQL_V1)])).unwrap();
    conn.execute_batch(
        "INSERT INTO project(id, name, address, next_ref_no, created_at, updated_at) VALUES ('p1', 'Obra', 'Rua', 5, 't', 't');
         INSERT INTO plan(id, project_id, file_path, title, width_pt, height_pt, created_at) VALUES ('pl1', 'p1', 'projects/p1/plans/pl1.pdf', 'A1', 2384, 1684, 't');
         INSERT INTO visit(id, project_id, date, created_at) VALUES ('v1', 'p1', '2026-09-26', 't');
         INSERT INTO observation(id, project_id, plan_id, ref_no, x_norm, y_norm, description, created_visit_id, created_at, updated_at)
           VALUES ('o1', 'p1', 'pl1', 1, 0.1, 0.1, 'one', 'v1', 't', 't'),
                  ('o2', 'p1', 'pl1', 2, 0.2, 0.2, '', NULL, 't', 't'),
                  ('o4', 'p1', 'pl1', 4, 0.4, 0.4, 'four', NULL, 't', 't');
         INSERT INTO photo(id, observation_id, visit_id, file_path, taken_at, created_at) VALUES ('ph1', 'o1', 'v1', 'projects/p1/photos/ph1.jpg', 't', 't');
         INSERT INTO setting(key, value) VALUES ('language', 'pt');",
    )
    .unwrap();
    assert_eq!(migrations::current_version(&conn).unwrap(), 1);
}

#[test]
fn v1_database_with_pins_migrates_to_latest_keeping_every_row() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("checkflat.db");
    write_v1_db(&path);

    let opened = db::open(&path).unwrap();
    assert!(!opened.freshly_created);
    let conn = opened.conn;
    assert_eq!(migrations::current_version(&conn).unwrap(), 3);
    assert!(migrations::is_latest(&conn).unwrap());
    let fk: i64 = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap();
    assert_eq!(fk, 1, "foreign keys back on after the rebuild");
    // Migration 3 froze the numbered sequence: the gap at 3 stays (D-031).
    assert_eq!(sequences::frozen_keys(&conn, "p1").unwrap(), [""]);
    assert!(conn.prepare("PRAGMA foreign_key_check").unwrap().query([]).unwrap().next().unwrap().is_none());
    let ok: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
    assert_eq!(ok, "ok");

    // The backup is the untouched v1 file.
    let bak = dir.path().join("checkflat.db.bak-v1");
    let bconn = Connection::open(&bak).unwrap();
    let v: i64 = bconn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert_eq!(v, 1);
    let n: i64 = bconn.query_row("SELECT count(*) FROM observation WHERE ref_no = 4", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 1);

    // Project: counter carried over, defaults for the new settings, locked (numbers were issued).
    let p = projects::get(&conn, "p1").unwrap();
    assert_eq!((p.name.as_str(), p.address.as_str(), p.next_seq), ("Obra", "Rua", 5));
    assert_eq!((p.code.as_str(), p.ref_template.as_str(), p.seq_scope), ("", "{PROJ}-{FRAC}-{SEQ:2}", Scope::Project));
    assert!(p.scope_locked);
    assert_eq!(p.observation_count, 3);
    // Observations: ref_no became seq, no fraction, refs render, descriptions and links kept.
    let pins = observations::list_for_plan(&conn, "pl1").unwrap();
    assert_eq!(pins.iter().map(|o| (o.seq, o.fraction.as_str(), o.display_ref.as_str())).collect::<Vec<_>>(),
        [(1, "", "01"), (2, "", "02"), (4, "", "04")]);
    assert_eq!((pins[0].description.as_str(), pins[0].created_visit_id.as_deref(), pins[0].x_norm), ("one", Some("v1"), 0.1));
    let seq_keys: Vec<String> = conn.prepare("SELECT seq_key FROM observation").unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
    assert!(seq_keys.iter().all(|k| k.is_empty()));
    for (table, n) in [("plan", 1), ("visit", 1), ("photo", 1), ("setting", 1), ("fraction", 0)] {
        let c: i64 = conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap();
        assert_eq!(c, n, "{table}");
    }
    // Numbering continues from the old counter, never from the gap.
    let next = observations::create_observation(&conn, dir.path(), "pl1", 0.5, 0.5, "", "", &[common::staged_photo(dir.path())]).unwrap();
    assert_eq!((next.seq, next.display_ref.as_str()), (5, "05"));
    // The FKs survived the rebuild: deleting the project cascades through everything.
    projects::delete(&conn, dir.path(), "p1").unwrap();
    for table in ["plan", "visit", "observation", "photo", "sequence_freeze"] {
        let c: i64 = conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap();
        assert_eq!(c, 0, "{table} emptied by cascade");
    }
}

#[test]
fn failed_migration_leaves_v1_intact() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("checkflat.db");
    write_v1_db(&path);
    // Corrupt the v1 data: an observation whose plan does not exist (only possible with FKs off).
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "PRAGMA foreign_keys = OFF;
             INSERT INTO observation(id, project_id, plan_id, ref_no, x_norm, y_norm, created_at, updated_at)
               VALUES ('bad', 'p1', 'nope', 9, 0.5, 0.5, 't', 't');",
        )
        .unwrap();
    }
    let Err(err) = db::open(&path) else { panic!("migration must fail") };
    assert!(matches!(err, CoreError::Migration(_)), "{err}");

    let conn = Connection::open(&path).unwrap();
    let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert_eq!(v, 1, "still v1");
    assert_eq!(table_names(&conn), ["observation", "photo", "plan", "project", "setting", "visit"]);
    let n: i64 = conn.query_row("SELECT count(*) FROM observation WHERE ref_no IN (1, 2, 4, 9)", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 4, "rows intact");
    let next: i64 = conn.query_row("SELECT next_ref_no FROM project", [], |r| r.get(0)).unwrap();
    assert_eq!(next, 5);
    assert!(dir.path().join("checkflat.db.bak-v1").exists());
    // The connection that failed had foreign keys switched back on.
    let mut failed = Connection::open(&path).unwrap();
    failed.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
    assert!(migrations::apply(&mut failed, Some(&path)).is_err());
    let fk: i64 = failed.query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap();
    assert_eq!(fk, 1);
}

/// A v2 database as v0.1 and Sprint 7a ship it (written through `apply_with` with migrations 1
/// and 2, so it is a real v2 file), with:
/// - `pp`: numbers per project, 1, 2, 4 (3 deleted), counter 5;
/// - `pf`: numbers per fraction: A 1, 2 (counter 3), B 1 (counter 2), blank 1, 2 (counter 3),
///   and `C`, whose only observation was deleted (counter 2, no rows);
///   and `D`, which observations carry but the list lacks (an import; its counter reads as 1);
/// - `pz`: numbers per project, all deleted (counter 4, no rows);
/// - `pe`: a project with a fraction in its list but no number ever issued;
/// - a photo and a setting.
///
/// Each of migration 3's three backfill statements has a sequence only it freezes: `D` (rows,
/// counter 1), `pz` (project counter, no rows) and `C` (fraction counter, no rows).
fn write_v2_db(path: &Path) {
    let mut conn = Connection::open(path).unwrap();
    conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL;").unwrap();
    migrations::apply_with(&mut conn, Some(path), &Migrations::new(vec![M::up(migrations::SQL_V1), M::up(migrations::SQL_V2)])).unwrap();
    conn.execute_batch(
        "INSERT INTO project(id, name, code, seq_scope, next_seq, created_at, updated_at) VALUES
           ('pp', 'Per project', 'OBR', 'project', 5, 't', 't'),
           ('pf', 'Per fraction', 'LAM', 'fraction', 3, 't', 't'),
           ('pz', 'All deleted', '', 'project', 4, 't', 't'),
           ('pe', 'Empty', '', 'fraction', 1, 't', 't');
         INSERT INTO fraction(id, project_id, code, next_seq, created_at) VALUES
           ('fa', 'pf', 'A', 3, 't'), ('fb', 'pf', 'B', 2, 't'), ('fc', 'pf', 'C', 2, 't'), ('fe', 'pe', 'X', 1, 't');
         INSERT INTO plan(id, project_id, file_path, title, width_pt, height_pt, created_at) VALUES
           ('lp', 'pp', 'projects/pp/plans/lp.pdf', 'P', 2384, 1684, 't'),
           ('lf', 'pf', 'projects/pf/plans/lf.pdf', 'F', 2384, 1684, 't');
         INSERT INTO observation(id, project_id, plan_id, fraction, seq, seq_key, x_norm, y_norm, created_at, updated_at) VALUES
           ('p1', 'pp', 'lp', '', 1, '', 0.1, 0.1, 't', 't'),
           ('p2', 'pp', 'lp', 'A', 2, '', 0.2, 0.2, 't', 't'),
           ('p4', 'pp', 'lp', '', 4, '', 0.4, 0.4, 't', 't'),
           ('a1', 'pf', 'lf', 'A', 1, 'A', 0.1, 0.1, 't', 't'),
           ('a2', 'pf', 'lf', 'A', 2, 'A', 0.2, 0.2, 't', 't'),
           ('b1', 'pf', 'lf', 'B', 1, 'B', 0.3, 0.3, 't', 't'),
           ('n1', 'pf', 'lf', '', 1, '', 0.4, 0.4, 't', 't'),
           ('n2', 'pf', 'lf', '', 2, '', 0.5, 0.5, 't', 't'),
           ('d1', 'pf', 'lf', 'D', 1, 'D', 0.6, 0.6, 't', 't');
         INSERT INTO photo(id, observation_id, file_path, taken_at, created_at) VALUES ('ph', 'a1', 'projects/pf/photos/ph.jpg', 't', 't');
         INSERT INTO setting(key, value) VALUES ('language', 'pt');",
    )
    .unwrap();
    assert_eq!(migrations::current_version(&conn).unwrap(), 2);
}

fn refs_of(conn: &Connection) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for plan in ["lp", "lf"] {
        out.extend(observations::list_for_plan(conn, plan).unwrap().into_iter().map(|o| (o.id, o.display_ref)));
    }
    out
}

const V2_REFS: [(&str, &str); 9] = [
    ("p1", "OBR-01"), ("p2", "OBR-A-02"), ("p4", "OBR-04"),
    ("n1", "LAM-01"), ("n2", "LAM-02"), ("a1", "LAM-A-01"), ("a2", "LAM-A-02"), ("b1", "LAM-B-01"), ("d1", "LAM-D-01"),
];

/// Sprint 7b: a v0.1/7a database with data goes to v3. Every sequence that has issued a number
/// starts frozen (Martín's decision 2), so no ref that could be in a sent report ever changes;
/// a project that never issued one stays provisional.
#[test]
fn v2_database_migrates_to_v3_freezing_every_numbered_sequence() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("checkflat.db");
    write_v2_db(&path);

    let opened = db::open(&path).unwrap();
    assert!(!opened.freshly_created);
    let conn = opened.conn;
    assert_eq!(migrations::current_version(&conn).unwrap(), 3);
    assert!(migrations::is_latest(&conn).unwrap());
    let ok: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
    assert_eq!(ok, "ok");
    assert!(conn.prepare("PRAGMA foreign_key_check").unwrap().query([]).unwrap().next().unwrap().is_none());
    let fk: i64 = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap();
    assert_eq!(fk, 1);

    // Exactly the numbered sequences, from the backfill. `C` has no rows but issued a number.
    assert_eq!(sequences::frozen_keys(&conn, "pp").unwrap(), [""]);
    assert_eq!(sequences::frozen_keys(&conn, "pf").unwrap(), ["", "A", "B", "C", "D"]);
    assert_eq!(sequences::frozen_keys(&conn, "pz").unwrap(), [""]);
    assert!(sequences::frozen_keys(&conn, "pe").unwrap().is_empty(), "nothing issued, nothing frozen");
    let sources: Vec<String> =
        conn.prepare("SELECT DISTINCT source FROM sequence_freeze").unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
    assert_eq!(sources, ["migration"]);
    let stamp: String = conn.query_row("SELECT min(frozen_at) FROM sequence_freeze", [], |r| r.get(0)).unwrap();
    assert!(stamp.len() == 24 && stamp.ends_with('Z') && stamp.contains('T'), "RFC 3339 UTC ms: {stamp}");

    // Nothing else changed: rows, counters, refs.
    for (table, n) in [("project", 4), ("fraction", 4), ("plan", 2), ("observation", 9), ("photo", 1), ("setting", 1)] {
        assert_eq!(common::count(&conn, table), n, "{table}");
    }
    let expected: Vec<(String, String)> = V2_REFS.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    let mut got = refs_of(&conn);
    got.sort();
    let mut want = expected.clone();
    want.sort();
    assert_eq!(got, want);
    assert_eq!(projects::get(&conn, "pp").unwrap().next_seq, 5);
    assert_eq!(fractions::find(&conn, "pf", "A").unwrap().unwrap().next_seq, 3);
    assert!(!observations::get(&conn, "a1").unwrap().provisional);

    // A delete in a migrated sequence keeps the gap and the counter (D-017 once frozen).
    observations::delete_pin(&conn, dir.path(), "a1").unwrap();
    observations::delete_pin(&conn, dir.path(), "p1").unwrap();
    assert_eq!(observations::get(&conn, "a2").unwrap().display_ref, "LAM-A-02");
    assert_eq!(observations::get(&conn, "p2").unwrap().display_ref, "OBR-A-02");
    assert_eq!(fractions::find(&conn, "pf", "A").unwrap().unwrap().next_seq, 3);
    assert_eq!(projects::get(&conn, "pp").unwrap().next_seq, 5);
    // The never-numbered project numbers provisionally from 1.
    common::insert_plan(&conn, "le", "pe");
    let first = observations::create_observation(&conn, dir.path(), "le", 0.5, 0.5, "X", "", &[common::staged_photo(dir.path())]).unwrap();
    assert_eq!((first.display_ref.as_str(), first.provisional), ("X-01", true));
}

/// D-008 for migration 3: the backup is the untouched v2 file, written once.
#[test]
fn v2_to_v3_writes_a_v2_backup_first() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("checkflat.db");
    write_v2_db(&path);
    drop(db::open(&path).unwrap());

    let bak = dir.path().join("checkflat.db.bak-v2");
    let bconn = Connection::open(&bak).unwrap();
    let v: i64 = bconn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert_eq!(v, 2);
    assert!(table_names(&bconn).iter().all(|t| t != "sequence_freeze"));
    for (table, n) in [("project", 4), ("fraction", 4), ("observation", 9), ("photo", 1), ("setting", 1)] {
        assert_eq!(common::count(&bconn, table), n, "backup {table}");
    }
    let rows: Vec<(String, String, i64)> = bconn
        .prepare("SELECT id, seq_key, seq FROM observation ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    let want: Vec<(String, String, i64)> = [("a1", "A", 1), ("a2", "A", 2), ("b1", "B", 1), ("d1", "D", 1), ("n1", "", 1), ("n2", "", 2), ("p1", "", 1), ("p2", "", 2), ("p4", "", 4)]
        .iter()
        .map(|(a, b, c)| (a.to_string(), b.to_string(), *c))
        .collect();
    assert_eq!(rows, want);
    drop(bconn);
    // Reopening at v3 copies nothing more.
    drop(db::open(&path).unwrap());
    assert!(!dir.path().join("checkflat.db.bak-v3").exists());
}

fn user_version(conn: &Connection) -> i64 {
    conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap()
}

/// The v2 rows of [`write_v2_db`], by table, then every observation's sequence and number.
fn v2_rows(conn: &Connection) -> (Vec<i64>, Vec<(String, String, i64)>) {
    let counts = ["project", "fraction", "plan", "observation", "photo", "setting"].iter().map(|t| common::count(conn, t)).collect();
    let rows = conn
        .prepare("SELECT id, seq_key, seq FROM observation ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    (counts, rows)
}

/// Review of PR 12, item 6: a v2→v3 migration that fails leaves the file at v2 with every row,
/// whether it fails at its first statement (on open, the production path) or after the
/// backfill has run (the whole migration is one transaction).
#[test]
fn failed_v2_to_v3_leaves_the_db_at_v2_with_all_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("checkflat.db");
    write_v2_db(&path);
    let before = v2_rows(&Connection::open(&path).unwrap());
    assert_eq!(before.0, [4, 4, 2, 9, 1, 1]);

    // On open: an object already named `sequence_freeze` makes migration 3's CREATE fail.
    Connection::open(&path).unwrap().execute_batch("CREATE VIEW sequence_freeze AS SELECT 1;").unwrap();
    let Err(err) = db::open(&path) else { panic!("migration 3 must fail") };
    assert!(matches!(err, CoreError::Migration(_)), "{err}");
    let conn = Connection::open(&path).unwrap();
    assert_eq!(user_version(&conn), 2);
    assert_eq!(v2_rows(&conn), before);
    assert!(dir.path().join("checkflat.db.bak-v2").exists(), "the backup came first");
    conn.execute_batch("DROP VIEW sequence_freeze;").unwrap();
    drop(conn);

    // After the backfill: migration 3 as shipped, then a statement that fails. Nothing of it
    // stays: no table, no freeze, still v2, foreign keys back on.
    let failing: &'static str = Box::leak(format!("{}\nINSERT INTO no_such_table VALUES (1);", migrations::SQL_V3).into_boxed_str());
    let list = Migrations::new(vec![M::up(migrations::SQL_V1), M::up(migrations::SQL_V2).foreign_key_check(), M::up(failing)]);
    let mut conn = Connection::open(&path).unwrap();
    conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
    assert!(migrations::apply_with(&mut conn, Some(&path), &list).is_err());
    assert_eq!(user_version(&conn), 2);
    assert!(table_names(&conn).iter().all(|t| t != "sequence_freeze"), "the CREATE and the backfill rolled back");
    assert_eq!(v2_rows(&conn), before);
    assert_eq!(conn.query_row("PRAGMA foreign_keys", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    drop(conn);

    // The file is still a good v2: the real migration then works.
    let conn = db::open(&path).unwrap().conn;
    assert_eq!(migrations::current_version(&conn).unwrap(), 3);
    assert_eq!(sequences::frozen_keys(&conn, "pf").unwrap(), ["", "A", "B", "C", "D"]);
}

/// Review of PR 12, item 6: migration 3 has no `foreign_key_check()`, so a v2 file with old
/// dangling rows (only possible with foreign keys off, e.g. an import or an older bug) still
/// opens; startup (open, then the orphan sweep) goes through and the rows are kept as they were.
#[test]
fn a_dangling_v2_row_does_not_stop_startup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("checkflat.db");
    write_v2_db(&path);
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "PRAGMA foreign_keys = OFF;
             INSERT INTO observation(id, project_id, plan_id, fraction, seq, seq_key, x_norm, y_norm, created_at, updated_at)
               VALUES ('e1', 'pf', 'gone', 'E', 1, 'E', 0.5, 0.5, 't', 't');
             INSERT INTO photo(id, observation_id, file_path, taken_at, created_at) VALUES ('px', 'nobody', 'projects/pf/photos/px.jpg', 't', 't');",
        )
        .unwrap();

    let opened = db::open(&path).unwrap();
    assert!(!opened.freshly_created);
    let conn = opened.conn;
    checkflat_core::paths::sweep_orphans(&conn, dir.path(), opened.freshly_created).unwrap();
    assert_eq!(migrations::current_version(&conn).unwrap(), 3);
    assert_eq!(conn.query_row("PRAGMA foreign_keys", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    let dangling: usize = conn.prepare("PRAGMA foreign_key_check").unwrap().query_map([], |_| Ok(())).unwrap().count();
    assert_eq!(dangling, 2, "kept as they were, not repaired or deleted");
    // Its sequence issued a number, so it is frozen like the others.
    assert_eq!(sequences::frozen_keys(&conn, "pf").unwrap(), ["", "A", "B", "C", "D", "E"]);
    // The app reads and writes as usual.
    let mut got = refs_of(&conn);
    got.sort();
    let mut want: Vec<(String, String)> = V2_REFS.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    want.sort();
    assert_eq!(got, want);
    assert_eq!(observations::list_open_for_project(&conn, "pf").unwrap().len(), 7);
    let new = observations::create_observation(&conn, dir.path(), "lf", 0.5, 0.5, "B", "", &[common::staged_photo(dir.path())]).unwrap();
    assert_eq!(new.display_ref, "LAM-B-02");
}

/// The key the freeze is stored under compares exactly as the observation UNIQUE that defines a
/// sequence: both `seq_key` columns are NOCASE (Martín's addition, 2026-12-14).
#[test]
fn freeze_key_has_the_collation_of_the_sequence_unique() {
    let conn = db::open_in_memory().unwrap();
    let collation_of_seq_key = |table: &str| -> String {
        let unique: Vec<String> = conn
            .prepare(&format!("PRAGMA index_list('{table}')"))
            .unwrap()
            .query_map([], |r| Ok((r.get::<_, String>("name")?, r.get::<_, String>("origin")?)))
            .unwrap()
            .map(|r| r.unwrap())
            .filter(|(_, origin)| origin == "u" || origin == "pk")
            .map(|(name, _)| name)
            .collect();
        let mut found = Vec::new();
        for index in unique {
            let cols: Vec<(Option<String>, String)> = conn
                .prepare(&format!("PRAGMA index_xinfo('{index}')"))
                .unwrap()
                .query_map([], |r| Ok((r.get("name")?, r.get("coll")?)))
                .unwrap()
                .map(|r| r.unwrap())
                .collect();
            if cols.iter().any(|(n, _)| n.as_deref() == Some("seq_key")) {
                found.extend(cols.into_iter().filter(|(n, _)| n.as_deref() == Some("seq_key")).map(|(_, c)| c));
            }
        }
        assert_eq!(found.len(), 1, "{table}: one unique index over seq_key");
        found.remove(0)
    };
    assert_eq!(collation_of_seq_key("observation"), "NOCASE");
    assert_eq!(collation_of_seq_key("sequence_freeze"), "NOCASE");
}
