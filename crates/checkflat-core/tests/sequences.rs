//! Sprint 7b (D-031): gapless renumbering after a delete until a sequence is frozen, the freeze
//! itself, and what the delete confirmation is told. The freeze by a generated report (`collect`)
//! is tested in the report crate (`tests/freeze.rs`).
mod common;

use std::collections::HashMap;
use std::io::Cursor;
use std::path::Path;

use checkflat_core::models::{Observation, Plan};
use checkflat_core::refs::Scope;
use checkflat_core::repo::sequences::{self, FreezeSource};
use checkflat_core::repo::{fractions, observations, plans, projects};
use checkflat_core::rusqlite::Connection;
use checkflat_core::{db, pdf, CoreError};

const TEMPLATE: &str = "{PROJ}-{FRAC}-{SEQ:2}";

fn plan(conn: &Connection, data: &Path, project_id: &str, title: &str) -> Plan {
    let staged = plans::stage(data, Cursor::new(pdf::make_pdf(&[(2384.0, 1684.0)], 0))).unwrap();
    plans::import(conn, data, project_id, &staged.token, title).unwrap()
}

/// A project with code `LAM` in `scope` and two plans.
fn setup(data: &Path, scope: Scope) -> (Connection, String, Plan, Plan) {
    let conn = db::open(&data.join("checkflat.db")).unwrap().conn;
    let pid = projects::create(&conn, "P", "").unwrap().id;
    projects::update_ref_settings(&conn, &pid, "LAM", TEMPLATE, scope).unwrap();
    let one = plan(&conn, data, &pid, "Piso 1");
    let two = plan(&conn, data, &pid, "Piso 2");
    (conn, pid, one, two)
}

fn create(conn: &Connection, plan: &Plan, fraction: &str) -> Observation {
    common::create_observation(conn, &common::data_dir_of(conn), &plan.id, 0.5, 0.5, fraction, "", &common::one_photo(conn)).unwrap()
}

fn delete(conn: &Connection, o: &Observation) {
    observations::delete_pin(conn, &common::data_dir_of(conn), &o.id).unwrap();
}

/// Current ref of each observation, by id.
fn refs(conn: &Connection, plans: &[&Plan]) -> HashMap<String, String> {
    plans.iter().flat_map(|p| observations::list_for_plan(conn, &p.id).unwrap()).map(|o| (o.id, o.display_ref)).collect()
}

fn ref_of(conn: &Connection, o: &Observation) -> String {
    observations::get(conn, &o.id).unwrap().display_ref
}

fn freeze(conn: &Connection, pid: &str, keys: &[&str]) {
    sequences::freeze(conn, pid, keys.iter().copied(), FreezeSource::Report).unwrap();
}

#[test]
fn per_project_a_delete_renumbers_the_rest_across_plans_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, pid, one, two) = setup(dir.path(), Scope::Project);
    // 01 and 03 on plan 1, 02, 04 and 05 on plan 2; 04 with a fraction (it shares the sequence).
    let o: Vec<Observation> = vec![create(&conn, &one, ""), create(&conn, &two, ""), create(&conn, &one, ""), create(&conn, &two, "A"), create(&conn, &two, "")];
    assert!(o.iter().all(|x| x.provisional));
    let photo = common::data_dir_of(&conn).join(checkflat_core::repo::photos::list_for_observation(&conn, &o[1].id).unwrap()[0].file_path.as_str());
    assert!(photo.exists());

    delete(&conn, &o[1]);
    let now = refs(&conn, &[&one, &two]);
    assert_eq!(now.len(), 4);
    assert_eq!(
        [&o[0], &o[2], &o[3], &o[4]].map(|x| now[&x.id].as_str()),
        ["LAM-01", "LAM-02", "LAM-A-03", "LAM-04"],
        "creation order kept, no gap"
    );
    assert!(!photo.exists(), "the deleted observation's photo file went after the commit");
    // Only the rows that moved changed.
    assert_eq!(observations::get(&conn, &o[0].id).unwrap().updated_at, o[0].updated_at);
    assert!(observations::get(&conn, &o[2].id).unwrap().updated_at >= o[2].updated_at);
    // The counter follows: the next number closes the sequence, no gap.
    assert_eq!(projects::get(&conn, &pid).unwrap().next_seq, 5);
    assert_eq!(create(&conn, &one, "").display_ref, "LAM-05");
}

#[test]
fn per_fraction_only_the_deleted_observations_sequence_moves() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, pid, one, two) = setup(dir.path(), Scope::Fraction);
    let a: Vec<Observation> = vec![create(&conn, &one, "A"), create(&conn, &two, "A"), create(&conn, &one, "A")];
    let b: Vec<Observation> = vec![create(&conn, &two, "B"), create(&conn, &one, "B")];
    let n: Vec<Observation> = vec![create(&conn, &one, ""), create(&conn, &two, "")];
    let before = refs(&conn, &[&one, &two]);

    delete(&conn, &a[0]);
    assert_eq!((ref_of(&conn, &a[1]), ref_of(&conn, &a[2])), ("LAM-A-01".into(), "LAM-A-02".into()));
    for x in b.iter().chain(&n) {
        assert_eq!(ref_of(&conn, x), before[&x.id], "other sequences untouched");
    }
    assert_eq!(fractions::find(&conn, &pid, "A").unwrap().unwrap().next_seq, 3);
    assert_eq!(projects::get(&conn, &pid).unwrap().next_seq, 3, "the blank counter untouched");

    // The blank sequence renumbers on its own, on the project counter (D-030).
    delete(&conn, &n[0]);
    assert_eq!(ref_of(&conn, &n[1]), "LAM-01");
    assert_eq!(projects::get(&conn, &pid).unwrap().next_seq, 2);
    assert_eq!(ref_of(&conn, &a[1]), "LAM-A-01");

    // Deleting the last number of a sequence issues it again next time.
    delete(&conn, &b[1]);
    assert_eq!(fractions::find(&conn, &pid, "B").unwrap().unwrap().next_seq, 2);
    assert_eq!(create(&conn, &two, "B").display_ref, "LAM-B-02");
}

#[test]
fn a_frozen_sequence_keeps_its_gaps_and_counter() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, pid, one, _) = setup(dir.path(), Scope::Fraction);
    let a: Vec<Observation> = (0..3).map(|_| create(&conn, &one, "A")).collect();
    let b: Vec<Observation> = (0..2).map(|_| create(&conn, &one, "B")).collect();
    freeze(&conn, &pid, &["A"]);
    assert!(!observations::get(&conn, &a[0].id).unwrap().provisional);
    assert!(observations::get(&conn, &b[0].id).unwrap().provisional, "B was not in the report");

    delete(&conn, &a[1]);
    assert_eq!((ref_of(&conn, &a[0]), ref_of(&conn, &a[2])), ("LAM-A-01".into(), "LAM-A-03".into()));
    assert_eq!(fractions::find(&conn, &pid, "A").unwrap().unwrap().next_seq, 4);
    delete(&conn, &a[2]);
    assert_eq!(create(&conn, &one, "A").display_ref, "LAM-A-04", "a frozen number is never reused");
    // B still renumbers.
    delete(&conn, &b[0]);
    assert_eq!(ref_of(&conn, &b[1]), "LAM-B-01");
}

#[test]
fn a_freeze_is_durable_and_only_the_project_delete_removes_it() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, pid, one, _) = setup(dir.path(), Scope::Project);
    let x = create(&conn, &one, "");
    freeze(&conn, &pid, &[""]);
    let first: String = conn.query_row("SELECT frozen_at FROM sequence_freeze", [], |r| r.get(0)).unwrap();
    // A second report keeps the first freeze's time.
    assert_eq!(sequences::freeze(&conn, &pid, [""], FreezeSource::Report).unwrap(), 0);
    let again: String = conn.query_row("SELECT frozen_at FROM sequence_freeze", [], |r| r.get(0)).unwrap();
    assert_eq!(first, again);
    drop(conn);
    let conn = db::open(&dir.path().join("checkflat.db")).unwrap().conn;
    assert!(sequences::is_frozen(&conn, &pid, "").unwrap());
    assert!(!observations::get(&conn, &x.id).unwrap().provisional);
    projects::delete(&conn, dir.path(), &pid).unwrap();
    assert_eq!(common::count(&conn, "sequence_freeze"), 0);
}

/// Martín's addition: fraction codes in mixed case. The freeze key compares like the sequence's
/// UNIQUE (`NOCASE`): a key frozen as `a` is the `A` sequence, and the two never make two rows.
#[test]
fn mixed_case_fraction_codes_are_one_sequence_for_the_freeze() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, pid, one, _) = setup(dir.path(), Scope::Fraction);
    // `a` typed first is the canonical spelling; `A` typed later is the same fraction.
    let x1 = create(&conn, &one, "a");
    let x2 = create(&conn, &one, "A");
    let x3 = create(&conn, &one, "a");
    assert_eq!([&x1, &x2, &x3].map(|x| x.display_ref.as_str()), ["LAM-a-01", "LAM-a-02", "LAM-a-03"]);
    // Frozen under the other spelling.
    freeze(&conn, &pid, &["A"]);
    assert!(sequences::is_frozen(&conn, &pid, "a").unwrap());
    assert!(!observations::get(&conn, &x1.id).unwrap().provisional);
    assert_eq!(sequences::freeze(&conn, &pid, ["a", "A"], FreezeSource::Report).unwrap(), 0, "one row per sequence");
    assert_eq!(common::count(&conn, "sequence_freeze"), 1);
    delete(&conn, &x2);
    assert_eq!(ref_of(&conn, &x3), "LAM-a-03", "frozen: the gap stays");

    // Rows that carry another spelling than the list (an import) are the same sequence too.
    let dir2 = tempfile::tempdir().unwrap();
    let (conn, pid, one, _) = setup(dir2.path(), Scope::Fraction);
    fractions::add(&conn, &pid, "B").unwrap();
    common::insert_observation_in(&conn, "b1", &pid, &one.id, "b", 1, None).unwrap();
    common::insert_observation_in(&conn, "b2", &pid, &one.id, "b", 2, None).unwrap();
    assert!(common::insert_observation_in(&conn, "dup", &pid, &one.id, "B", 2, None).is_err(), "the UNIQUE is NOCASE");
    freeze(&conn, &pid, &["B"]);
    assert!(!observations::get(&conn, "b2").unwrap().provisional);
    observations::delete_pin(&conn, dir2.path(), "b1").unwrap();
    assert_eq!(observations::get(&conn, "b2").unwrap().seq, 2);
}

/// 30 numbers, the first deleted: every row moves down one. SQLite checks the UNIQUE per row, so
/// this pins the ascending order of the shift.
#[test]
fn a_long_sequence_renumbers_without_hitting_the_unique() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, pid, one, _) = setup(dir.path(), Scope::Project);
    for i in 1..=30 {
        common::insert_observation(&conn, &format!("o{i:02}"), &pid, &one.id, i, None).unwrap();
    }
    conn.execute("UPDATE project SET next_seq = 31 WHERE id = ?1", [&pid]).unwrap();
    observations::delete_pin(&conn, dir.path(), "o01").unwrap();
    for i in 2..=30 {
        assert_eq!(observations::get(&conn, &format!("o{i:02}")).unwrap().seq, i - 1, "o{i:02}");
    }
    assert_eq!(projects::get(&conn, &pid).unwrap().next_seq, 30);
    // An older gap (here 29 → 31 after a direct edit) is closed by the next renumber too.
    conn.execute("UPDATE observation SET seq = 31 WHERE id = 'o30'", []).unwrap();
    observations::delete_pin(&conn, dir.path(), "o02").unwrap();
    assert_eq!(observations::get(&conn, "o30").unwrap().seq, 28);
    assert_eq!(observations::get(&conn, "o29").unwrap().seq, 27);
}

#[test]
fn delete_effect_tells_what_a_delete_would_do() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, pid, one, two) = setup(dir.path(), Scope::Fraction);
    let a: Vec<Observation> = vec![create(&conn, &one, "A"), create(&conn, &two, "A"), create(&conn, &one, "A")];
    create(&conn, &one, "B");
    let e = observations::delete_effect(&conn, &a[0].id).unwrap();
    assert_eq!((e.display_ref.as_str(), e.provisional, e.after, e.next_ref.as_deref()), ("LAM-A-01", true, 2, Some("LAM-A-02")));
    assert_eq!(e.next_new_ref.as_deref(), Some("LAM-A-01"));
    let e = observations::delete_effect(&conn, &a[2].id).unwrap();
    assert_eq!((e.provisional, e.after, e.next_ref, e.next_new_ref, e.reissued_seq), (true, 0, None, None, Some(3)));
    freeze(&conn, &pid, &["A"]);
    let e = observations::delete_effect(&conn, &a[1].id).unwrap();
    assert_eq!((e.provisional, e.after, e.next_ref.as_deref()), (false, 1, Some("LAM-A-03")));
    assert_eq!(e.next_new_ref.as_deref(), Some("LAM-A-03"), "frozen: nothing moves");
    assert_eq!(e.reissued_seq, None);
    // The effect names nothing it does not do: the delete matches it.
    delete(&conn, &a[1]);
    assert_eq!(ref_of(&conn, &a[2]), "LAM-A-03");
    assert!(matches!(observations::delete_effect(&conn, &a[1].id), Err(CoreError::NotFound)));
    assert!(matches!(observations::delete_pin(&conn, dir.path(), &a[1].id), Err(CoreError::NotFound)));
}

/// Review of PR 12, finding 1: under per-project numbering one sequence holds several fractions,
/// so the next observation keeps its own fraction and only takes the number. The effect names its
/// new ref as the delete then renders it.
#[test]
fn delete_effect_names_the_next_ref_with_its_own_fraction() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, _, one, two) = setup(dir.path(), Scope::Project);
    let o: Vec<Observation> = vec![create(&conn, &one, ""), create(&conn, &two, ""), create(&conn, &one, ""), create(&conn, &two, "A"), create(&conn, &one, "B")];
    assert_eq!(o.iter().map(|x| x.display_ref.as_str()).collect::<Vec<_>>(), ["LAM-01", "LAM-02", "LAM-03", "LAM-A-04", "LAM-B-05"]);

    let e = observations::delete_effect(&conn, &o[2].id).unwrap();
    assert_eq!((e.display_ref.as_str(), e.next_ref.as_deref(), e.next_new_ref.as_deref()), ("LAM-03", Some("LAM-A-04"), Some("LAM-A-03")));
    delete(&conn, &o[2]);
    assert_eq!(ref_of(&conn, &o[3]), "LAM-A-03", "the delete does what the effect said");

    // From a fraction to another: LAM-A-03 deleted, LAM-B-04 becomes LAM-B-03.
    let e = observations::delete_effect(&conn, &o[3].id).unwrap();
    assert_eq!((e.next_ref.as_deref(), e.next_new_ref.as_deref()), (Some("LAM-B-04"), Some("LAM-B-03")));
    delete(&conn, &o[3]);
    assert_eq!(ref_of(&conn, &o[4]), "LAM-B-03");
}

/// Review of PR 12, finding 2: deleting the last provisional number gives that number back to the
/// sequence, not the ref (the next observation's fraction decides it). A frozen last number is
/// not given back; an older gap lowers the number.
#[test]
fn delete_effect_of_the_last_number_names_the_number_given_back() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, pid, one, _) = setup(dir.path(), Scope::Project);
    let o: Vec<Observation> = vec![create(&conn, &one, ""), create(&conn, &one, ""), create(&conn, &one, "A")];
    let e = observations::delete_effect(&conn, &o[2].id).unwrap();
    assert_eq!((e.display_ref.as_str(), e.after, e.reissued_seq), ("LAM-A-03", 0, Some(3)));
    delete(&conn, &o[2]);
    assert_eq!(create(&conn, &one, "").display_ref, "LAM-03", "number 3 back, with the new observation's fraction");

    // An older gap (02 edited to 05): the renumber closes it, so the number given back is 3.
    conn.execute("UPDATE observation SET seq = 5 WHERE id = ?1", [&o[1].id]).unwrap();
    let last = observations::list_for_plan(&conn, &one.id).unwrap().into_iter().max_by_key(|x| x.seq).unwrap();
    assert_eq!(last.id, o[1].id);
    assert_eq!(observations::delete_effect(&conn, &last.id).unwrap().reissued_seq, Some(3));
    delete(&conn, &last);
    assert_eq!(create(&conn, &one, "").display_ref, "LAM-03");

    freeze(&conn, &pid, &[""]);
    let last = observations::list_for_plan(&conn, &one.id).unwrap().into_iter().max_by_key(|x| x.seq).unwrap();
    assert_eq!(observations::delete_effect(&conn, &last.id).unwrap().reissued_seq, None, "frozen: never given back");
}

/// A delete is one transaction: if the renumber fails, the row is back and nothing moved.
#[test]
fn a_failed_renumber_rolls_the_delete_back() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, _, one, _) = setup(dir.path(), Scope::Project);
    let o: Vec<Observation> = (0..3).map(|_| create(&conn, &one, "")).collect();
    conn.execute_batch("CREATE TEMP TRIGGER fail_shift BEFORE UPDATE OF seq ON observation BEGIN SELECT RAISE(ABORT, 'boom'); END;").unwrap();
    assert!(matches!(observations::delete_pin(&conn, dir.path(), &o[0].id), Err(CoreError::Db(_))));
    conn.execute_batch("DROP TRIGGER fail_shift;").unwrap();
    assert_eq!(o.iter().map(|x| ref_of(&conn, x)).collect::<Vec<_>>(), ["LAM-01", "LAM-02", "LAM-03"]);
    assert_eq!(checkflat_core::repo::photos::list_for_observation(&conn, &o[0].id).unwrap().len(), 1, "photo row and file kept");
}

// ---- Codes that observations carry but the fraction list lacks (an import): D-030 finding 4, D-031 finding 8 ----

/// Observations `code`-01..n written past the app, with no fraction row, as an import could leave them.
fn unlisted(conn: &Connection, pid: &str, plan: &Plan, code: &str, n: i64) -> Vec<String> {
    (1..=n)
        .map(|seq| {
            let id = checkflat_core::ids::new_id();
            common::insert_observation_in(conn, &id, pid, &plan.id, code, seq, None).unwrap();
            id
        })
        .collect()
}

#[test]
fn a_frozen_sequence_with_no_fraction_row_never_gives_a_deleted_number_again() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, pid, one, _) = setup(dir.path(), Scope::Fraction);
    let ids = unlisted(&conn, &pid, &one, "D", 3);
    freeze(&conn, &pid, &["D"]);
    assert!(fractions::find(&conn, &pid, "D").unwrap().is_none());

    observations::delete_pin(&conn, dir.path(), &ids[2]).unwrap();
    assert_eq!(fractions::find(&conn, &pid, "D").unwrap().unwrap().next_seq, 4, "the row now holds the counter");
    assert_eq!(create(&conn, &one, "D").display_ref, "LAM-D-04");
}

#[test]
fn a_frozen_sequence_whose_counter_is_behind_its_numbers_is_covered_too() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, pid, one, _) = setup(dir.path(), Scope::Fraction);
    fractions::add(&conn, &pid, "D").unwrap(); // listed, counter 1
    let d = unlisted(&conn, &pid, &one, "D", 2);
    let blank = unlisted(&conn, &pid, &one, "", 2); // project.next_seq is 1
    freeze(&conn, &pid, &["D", ""]);
    observations::delete_pin(&conn, dir.path(), &d[1]).unwrap();
    observations::delete_pin(&conn, dir.path(), &blank[1]).unwrap();
    assert_eq!(create(&conn, &one, "D").seq, 3);
    assert_eq!(create(&conn, &one, "").seq, 3);
}

#[test]
fn a_new_fraction_row_starts_after_the_numbers_its_code_already_has_and_keeps_their_spelling() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, pid, one, _) = setup(dir.path(), Scope::Fraction);
    unlisted(&conn, &pid, &one, "Ático", 3);
    let f = fractions::add(&conn, &pid, "ático").unwrap();
    assert_eq!((f.code.as_str(), f.next_seq), ("Ático", 4));
    assert_eq!(fractions::add(&conn, &pid, "B").unwrap().next_seq, 1, "a code with no numbers starts at 1");
    assert_eq!(fractions::known(&conn, &pid, "Z").unwrap(), None);
}

#[test]
fn numbers_with_no_fraction_row_lock_the_scope() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, pid, one, _) = setup(dir.path(), Scope::Fraction);
    let change = |conn: &Connection| projects::update_ref_settings(conn, &pid, "LAM", TEMPLATE, Scope::Project);
    assert!(!projects::get(&conn, &pid).unwrap().scope_locked);
    let ids = unlisted(&conn, &pid, &one, "D", 1);
    assert!(projects::get(&conn, &pid).unwrap().scope_locked);
    assert!(matches!(change(&conn), Err(CoreError::ScopeLocked)));
    // Deleted before any report: the project counts as having no numbers (D-031).
    observations::delete_pin(&conn, dir.path(), &ids[0]).unwrap();
    assert!(!projects::get(&conn, &pid).unwrap().scope_locked);
    // A freeze alone locks: its numbers may be in a report.
    freeze(&conn, &pid, &["D"]);
    assert!(matches!(change(&conn), Err(CoreError::ScopeLocked)));
}
