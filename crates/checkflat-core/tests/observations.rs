mod common;

use checkflat_core::error::CodeProblem;
use checkflat_core::models::Plan;
use checkflat_core::refs::Scope;
use checkflat_core::repo::sequences::{self, FreezeSource};
use checkflat_core::repo::{fractions, observations, plans, projects, settings};
use checkflat_core::rusqlite::Connection;
use checkflat_core::{db, pdf, CoreError};
use std::io::Cursor;
use std::path::Path;

const TEMPLATE: &str = "{PROJ}-{FRAC}-{SEQ:2}";

fn setup(data: &Path) -> (Connection, Plan) {
    let conn = db::open(&data.join("checkflat.db")).unwrap().conn;
    let p = projects::create(&conn, "P", "").unwrap();
    let staged = plans::stage(data, Cursor::new(pdf::make_pdf(&[(2384.0, 1684.0)], 0))).unwrap();
    let plan = plans::import(&conn, data, &p.id, &staged.token, "A1").unwrap();
    (conn, plan)
}

/// A project numbered per fraction with code `LAM`.
fn setup_fraction_scope(data: &Path) -> (Connection, Plan) {
    let (conn, plan) = setup(data);
    projects::update_ref_settings(&conn, &plan.project_id, "LAM", TEMPLATE, Scope::Fraction).unwrap();
    (conn, plan)
}

/// What a generated report does to the sequences it includes (D-031).
fn freeze(conn: &Connection, project_id: &str, keys: &[&str]) {
    sequences::freeze(conn, project_id, keys.iter().copied(), FreezeSource::Report).unwrap();
}

fn next_seq(conn: &Connection, project_id: &str) -> i64 {
    projects::get(conn, project_id).unwrap().next_seq
}

fn create(conn: &Connection, plan: &Plan, fraction: &str) -> checkflat_core::Result<checkflat_core::models::Observation> {
    common::create_observation(conn, &common::data_dir_of(conn), &plan.id, 0.5, 0.5, fraction, "", &common::one_photo(conn))
}

#[test]
fn project_scope_takes_consecutive_numbers_and_renders_refs() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, plan) = setup(dir.path());
    assert_eq!(next_seq(&conn, &plan.project_id), 1);
    let pins: Vec<_> = [(0.1, 0.2), (0.5, 0.5), (1.0, 0.0)]
        .iter()
        .map(|&(x, y)| common::create_observation(&conn, dir.path(), &plan.id, x, y, "", " first ", &common::one_photo(&conn)).unwrap())
        .collect();
    assert_eq!(pins.iter().map(|o| o.seq).collect::<Vec<_>>(), vec![1, 2, 3]);
    assert_eq!(pins[0].description, "first");
    assert_eq!((pins[0].display_ref.as_str(), pins[0].marker.as_str()), ("01", "1"), "no code, no fraction");
    assert_eq!(next_seq(&conn, &plan.project_id), 4);
    let listed = observations::list_for_plan(&conn, &plan.id).unwrap();
    assert_eq!(listed.iter().map(|o| o.seq).collect::<Vec<_>>(), vec![1, 2, 3]);
    assert_eq!((listed[0].x_norm, listed[0].y_norm), (0.1, 0.2));
    assert_eq!(listed[0].project_id, plan.project_id, "project taken from the plan");

    // A fraction is optional in this scope and does not start its own sequence.
    let a = create(&conn, &plan, "A").unwrap();
    assert_eq!((a.seq, a.fraction.as_str(), a.display_ref.as_str(), a.marker.as_str()), (4, "A", "A-04", "4"));
    // Settings change how every ref renders, retroactively.
    projects::update_ref_settings(&conn, &plan.project_id, "LAM", "{PROJ}/{FRAC}/{SEQ:3}", Scope::Project).unwrap();
    let refs: Vec<String> = observations::list_for_plan(&conn, &plan.id).unwrap().into_iter().map(|o| o.display_ref).collect();
    assert_eq!(refs, ["LAM/001", "LAM/002", "LAM/003", "LAM/A/004"]);
}

#[test]
fn fraction_scope_numbers_each_fraction_independently() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, plan) = setup_fraction_scope(dir.path());
    let a1 = create(&conn, &plan, "A").unwrap();
    let a2 = create(&conn, &plan, "A").unwrap();
    let pc = create(&conn, &plan, "PC").unwrap();
    assert_eq!((a1.display_ref.as_str(), a1.marker.as_str()), ("LAM-A-01", "A-01"));
    assert_eq!((a2.display_ref.as_str(), a2.marker.as_str()), ("LAM-A-02", "A-02"));
    assert_eq!((pc.display_ref.as_str(), pc.marker.as_str()), ("LAM-PC-01", "PC-01"));
    assert_eq!(next_seq(&conn, &plan.project_id), 1, "project counter untouched");
    let fr = fractions::list(&conn, &plan.project_id).unwrap();
    assert_eq!(fr.iter().map(|f| (f.code.as_str(), f.next_seq)).collect::<Vec<_>>(), [("A", 3), ("PC", 2)]);
    // Listed by fraction, then sequence.
    let order: Vec<String> = observations::list_for_plan(&conn, &plan.id).unwrap().into_iter().map(|o| o.display_ref).collect();
    assert_eq!(order, ["LAM-A-01", "LAM-A-02", "LAM-PC-01"]);
    // Issuing a number still marks the project as worked on (the projects list orders by it),
    // even though the project counter is not the one that moved.
    conn.execute("UPDATE project SET updated_at = '2000-01-01T00:00:00.000Z' WHERE id = ?1", [&plan.project_id]).unwrap();
    let b = create(&conn, &plan, "B").unwrap();
    assert_eq!(projects::get(&conn, &plan.project_id).unwrap().updated_at, b.created_at, "project.updated_at bumped in fraction scope");
}

/// D-030: with numbers per fraction a blank fraction gets its own sequence (`LAM-01`), independent of
/// every fraction's, drawn from the project counter; the scope lock and uniqueness still hold.
#[test]
fn a_blank_fraction_has_its_own_sequence_in_fraction_scope() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, plan) = setup_fraction_scope(dir.path());
    let pid = plan.project_id.clone();
    let a1 = create(&conn, &plan, "A").unwrap();
    let b1 = create(&conn, &plan, "").unwrap();
    let b2 = create(&conn, &plan, "  ").unwrap();
    let a2 = create(&conn, &plan, "A").unwrap();
    assert_eq!((a1.display_ref.as_str(), a1.marker.as_str()), ("LAM-A-01", "A-01"));
    assert_eq!((b1.display_ref.as_str(), b1.marker.as_str()), ("LAM-01", "01"));
    assert_eq!((b2.display_ref.as_str(), b2.marker.as_str()), ("LAM-02", "02"));
    assert_eq!((a2.display_ref.as_str(), a2.marker.as_str()), ("LAM-A-02", "A-02"));
    assert_eq!((b1.fraction.as_str(), b2.fraction.as_str()), ("", ""));
    assert_eq!(next_seq(&conn, &pid), 3, "the blanks use the project counter");
    assert_eq!(fractions::list(&conn, &pid).unwrap().len(), 1, "no row for the blank fraction");
    let keys: Vec<(String, i64)> = conn
        .prepare("SELECT seq_key, seq FROM observation WHERE project_id = ?1 ORDER BY seq_key, seq")
        .unwrap()
        .query_map([&pid], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(keys, [("".to_string(), 1), ("".to_string(), 2), ("A".to_string(), 1), ("A".to_string(), 2)]);
    // Uniqueness: a second blank number 1 is refused by the database.
    assert!(common::insert_observation_in(&conn, "dup", &pid, &plan.id, "", 1, None).is_err());
    // Once frozen, deleted numbers are not reused, as everywhere (D-017, D-031).
    freeze(&conn, &pid, &[""]);
    observations::delete_pin(&conn, dir.path(), &b2.id).unwrap();
    assert_eq!(create(&conn, &plan, "").unwrap().display_ref, "LAM-03");
    // Listed blank first, then by fraction.
    let order: Vec<String> = observations::list_for_plan(&conn, &plan.id).unwrap().into_iter().map(|o| o.display_ref).collect();
    assert_eq!(order, ["LAM-01", "LAM-03", "LAM-A-01", "LAM-A-02"]);
    // A blank number alone locks the scope, like any issued number.
    let dir2 = tempfile::tempdir().unwrap();
    let (conn2, plan2) = setup_fraction_scope(dir2.path());
    assert!(!projects::get(&conn2, &plan2.project_id).unwrap().scope_locked);
    create(&conn2, &plan2, "").unwrap();
    assert!(projects::get(&conn2, &plan2.project_id).unwrap().scope_locked);
    assert!(matches!(projects::update_ref_settings(&conn2, &plan2.project_id, "LAM", TEMPLATE, Scope::Project), Err(CoreError::ScopeLocked)));
}

/// D-030: the Fractions section's counts.
#[test]
fn the_fraction_summary_counts_open_observations_blank_first() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, plan) = setup(dir.path());
    let pid = plan.project_id.clone();
    let summary = |c: &Connection| -> Vec<(String, i64)> { fractions::summary(c, &pid).unwrap().into_iter().map(|f| (f.code, f.count)).collect() };
    assert!(summary(&conn).is_empty(), "no fractions, no observations");
    fractions::add(&conn, &pid, "10A").unwrap();
    fractions::add(&conn, &pid, "2E").unwrap();
    fractions::add(&conn, &pid, "PC").unwrap();
    assert_eq!(summary(&conn), [("2E".to_string(), 0), ("10A".to_string(), 0), ("PC".to_string(), 0)], "listed fractions show with 0, in natural order");
    create(&conn, &plan, "10a").unwrap();
    create(&conn, &plan, "10A").unwrap();
    create(&conn, &plan, "PC").unwrap();
    assert_eq!(summary(&conn), [("2E".to_string(), 0), ("10A".to_string(), 2), ("PC".to_string(), 1)], "no blank row while there are none");
    create(&conn, &plan, "").unwrap();
    let blank = create(&conn, &plan, "").unwrap();
    assert_eq!(summary(&conn)[0], (String::new(), 2), "the blank fraction comes first");
    // A resolved observation is not counted.
    conn.execute("UPDATE observation SET resolved_at = '2026-11-01T00:00:00.000Z' WHERE id = ?1", [&blank.id]).unwrap();
    assert_eq!(summary(&conn)[0], (String::new(), 1));
    // Another project's observations never leak in.
    let other = projects::create(&conn, "Other", "").unwrap();
    assert!(fractions::summary(&conn, &other.id).unwrap().is_empty());
}

#[test]
fn fraction_codes_are_case_insensitive_and_stored_canonically() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, plan) = setup_fraction_scope(dir.path());
    let first = create(&conn, &plan, "pc").unwrap();
    let second = create(&conn, &plan, "PC").unwrap();
    assert_eq!((first.display_ref.as_str(), second.display_ref.as_str()), ("LAM-pc-01", "LAM-pc-02"));
    assert_eq!((first.fraction.as_str(), second.fraction.as_str()), ("pc", "pc"), "the typed text is never stored");
    assert_eq!(fractions::list(&conn, &plan.project_id).unwrap().len(), 1, "one fraction row");
    // Duplicate numbers in one fraction are refused by the DB whatever the case.
    assert!(common::insert_observation_in(&conn, "dup", &plan.project_id, &plan.id, "Pc", 1, None).is_err());
}

#[test]
fn cancelled_draft_consumes_no_number() {
    // A draft is UI state only: cancelling it never reaches the core. The next save after a
    // cancelled draft therefore continues without a gap.
    let dir = tempfile::tempdir().unwrap();
    let (conn, plan) = setup(dir.path());
    assert_eq!(create(&conn, &plan, "").unwrap().seq, 1);
    // [draft placed, then cancelled: no core call]
    assert_eq!(next_seq(&conn, &plan.project_id), 2);
    assert_eq!(create(&conn, &plan, "").unwrap().seq, 2);
}

#[test]
fn invalid_input_is_rejected_without_side_effects() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, plan) = setup(dir.path());
    for (x, y) in [(-0.01, 0.5), (0.5, 1.01), (f64::NAN, 0.5), (f64::INFINITY, 0.0)] {
        let err = observations::create_observation(&conn, dir.path(), &plan.id, x, y, "", "", &common::one_photo(&conn)).unwrap_err();
        assert!(matches!(err, CoreError::Validation(_)), "{x},{y}: {err}");
    }
    assert!(matches!(create(&conn, &plan, "a b"), Err(CoreError::InvalidCode(CodeProblem::InvalidChar))), "bad fraction code");
    assert!(matches!(create(&conn, &plan, &"a".repeat(17)), Err(CoreError::InvalidCode(CodeProblem::TooLong { max: 16 }))), "fraction code too long");
    assert_eq!(next_seq(&conn, &plan.project_id), 1);
    assert!(fractions::list(&conn, &plan.project_id).unwrap().is_empty());
    assert!(matches!(observations::create_observation(&conn, dir.path(), "missing", 0.5, 0.5, "", "", &common::one_photo(&conn)), Err(CoreError::NotFound)));
    let pin = create(&conn, &plan, "").unwrap();
    assert!(matches!(observations::move_pin(&conn, &pin.id, 2.0, 0.5), Err(CoreError::Validation(_))));
    assert_eq!(observations::get(&conn, &pin.id).unwrap().x_norm, 0.5);
}

#[test]
fn failed_insert_rolls_back_counter_and_new_fraction() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, plan) = setup_fraction_scope(dir.path());
    conn.execute_batch(
        "CREATE TEMP TRIGGER fail_insert BEFORE INSERT ON observation BEGIN SELECT RAISE(ABORT, 'boom'); END;",
    )
    .unwrap();
    assert!(matches!(create(&conn, &plan, "A"), Err(CoreError::Db(_))));
    assert!(fractions::list(&conn, &plan.project_id).unwrap().is_empty(), "fraction added in the same transaction is gone");
    conn.execute_batch("DROP TRIGGER fail_insert;").unwrap();
    assert_eq!(create(&conn, &plan, "A").unwrap().display_ref, "LAM-A-01");
    assert_eq!(fractions::list(&conn, &plan.project_id).unwrap()[0].next_seq, 2);
}

#[test]
fn numbers_never_collide_with_existing_ones() {
    // A seq edited upwards (M5) or an imported row must not make the next save fail on
    // UNIQUE(project_id, seq_key, seq) — in either scope.
    let dir = tempfile::tempdir().unwrap();
    let (conn, plan) = setup(dir.path());
    let pin = create(&conn, &plan, "").unwrap();
    conn.execute("UPDATE observation SET seq = 7 WHERE id = ?1", [&pin.id]).unwrap();
    assert_eq!(create(&conn, &plan, "").unwrap().seq, 8);
    assert_eq!(next_seq(&conn, &plan.project_id), 9);

    let dir2 = tempfile::tempdir().unwrap();
    let (conn, plan) = setup_fraction_scope(dir2.path());
    let a = create(&conn, &plan, "A").unwrap();
    conn.execute("UPDATE observation SET seq = 5 WHERE id = ?1", [&a.id]).unwrap();
    assert_eq!(create(&conn, &plan, "A").unwrap().seq, 6);
    assert_eq!(create(&conn, &plan, "B").unwrap().seq, 1, "other fractions unaffected");
}

#[test]
fn deleted_numbers_are_not_reused_once_frozen_in_either_scope() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let (conn, plan) = setup(data);
    let a = create(&conn, &plan, "").unwrap();
    let b = create(&conn, &plan, "").unwrap();
    freeze(&conn, &plan.project_id, &[""]);
    let moved = observations::move_pin(&conn, &a.id, 0.9, 0.8).unwrap();
    assert_eq!((moved.x_norm, moved.y_norm, moved.seq), (0.9, 0.8, 1));
    assert!(moved.updated_at >= a.updated_at);
    // The plan cannot be deleted while it has pins.
    assert!(matches!(plans::delete(&conn, data, &plan.id), Err(CoreError::PlanHasObservations { count: 2 })));
    observations::delete_pin(&conn, &common::data_dir_of(&conn), &b.id).unwrap();
    assert!(matches!(observations::delete_pin(&conn, &common::data_dir_of(&conn), &b.id), Err(CoreError::NotFound)));
    assert!(matches!(observations::move_pin(&conn, &b.id, 0.5, 0.5), Err(CoreError::NotFound)));
    assert_eq!(create(&conn, &plan, "").unwrap().seq, 3);

    let dir2 = tempfile::tempdir().unwrap();
    let (conn, plan) = setup_fraction_scope(dir2.path());
    let a1 = create(&conn, &plan, "A").unwrap();
    freeze(&conn, &plan.project_id, &["A"]);
    observations::delete_pin(&conn, &common::data_dir_of(&conn), &a1.id).unwrap();
    assert_eq!(create(&conn, &plan, "A").unwrap().display_ref, "LAM-A-02");
    // Deleting every observation does not reset anything either.
    for o in observations::list_for_plan(&conn, &plan.id).unwrap() {
        observations::delete_pin(&conn, &common::data_dir_of(&conn), &o.id).unwrap();
    }
    assert_eq!(create(&conn, &plan, "A").unwrap().display_ref, "LAM-A-03");
}

#[test]
fn fraction_delete_only_when_it_never_issued_a_number() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, plan) = setup_fraction_scope(dir.path());
    let a1 = create(&conn, &plan, "A").unwrap();
    let a = fractions::find(&conn, &plan.project_id, "a").unwrap().unwrap();
    assert!(matches!(fractions::delete(&conn, &a.id), Err(CoreError::FractionInUse { count: 1 })));
    freeze(&conn, &plan.project_id, &["A"]);
    observations::delete_pin(&conn, &common::data_dir_of(&conn), &a1.id).unwrap();
    assert!(matches!(fractions::delete(&conn, &a.id), Err(CoreError::FractionInUse { count: 0 })), "issued a frozen number once");
    assert_eq!(create(&conn, &plan, "A").unwrap().display_ref, "LAM-A-02");
    // Before any report the number was only provisional: deleting its one observation returns
    // the counter to 1, and the fraction can go (D-031, the same rule as the scope lock).
    let b1 = create(&conn, &plan, "B").unwrap();
    let b = fractions::find(&conn, &plan.project_id, "B").unwrap().unwrap();
    observations::delete_pin(&conn, &common::data_dir_of(&conn), &b1.id).unwrap();
    fractions::delete(&conn, &b.id).unwrap();
    // A fraction added from settings and never used can go.
    let unused = fractions::add(&conn, &plan.project_id, "Z").unwrap();
    fractions::delete(&conn, &unused.id).unwrap();
    assert!(matches!(fractions::delete(&conn, &unused.id), Err(CoreError::NotFound)));
    assert!(matches!(fractions::add(&conn, "missing", "Z"), Err(CoreError::NotFound)));
    assert!(matches!(fractions::add(&conn, &plan.project_id, ""), Err(CoreError::Validation(_))));
    // In project scope an observation that merely uses the fraction also blocks the delete.
    let dir2 = tempfile::tempdir().unwrap();
    let (conn, plan) = setup(dir2.path());
    create(&conn, &plan, "B").unwrap();
    let b = fractions::find(&conn, &plan.project_id, "B").unwrap().unwrap();
    assert_eq!(b.next_seq, 1);
    assert!(matches!(fractions::delete(&conn, &b.id), Err(CoreError::FractionInUse { count: 1 })));
}

#[test]
fn scope_locks_once_a_number_was_issued() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, plan) = setup(dir.path());
    let pid = plan.project_id.clone();
    // Free to change while nothing was issued, even with fractions in the list.
    fractions::add(&conn, &pid, "A").unwrap();
    let p = projects::update_ref_settings(&conn, &pid, "lam", TEMPLATE, Scope::Fraction).unwrap();
    assert_eq!((p.seq_scope, p.scope_locked, p.code.as_str()), (Scope::Fraction, false, "lam"));
    let p = projects::update_ref_settings(&conn, &pid, "LAM", TEMPLATE, Scope::Project).unwrap();
    assert_eq!((p.seq_scope, p.scope_locked), (Scope::Project, false));
    // The template must fit the scope, and the code is validated.
    assert!(matches!(
        projects::update_ref_settings(&conn, &pid, "LAM", "{PROJ}-{SEQ:2}", Scope::Fraction),
        Err(CoreError::InvalidTemplate(_))
    ));
    assert!(matches!(projects::update_ref_settings(&conn, &pid, "L M", TEMPLATE, Scope::Project), Err(CoreError::InvalidCode(CodeProblem::InvalidChar))));
    assert!(matches!(projects::update_ref_settings(&conn, "missing", "", TEMPLATE, Scope::Project), Err(CoreError::NotFound)));

    let only = create(&conn, &plan, "").unwrap();
    let p = projects::get(&conn, &pid).unwrap();
    assert!(p.scope_locked);
    assert_eq!(p.observation_count, 1);
    assert!(matches!(
        projects::update_ref_settings(&conn, &pid, "LAM", TEMPLATE, Scope::Fraction),
        Err(CoreError::ScopeLocked)
    ));
    // Code and template still change under a lock; only the scope is fixed.
    let p = projects::update_ref_settings(&conn, &pid, "OBR", "{PROJ}#{SEQ:3}", Scope::Project).unwrap();
    assert_eq!(p.code, "OBR");
    assert_eq!(observations::get(&conn, &only.id).unwrap().display_ref, "OBR#001");
    // Before any report, deleting the only observation renumbers the counter back to 1: nothing
    // is numbered and nothing was reported, so the scope can change again (decision 3, D-031).
    observations::delete_pin(&conn, &common::data_dir_of(&conn), &only.id).unwrap();
    let p = projects::get(&conn, &pid).unwrap();
    assert!((p.scope_locked, p.numbers_frozen, p.observation_count, p.next_seq) == (false, false, 0, 1));
    // After a report the lock is for good: a frozen counter never goes back. `numbers_frozen`
    // tells the settings text which case it is (review of PR 12, finding 4).
    let again = create(&conn, &plan, "").unwrap();
    assert!((projects::get(&conn, &pid).unwrap().scope_locked, projects::get(&conn, &pid).unwrap().numbers_frozen) == (true, false));
    freeze(&conn, &pid, &[""]);
    assert!(projects::get(&conn, &pid).unwrap().numbers_frozen);
    observations::delete_pin(&conn, &common::data_dir_of(&conn), &again.id).unwrap();
    let p = projects::get(&conn, &pid).unwrap();
    assert!((p.scope_locked, p.numbers_frozen, p.observation_count) == (true, true, 0));
    assert!(matches!(
        projects::update_ref_settings(&conn, &pid, "OBR", TEMPLATE, Scope::Fraction),
        Err(CoreError::ScopeLocked)
    ));

    // Same in fraction scope: the fraction counter locks it while it is past 1.
    let dir2 = tempfile::tempdir().unwrap();
    let (conn, plan) = setup_fraction_scope(dir2.path());
    let a1 = create(&conn, &plan, "A").unwrap();
    let a2 = create(&conn, &plan, "A").unwrap();
    observations::delete_pin(&conn, &common::data_dir_of(&conn), &a1.id).unwrap();
    assert!(projects::get(&conn, &plan.project_id).unwrap().scope_locked, "A-01 is still issued");
    observations::delete_pin(&conn, &common::data_dir_of(&conn), &a2.id).unwrap();
    assert!(!projects::get(&conn, &plan.project_id).unwrap().scope_locked);
    let a = create(&conn, &plan, "A").unwrap();
    freeze(&conn, &plan.project_id, &["A"]);
    observations::delete_pin(&conn, &common::data_dir_of(&conn), &a.id).unwrap();
    assert!(projects::get(&conn, &plan.project_id).unwrap().scope_locked);
}

#[test]
fn preview_matches_the_next_assigned_ref() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, plan) = setup(dir.path());
    let pid = plan.project_id.clone();
    let preview = |code: &str, template: &str, scope: Scope, fraction: &str| projects::preview_ref(&conn, &pid, code, template, scope, fraction);
    assert_eq!(preview("LAM", TEMPLATE, Scope::Project, "").unwrap(), "LAM-01");
    assert_eq!(preview("LAM", TEMPLATE, Scope::Project, "A").unwrap(), "LAM-A-01");
    assert_eq!(preview("", "{SEQ:3}", Scope::Project, "").unwrap(), "001");
    assert_eq!(next_seq(&conn, &pid), 1, "nothing written");
    assert!(matches!(preview("LAM", "{PROJ}-{SEQ:2}", Scope::Fraction, "A"), Err(CoreError::InvalidTemplate(_))));
    assert_eq!(preview("LAM", TEMPLATE, Scope::Fraction, "").unwrap(), "LAM-01", "a blank fraction has its own sequence (D-030)");
    assert_eq!(preview("LAM", TEMPLATE, Scope::Fraction, "A").unwrap(), "LAM-A-01", "fraction need not exist yet");
    create(&conn, &plan, "").unwrap();
    create(&conn, &plan, "").unwrap();
    assert_eq!(preview("LAM", TEMPLATE, Scope::Project, "").unwrap(), "LAM-03");
    assert_eq!(create(&conn, &plan, "").unwrap().seq, 3);

    let dir2 = tempfile::tempdir().unwrap();
    let (conn, plan) = setup_fraction_scope(dir2.path());
    create(&conn, &plan, "A").unwrap();
    assert_eq!(projects::preview_ref(&conn, &plan.project_id, "LAM", TEMPLATE, Scope::Fraction, "a").unwrap(), "LAM-A-02", "stored spelling");
    assert_eq!(projects::preview_ref(&conn, &plan.project_id, "LAM", TEMPLATE, Scope::Fraction, "PC").unwrap(), "LAM-PC-01");
}

#[test]
fn fraction_codes_fold_case_beyond_ascii() {
    // SQLite NOCASE folds ASCII only; the core compares Unicode-case-insensitively in Rust.
    let dir = tempfile::tempdir().unwrap();
    let (conn, plan) = setup_fraction_scope(dir.path());
    let first = create(&conn, &plan, "Ático").unwrap();
    let second = create(&conn, &plan, "ático").unwrap();
    assert_eq!((first.display_ref.as_str(), second.display_ref.as_str()), ("LAM-Ático-01", "LAM-Ático-02"));
    assert_eq!(second.fraction, "Ático", "stored canonical spelling");
    assert_eq!(fractions::add(&conn, &plan.project_id, "ÁTICO").unwrap().code, "Ático");
    assert_eq!(fractions::list(&conn, &plan.project_id).unwrap().len(), 1, "one fraction row");
    assert_eq!(
        projects::preview_ref(&conn, &plan.project_id, "LAM", TEMPLATE, Scope::Fraction, "ÁTICO").unwrap(),
        "LAM-Ático-03"
    );
}

#[test]
fn open_observations_of_a_project_list_newest_first() {
    // Report order (client 2026-10-01): by creation time, descending, across all plans of the
    // project; resolved ones are left out; ids (UUID v7) break ties inside one millisecond.
    let dir = tempfile::tempdir().unwrap();
    let (conn, plan) = setup(dir.path());
    let staged = plans::stage(dir.path(), Cursor::new(pdf::make_pdf(&[(841.89, 595.28)], 0))).unwrap();
    let plan2 = plans::import(&conn, dir.path(), &plan.project_id, &staged.token, "A4").unwrap();
    let first = create(&conn, &plan, "").unwrap();
    let second = create(&conn, &plan2, "").unwrap();
    let third = create(&conn, &plan, "").unwrap();
    let ids = |conn: &Connection| -> Vec<String> {
        observations::list_open_for_project(conn, &plan.project_id).unwrap().into_iter().map(|o| o.id).collect()
    };
    assert_eq!(ids(&conn), [third.id.clone(), second.id.clone(), first.id.clone()]);
    conn.execute("UPDATE observation SET resolved_at = '2026-10-12T10:00:00.000Z' WHERE id = ?1", [&second.id]).unwrap();
    assert_eq!(ids(&conn), [third.id.clone(), first.id.clone()]);
    assert!(ids(&conn).iter().all(|id| id != &plan2.id));
    assert!(observations::list_open_for_project(&conn, "missing").unwrap().is_empty());
}

#[test]
fn ref_settings_are_trimmed_once_and_stored_as_validated() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, plan) = setup(dir.path());
    let pid = plan.project_id.clone();
    let p = projects::update_ref_settings(&conn, &pid, " LAM ", "  {PROJ}-{SEQ:2}  ", Scope::Project).unwrap();
    assert_eq!((p.code.as_str(), p.ref_template.as_str()), ("LAM", "{PROJ}-{SEQ:2}"));
    let preview = projects::preview_ref(&conn, &pid, " LAM ", "  {PROJ}-{SEQ:2}  ", Scope::Project, "").unwrap();
    assert_eq!(preview, "LAM-01");
    assert_eq!(create(&conn, &plan, "").unwrap().display_ref, "LAM-01", "preview and stored value agree");
    assert!(matches!(projects::update_ref_settings(&conn, &pid, "LAM", "   ", Scope::Project), Err(CoreError::InvalidTemplate(_))));
}

/// D-036: the app closed between the save and the page clearing the sheet's draft brought the sheet
/// back, ready to be saved a second time. The draft now goes in the save's own transaction: gone with a
/// save that worked, still there after one that did not.
#[test]
fn saving_the_sheet_forgets_its_draft_and_a_failed_save_keeps_it() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, plan) = setup(dir.path());
    let store = || settings::set(&conn, settings::SHEET_DRAFT, "{the sheet}").unwrap();
    let draft = || settings::get(&conn, settings::SHEET_DRAFT).unwrap();
    settings::set(&conn, settings::LANGUAGE, "pt").unwrap();
    common::ensure_visit(&conn, &plan.project_id);

    store();
    let gone = checkflat_core::photos::PhotoInput { token: checkflat_core::ids::new_id(), taken_at: String::new(), annotation: None };
    assert!(matches!(common::create_observation(&conn, dir.path(), &plan.id, 0.5, 0.5, "", "", std::slice::from_ref(&gone)), Err(CoreError::NotFound)));
    assert_eq!(draft().as_deref(), Some("{the sheet}"), "nothing was saved: the input is still there to restore");
    let saved = create(&conn, &plan, "").unwrap();
    assert_eq!(draft(), None);

    store();
    assert!(observations::update_observation(&conn, dir.path(), &saved.id, "x", &[gone], &[], &[]).is_err());
    assert_eq!(draft().as_deref(), Some("{the sheet}"));
    observations::update_observation(&conn, dir.path(), &saved.id, "x", &[], &[], &[]).unwrap();
    assert_eq!(draft(), None);
    assert_eq!(settings::get(&conn, settings::LANGUAGE).unwrap().as_deref(), Some("pt"), "only the draft goes");
}
