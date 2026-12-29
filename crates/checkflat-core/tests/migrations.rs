mod common;

use checkflat_core::refs::Scope;
use checkflat_core::repo::{fractions, observations, projects, sequences, visits};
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

/// A power cut must not take the last save: under WAL only `synchronous = FULL` (2) syncs every commit,
/// on a new database and on one that was already there (the pragma is per connection, D-036).
#[test]
fn every_commit_is_synced_to_disk() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("checkflat.db");
    for start in ["new", "existing"] {
        let conn = db::open(&path).unwrap().conn;
        let synchronous: i64 = conn.query_row("PRAGMA synchronous", [], |r| r.get(0)).unwrap();
        assert_eq!(synchronous, 2, "{start} database");
    }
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
    assert_eq!(migrations::current_version(&conn).unwrap(), migrations::LATEST_VERSION);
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
    // Migration 4 (D-032): the old visit stays, and the two pins that had none get a Visita (the old
    // one's created_at is 't', as the pins' are: ties are broken by id, and "v1" sorts after a hex id).
    for (table, n) in [("plan", 1), ("visit", 2), ("photo", 1), ("setting", 1), ("fraction", 0)] {
        let c: i64 = conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap();
        assert_eq!(c, n, "{table}");
    }
    // Numbering continues from the old counter, never from the gap.
    let next = common::create_observation(&conn, dir.path(), "pl1", 0.5, 0.5, "", "", &[common::staged_photo(dir.path())]).unwrap();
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
    assert_eq!(migrations::current_version(&conn).unwrap(), migrations::LATEST_VERSION);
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
    let first = common::create_observation(&conn, dir.path(), "le", 0.5, 0.5, "X", "", &[common::staged_photo(dir.path())]).unwrap();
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
    assert_eq!(migrations::current_version(&conn).unwrap(), migrations::LATEST_VERSION);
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
    assert_eq!(migrations::current_version(&conn).unwrap(), migrations::LATEST_VERSION);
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
    let new = common::create_observation(&conn, dir.path(), "lf", 0.5, 0.5, "B", "", &[common::staged_photo(dir.path())]).unwrap();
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

// ---- Migration 4 (Sprint 7c, D-032): visits ----

/// A v3 database as Sprint 7b ships it (written through `apply_with` with migrations 1–3, so it is a
/// real v3 file), with data that looks like the client's:
/// - `pp` "Edifício Alvalade, Bloco A": numbers per project 1, 2, 4, 5 (3 deleted), counter 6, times
///   around midnight and the DST change; a visit `vx` that already exists, with the observation and
///   the photo that carry it, and a photo with no visit on an observation that has one;
/// - `pf` "Torre Poente": numbers per fraction, A 1–2 (frozen by a report) and B 1 (frozen by the
///   migration), the blank fraction 1, an annotated photo;
/// - `pe` "Obra vazia": no observation, only a fraction in the list;
/// - `pd`: observations whose fraction code the list lacks (an import).
fn write_v3_db(path: &Path) {
    let mut conn = Connection::open(path).unwrap();
    conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL;").unwrap();
    let v3 = Migrations::new(vec![M::up(migrations::SQL_V1), M::up(migrations::SQL_V2).foreign_key_check(), M::up(migrations::SQL_V3)]);
    migrations::apply_with(&mut conn, Some(path), &v3).unwrap();
    conn.execute_batch(
        "INSERT INTO project(id, name, address, code, seq_scope, next_seq, created_at, updated_at) VALUES
           ('0193f0c2-0000-7000-8000-000000000001', 'Edifício Alvalade, Bloco A', 'Rua Padre Américo 12, Lisboa', 'ALV', 'project', 6, '2026-10-20T08:00:00.000Z', '2026-12-10T23:30:00.000Z'),
           ('0193f0c2-0000-7000-8000-000000000002', 'Torre Poente', '', 'TP', 'fraction', 1, '2026-11-02T08:00:00.000Z', '2026-12-01T10:00:00.000Z'),
           ('0193f0c2-0000-7000-8000-000000000003', 'Obra vazia', '', '', 'fraction', 1, '2026-11-20T08:00:00.000Z', '2026-11-20T08:00:00.000Z'),
           ('0193f0c2-0000-7000-8000-000000000004', 'Importado', '', 'IMP', 'fraction', 1, '2026-12-01T08:00:00.000Z', '2026-12-01T08:00:00.000Z');
         INSERT INTO fraction(id, project_id, code, next_seq, created_at) VALUES
           ('f-a', '0193f0c2-0000-7000-8000-000000000002', 'A', 3, '2026-11-02T08:00:00.000Z'),
           ('f-b', '0193f0c2-0000-7000-8000-000000000002', 'B', 2, '2026-11-02T08:00:00.000Z'),
           ('f-x', '0193f0c2-0000-7000-8000-000000000003', '2E', 1, '2026-11-20T08:00:00.000Z');
         INSERT INTO plan(id, project_id, file_path, title, width_pt, height_pt, created_at) VALUES
           ('pl-pp', '0193f0c2-0000-7000-8000-000000000001', 'projects/0193f0c2-0000-7000-8000-000000000001/plans/pl-pp.pdf', 'Piso 0', 2384, 1684, '2026-10-20T08:05:00.000Z'),
           ('pl-pf', '0193f0c2-0000-7000-8000-000000000002', 'projects/0193f0c2-0000-7000-8000-000000000002/plans/pl-pf.pdf', 'Piso 3 — fração A', 2384, 1684, '2026-11-02T08:05:00.000Z'),
           ('pl-pd', '0193f0c2-0000-7000-8000-000000000004', 'projects/0193f0c2-0000-7000-8000-000000000004/plans/pl-pd.pdf', 'Cave', 842, 595, '2026-12-01T08:05:00.000Z');
         INSERT INTO visit(id, project_id, date, attendees, created_at) VALUES
           ('vx', '0193f0c2-0000-7000-8000-000000000001', '2026-10-01', 'Eng. Silva', '2026-10-01T08:00:00.000Z');
         INSERT INTO observation(id, project_id, plan_id, fraction, seq, seq_key, x_norm, y_norm, description, created_visit_id, created_at, updated_at) VALUES
           ('o-pp1', '0193f0c2-0000-7000-8000-000000000001', 'pl-pp', '', 1, '', 0.12, 0.30, 'Fissura horizontal na parede da sala, junto ao rodapé.', NULL, '2026-10-24T23:50:00.000Z', '2026-10-24T23:50:00.000Z'),
           ('o-pp2', '0193f0c2-0000-7000-8000-000000000001', 'pl-pp', 'A', 2, '', 0.40, 0.55, 'Tomada da cozinha sem tampa.', 'vx', '2026-10-25T00:30:00.000Z', '2026-10-25T00:30:00.000Z'),
           ('o-pp4', '0193f0c2-0000-7000-8000-000000000001', 'pl-pp', '', 4, '', 0.80, 0.10, 'Humidade no teto da casa de banho.', NULL, '2026-11-02T09:15:00.000Z', '2026-11-02T09:15:00.000Z'),
           ('o-pp5', '0193f0c2-0000-7000-8000-000000000001', 'pl-pp', 'B', 5, '', 0.01, 0.99, '', NULL, '2026-12-10T23:30:00.000Z', '2026-12-10T23:30:00.000Z'),
           ('o-pfa1', '0193f0c2-0000-7000-8000-000000000002', 'pl-pf', 'A', 1, 'A', 0.20, 0.20, 'Porta do quarto com folga.', NULL, '2026-11-03T10:00:00.000Z', '2026-11-03T10:00:00.000Z'),
           ('o-pfa2', '0193f0c2-0000-7000-8000-000000000002', 'pl-pf', 'A', 2, 'A', 0.25, 0.60, 'Pintura por refazer.', NULL, '2026-11-03T10:20:00.000Z', '2026-11-03T10:20:00.000Z'),
           ('o-pfb1', '0193f0c2-0000-7000-8000-000000000002', 'pl-pf', 'B', 1, 'B', 0.70, 0.40, 'Caixilharia a desnivelar.', NULL, '2026-11-04T09:00:00.000Z', '2026-11-04T09:00:00.000Z'),
           ('o-pfn1', '0193f0c2-0000-7000-8000-000000000002', 'pl-pf', '', 1, '', 0.50, 0.50, 'Hall de entrada: lâmpada fundida.', NULL, '2026-11-04T09:30:00.000Z', '2026-11-04T09:30:00.000Z'),
           ('o-pdx1', '0193f0c2-0000-7000-8000-000000000004', 'pl-pd', 'ZZ', 1, 'ZZ', 0.33, 0.66, 'Fraction code missing from the list.', NULL, '2026-12-01T08:10:00.000Z', '2026-12-01T08:10:00.000Z');
         INSERT INTO photo(id, observation_id, visit_id, file_path, taken_at, annotation_json, created_at) VALUES
           ('ph-1', 'o-pp1', NULL, 'projects/0193f0c2-0000-7000-8000-000000000001/photos/ph-1.jpg', '2026-10-24T23:49:10.000Z', NULL, '2026-10-24T23:50:00.000Z'),
           ('ph-2', 'o-pp2', 'vx', 'projects/0193f0c2-0000-7000-8000-000000000001/photos/ph-2.jpg', '2026-10-25T00:29:00.000Z', NULL, '2026-10-25T00:30:00.000Z'),
           ('ph-3', 'o-pp2', NULL, 'projects/0193f0c2-0000-7000-8000-000000000001/photos/ph-3.jpg', '2026-10-25T00:29:30.000Z', NULL, '2026-10-25T00:30:01.000Z'),
           ('ph-4', 'o-pfa1', NULL, 'projects/0193f0c2-0000-7000-8000-000000000002/photos/ph-4.jpg', '2026-11-03T09:59:00.000Z', '{\"v\":1,\"shapes\":[{\"t\":\"ellipse\",\"cx\":0.3,\"cy\":0.4,\"rx\":0.1,\"ry\":0.1}]}', '2026-11-03T10:00:00.000Z');
         INSERT INTO sequence_freeze(project_id, seq_key, frozen_at, source) VALUES
           ('0193f0c2-0000-7000-8000-000000000001', '', '2026-12-10T23:31:00.000Z', 'migration'),
           ('0193f0c2-0000-7000-8000-000000000002', 'A', '2026-12-01T10:00:00.000Z', 'report'),
           ('0193f0c2-0000-7000-8000-000000000002', 'B', '2026-12-14T12:00:00.000Z', 'migration'),
           ('0193f0c2-0000-7000-8000-000000000004', 'ZZ', '2026-12-14T12:00:00.000Z', 'migration');
         INSERT INTO setting(key, value) VALUES ('language', 'pt');",
    )
    .unwrap();
    assert_eq!(migrations::current_version(&conn).unwrap(), 3);
}

const PP: &str = "0193f0c2-0000-7000-8000-000000000001";
const PF: &str = "0193f0c2-0000-7000-8000-000000000002";
const PE: &str = "0193f0c2-0000-7000-8000-000000000003";
const PD: &str = "0193f0c2-0000-7000-8000-000000000004";

/// Every row of `table` as `id -> (column -> value)`, values compared as they are stored.
fn table_rows(conn: &Connection, table: &str, key: &[&str]) -> std::collections::BTreeMap<String, std::collections::BTreeMap<String, rusqlite::types::Value>> {
    let cols: Vec<String> = conn.prepare(&format!("PRAGMA table_info({table})")).unwrap().query_map([], |r| r.get(1)).unwrap().map(|r| r.unwrap()).collect();
    let mut stmt = conn.prepare(&format!("SELECT * FROM {table}")).unwrap();
    stmt.query_map([], |r| {
        let mut row = std::collections::BTreeMap::new();
        for (i, c) in cols.iter().enumerate() {
            row.insert(c.clone(), r.get::<_, rusqlite::types::Value>(i)?);
        }
        Ok(row)
    })
    .unwrap()
    .map(|r| r.unwrap())
    .map(|row| {
        let id = key.iter().map(|k| format!("{:?}", row[*k])).collect::<Vec<_>>().join("|");
        (id, row)
    })
    .collect()
}

fn text(v: &rusqlite::types::Value) -> Option<String> {
    match v {
        rusqlite::types::Value::Text(s) => Some(s.clone()),
        _ => None,
    }
}

/// Sprint 7c: a v3 database with data goes to v4. Nothing is deleted and no value that was set
/// changes; the only differences are an implicit Visita per project that had observations with no
/// visit, the NULL `created_visit_id` / `visit_id` that now point at it, and the new visit columns.
#[test]
fn v3_database_migrates_to_v4_with_an_implicit_visit_per_project() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("checkflat.db");
    write_v3_db(&path);
    let before = Connection::open(&path).unwrap();
    let old: Vec<_> = [("project", &["id"][..]), ("fraction", &["id"]), ("plan", &["id"]), ("observation", &["id"]), ("photo", &["id"]), ("setting", &["key"]), ("sequence_freeze", &["project_id", "seq_key"]), ("visit", &["id"])]
        .iter()
        .map(|(t, k)| (*t, *k, table_rows(&before, t, k)))
        .collect();
    drop(before);

    let opened = db::open(&path).unwrap();
    assert!(!opened.freshly_created);
    let conn = opened.conn;
    assert_eq!(migrations::current_version(&conn).unwrap(), 4);
    assert!(migrations::is_latest(&conn).unwrap());
    assert_eq!(conn.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0)).unwrap(), "ok");
    assert!(conn.prepare("PRAGMA foreign_key_check").unwrap().query([]).unwrap().next().unwrap().is_none());
    assert_eq!(conn.query_row("PRAGMA foreign_keys", [], |r| r.get::<_, i64>(0)).unwrap(), 1);

    // The temp table is gone with the migration.
    let temp: i64 = conn.query_row("SELECT count(*) FROM sqlite_temp_master WHERE name = 'v4_first'", [], |r| r.get(0)).unwrap();
    assert_eq!(temp, 0);

    // Visits: pp had `vx` already and unvisited observations (first at 23:50 on 24 Oct, UTC); pf and
    // pd had only unvisited ones; pe has none and gets none.
    let visits = table_rows(&conn, "visit", &["id"]);
    let of = |p: &str| -> Vec<_> { visits.values().filter(|v| text(&v["project_id"]).as_deref() == Some(p)).collect() };
    assert_eq!(visits.len(), 4);
    assert!(of(PE).is_empty(), "a project with no observations gets no visit");
    for p in [PP, PF, PD] {
        for v in of(p) {
            assert!(text(&v["closed_at"]).is_some(), "every visit is closed by the migration");
            assert!(checkflat_core::ids::is_id(&text(&v["id"]).unwrap()) || text(&v["id"]).unwrap() == "vx");
        }
    }
    assert_eq!(of(PP).len(), 2);
    let by_number = |p: &str, n: i64| -> std::collections::BTreeMap<String, rusqlite::types::Value> {
        of(p).into_iter().find(|v| v["number"] == rusqlite::types::Value::Integer(n)).unwrap_or_else(|| panic!("visit {n} of {p}")).clone()
    };
    // `vx` was created first (1 Oct), so it is Visita 1; the implicit one is Visita 2, dated the UTC day of the first unvisited observation.
    assert_eq!(text(&by_number(PP, 1)["id"]).as_deref(), Some("vx"));
    assert_eq!(text(&by_number(PP, 1)["date"]).as_deref(), Some("2026-10-01"));
    assert_eq!(text(&by_number(PP, 1)["attendees"]).as_deref(), Some("Eng. Silva"), "an existing visit keeps its data");
    let implicit = by_number(PP, 2);
    assert_eq!(text(&implicit["date"]).as_deref(), Some("2026-10-24"));
    assert_eq!(text(&implicit["created_at"]).as_deref(), Some("2026-10-24T23:50:00.000Z"));
    assert_eq!((text(&implicit["attendees"]).as_deref(), text(&implicit["notes"]).as_deref(), text(&implicit["report_lang"]).as_deref()), (Some(""), Some(""), Some("en")));
    let pf1 = by_number(PF, 1);
    assert_eq!((text(&pf1["date"]).as_deref(), text(&pf1["created_at"]).as_deref()), (Some("2026-11-03"), Some("2026-11-03T10:00:00.000Z")));
    assert_eq!(text(&by_number(PD, 1)["date"]).as_deref(), Some("2026-12-01"));
    let open: i64 = conn.query_row("SELECT count(*) FROM visit WHERE closed_at IS NULL", [], |r| r.get(0)).unwrap();
    assert_eq!(open, 0, "no visit is left open: the next + asks to start one");

    // Every other table is as it was; observation and photo differ only in the NULLs that were filled.
    for (table, key, rows) in &old {
        let now = table_rows(&conn, table, key);
        if *table != "visit" {
            assert_eq!(now.len(), rows.len(), "{table}: no row added or deleted");
        }
        for (id, old_row) in rows {
            let new_row = &now[id];
            for (col, was) in old_row {
                if new_row[col] == *was {
                    continue;
                }
                let filled = matches!((*table, col.as_str()), ("observation", "created_visit_id") | ("photo", "visit_id"));
                assert!(filled && *was == rusqlite::types::Value::Null, "{table}.{col} of {id} changed from {was:?} to {:?}", new_row[col]);
            }
        }
    }
    let obs = table_rows(&conn, "observation", &["id"]);
    let created = |id: &str| text(&obs[&format!("{:?}", rusqlite::types::Value::Text(id.into()))]["created_visit_id"]);
    assert_eq!(created("o-pp2").as_deref(), Some("vx"), "a visit that was set is kept");
    assert_eq!(created("o-pp1"), text(&implicit["id"]));
    assert_eq!(created("o-pp5"), text(&implicit["id"]), "all of a project's unvisited observations share its Visita");
    assert_eq!(created("o-pfn1"), text(&pf1["id"]));
    assert!(created("o-pdx1").is_some(), "a code the fraction list lacks is filled too");
    let photos = table_rows(&conn, "photo", &["id"]);
    let visit_of = |id: &str| text(&photos[&format!("{:?}", rusqlite::types::Value::Text(id.into()))]["visit_id"]);
    assert_eq!(visit_of("ph-1"), text(&implicit["id"]), "a photo of a filled observation follows it");
    assert_eq!(visit_of("ph-2").as_deref(), Some("vx"));
    assert_eq!(visit_of("ph-3"), None, "a photo with no visit on an observation that had one is left alone");
    assert_eq!(visit_of("ph-4"), text(&pf1["id"]));
    // No observation has been resolved, and nothing was renumbered or unfrozen.
    let resolved: i64 = conn.query_row("SELECT count(*) FROM observation WHERE resolved_at IS NOT NULL OR resolved_visit_id IS NOT NULL", [], |r| r.get(0)).unwrap();
    assert_eq!(resolved, 0);
    assert_eq!(sequences::frozen_keys(&conn, PF).unwrap(), ["A", "B"]);
    assert_eq!(observations::get(&conn, "o-pfa2").unwrap().display_ref, "TP-A-02");
    assert!(observations::get(&conn, "o-pp4").unwrap().display_ref.starts_with("ALV"));

    // The app works on it: a visit starts as number 3 for pp, a new observation records it, and
    // a project that never had a visit starts at 1.
    let v = visits::start(&conn, PP, "2026-12-16", "").unwrap();
    assert_eq!(v.number, 3);
    common::insert_plan(&conn, "pl-pe", PE);
    let first = visits::start(&conn, PE, "2026-12-16", "").unwrap();
    assert_eq!(first.number, 1);
    let new = observations::create_observation(&conn, dir.path(), "pl-pp", 0.5, 0.5, "", "", &[common::staged_photo(dir.path())]).unwrap();
    assert_eq!((new.seq, new.created_visit_id.as_deref()), (6, Some(v.id.as_str())));
    // A partial unique index backs "one open visit per project", and the number is unique too.
    let dup = conn.execute("INSERT INTO visit(id, project_id, date, created_at, number) VALUES ('dup', ?1, '2026-12-16', 't', 99)", [PP]);
    assert!(dup.is_err(), "a second open visit in one project is refused by the index");
    let dup = conn.execute("INSERT INTO visit(id, project_id, date, created_at, number, closed_at) VALUES ('dup', ?1, '2026-12-16', 't', 1, 't')", [PP]);
    assert!(dup.is_err(), "so is a repeated number");
}

/// D-008 for migration 4: the backup is the untouched v3 file, written once, with no visit columns.
#[test]
fn v3_to_v4_writes_a_v3_backup_first() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("checkflat.db");
    write_v3_db(&path);
    drop(db::open(&path).unwrap());

    let bak = dir.path().join("checkflat.db.bak-v3");
    let bconn = Connection::open(&bak).unwrap();
    assert_eq!(user_version(&bconn), 3);
    let cols: Vec<String> = bconn.prepare("PRAGMA table_info(visit)").unwrap().query_map([], |r| r.get(1)).unwrap().map(|r| r.unwrap()).collect();
    assert!(!cols.iter().any(|c| c == "number" || c == "closed_at"));
    assert_eq!(common::count(&bconn, "visit"), 1);
    let nulls: i64 = bconn.query_row("SELECT count(*) FROM observation WHERE created_visit_id IS NULL", [], |r| r.get(0)).unwrap();
    assert_eq!(nulls, 8, "the backup still has the NULLs");
    assert_eq!(common::count(&bconn, "observation"), 9);
    drop(bconn);
    drop(db::open(&path).unwrap());
    assert!(!dir.path().join("checkflat.db.bak-v4").exists(), "reopening at v4 copies nothing more");
}

/// A v4 migration that fails leaves the file at v3 with every row, whether it fails at its first
/// statement (on open, the production path) or after the backfill has run.
#[test]
fn failed_v3_to_v4_leaves_the_db_at_v3_with_all_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("checkflat.db");
    write_v3_db(&path);
    let rows = |c: &Connection| ["project", "fraction", "plan", "observation", "photo", "visit", "sequence_freeze"].map(|t| table_rows(c, t, if t == "sequence_freeze" { &["project_id", "seq_key"][..] } else { &["id"][..] }));
    let before = rows(&Connection::open(&path).unwrap());

    // On open: a `number` column that is already there makes migration 4's first ALTER fail.
    Connection::open(&path).unwrap().execute_batch("ALTER TABLE visit ADD COLUMN number INTEGER;").unwrap();
    let Err(err) = db::open(&path) else { panic!("migration 4 must fail") };
    assert!(matches!(err, CoreError::Migration(_)), "{err}");
    let conn = Connection::open(&path).unwrap();
    assert_eq!(user_version(&conn), 3);
    assert!(dir.path().join("checkflat.db.bak-v3").exists(), "the backup came first");
    conn.execute_batch("ALTER TABLE visit DROP COLUMN number;").unwrap();
    assert_eq!(rows(&conn), before);
    drop(conn);

    // After the backfill: migration 4 as shipped, then a statement that fails. Nothing of it stays.
    let failing: &'static str = Box::leak(format!("{}\nINSERT INTO no_such_table VALUES (1);", migrations::SQL_V4).into_boxed_str());
    let list = Migrations::new(vec![M::up(migrations::SQL_V1), M::up(migrations::SQL_V2).foreign_key_check(), M::up(migrations::SQL_V3), M::up(failing)]);
    let mut conn = Connection::open(&path).unwrap();
    conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
    assert!(migrations::apply_with(&mut conn, Some(&path), &list).is_err());
    assert_eq!(user_version(&conn), 3);
    assert_eq!(rows(&conn), before, "the new visits, the filled NULLs and the columns rolled back");
    let cols: Vec<String> = conn.prepare("PRAGMA table_info(visit)").unwrap().query_map([], |r| r.get(1)).unwrap().map(|r| r.unwrap()).collect();
    assert!(!cols.iter().any(|c| c == "closed_at"));
    assert_eq!(conn.query_row("SELECT count(*) FROM sqlite_temp_master WHERE name = 'v4_first'", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    assert_eq!(conn.query_row("PRAGMA foreign_keys", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    drop(conn);

    // The file is still a good v3: the real migration then works.
    let conn = db::open(&path).unwrap().conn;
    assert_eq!(migrations::current_version(&conn).unwrap(), 4);
    assert_eq!(common::count(&conn, "visit"), 4);
}

/// A project whose observations all have a visit already (a file written by a future build, or
/// by hand) gets no implicit visit; the migration runs on an empty database too.
#[test]
fn migration_4_adds_nothing_where_there_is_nothing_to_visit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("checkflat.db");
    write_v3_db(&path);
    Connection::open(&path)
        .unwrap()
        .execute_batch("UPDATE observation SET created_visit_id = 'vx' WHERE project_id = '0193f0c2-0000-7000-8000-000000000001';")
        .unwrap();
    let conn = db::open(&path).unwrap().conn;
    let pp: i64 = conn.query_row("SELECT count(*) FROM visit WHERE project_id = ?1", [PP], |r| r.get(0)).unwrap();
    assert_eq!(pp, 1, "only vx: nothing to add");
    assert_eq!(conn.query_row("SELECT number FROM visit WHERE id = 'vx'", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    assert_eq!(common::count(&conn, "visit"), 3, "pf and pd still get theirs");
}

/// Manual check (Sprint 7c): migration 4 on a copy of a real v3 database, e.g. the emulator's.
/// `CHECKFLAT_DB_COPY=<dir holding checkflat.db> cargo test -p checkflat-core --test migrations
/// -- --ignored --nocapture a_copy_of_a_real_v3_database`. Never run it on the live data; the copy
/// gets its `.bak-v3` next to it. Prints what changed and fails on any unexpected difference.
#[test]
#[ignore]
fn a_copy_of_a_real_v3_database_migrates_keeping_every_row() {
    let Ok(dir) = std::env::var("CHECKFLAT_DB_COPY") else {
        eprintln!("CHECKFLAT_DB_COPY not set: nothing to check");
        return;
    };
    let path = Path::new(&dir).join("checkflat.db");
    let columns = |c: &Connection, table: &str, skip: &[&str]| -> String {
        let cols: Vec<String> = c
            .prepare(&format!("PRAGMA table_info({table})"))
            .unwrap()
            .query_map([], |r| r.get::<_, String>(1))
            .unwrap()
            .map(|r| r.unwrap())
            .filter(|n| !skip.contains(&n.as_str()))
            .collect();
        format!("SELECT {} FROM {table} ORDER BY id", cols.iter().map(|n| format!("quote({n})")).collect::<Vec<_>>().join(" || '|' || "))
    };
    let dump = |c: &Connection, sql: &str| -> Vec<String> { c.prepare(sql).unwrap().query_map([], |r| r.get::<_, String>(0)).unwrap().map(|r| r.unwrap()).collect() };
    let skip_obs = ["created_visit_id"];
    let skip_photo = ["visit_id"];
    let before = {
        let c = Connection::open(&path).unwrap();
        assert_eq!(user_version(&c), 3, "this is a v3 copy");
        let frozen: Vec<String> = dump(&c, "SELECT project_id || '|' || quote(seq_key) || '|' || source FROM sequence_freeze ORDER BY 1");
        (
            dump(&c, &columns(&c, "observation", &skip_obs)),
            dump(&c, &columns(&c, "photo", &skip_photo)),
            dump(&c, &columns(&c, "project", &[])),
            dump(&c, &columns(&c, "plan", &[])),
            frozen,
            dump(&c, "SELECT CAST(count(*) AS TEXT) FROM observation WHERE created_visit_id IS NOT NULL"),
            common::count(&c, "visit"),
        )
    };
    let started = std::time::Instant::now();
    let conn = db::open(&path).unwrap().conn;
    eprintln!("migrated in {:?}", started.elapsed());
    assert_eq!(migrations::current_version(&conn).unwrap(), 4);
    assert_eq!(dump(&conn, &columns(&conn, "observation", &skip_obs)), before.0, "observations unchanged");
    assert_eq!(dump(&conn, &columns(&conn, "photo", &skip_photo)), before.1, "photos unchanged");
    assert_eq!(dump(&conn, &columns(&conn, "project", &[])), before.2, "projects unchanged");
    assert_eq!(dump(&conn, &columns(&conn, "plan", &[])), before.3, "plans unchanged");
    assert_eq!(dump(&conn, "SELECT project_id || '|' || quote(seq_key) || '|' || source FROM sequence_freeze ORDER BY 1"), before.4, "freezes unchanged");
    let nulls: i64 = conn.query_row("SELECT count(*) FROM observation WHERE created_visit_id IS NULL", [], |r| r.get(0)).unwrap();
    assert_eq!(nulls, 0, "every observation has a visit now");
    let open: i64 = conn.query_row("SELECT count(*) FROM visit WHERE closed_at IS NULL", [], |r| r.get(0)).unwrap();
    assert_eq!(open, 0);
    assert_eq!(conn.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0)).unwrap(), "ok");
    assert!(Path::new(&dir).join("checkflat.db.bak-v3").is_file());
    assert!(!Path::new(&dir).join("checkflat.db.bak-v4").exists());
    let rows: Vec<String> = dump(
        &conn,
        "SELECT p.name || ': ' || count(DISTINCT v.id) || ' visit(s), ' || count(DISTINCT o.id) || ' observation(s), visit dates ' || coalesce(group_concat(DISTINCT v.date), '-') FROM project p LEFT JOIN visit v ON v.project_id = p.id LEFT JOIN observation o ON o.project_id = p.id GROUP BY p.id ORDER BY p.name",
    );
    eprintln!("visits before: {} · observations with a visit before: {}", before.6, before.5[0]);
    for r in rows {
        eprintln!("  {r}");
    }
}
