//! Sprint 7b (D-031): a generated report freezes the numbering sequences it includes, in the
//! transaction of `collect` (Martín's decision 1), through `checkflat_core::repo::sequences`.
mod common;

use std::path::Path;

use checkflat_core::clock;
use checkflat_core::i18n::Lang;
use checkflat_core::models::Plan;
use checkflat_core::refs::{Scope, DEFAULT_TEMPLATE};
use checkflat_core::reports::{self, NewReport};
use checkflat_core::repo::{fractions, observations, projects, sequences};
use checkflat_core::rusqlite::Connection;
use checkflat_core::CoreError;
use checkflat_report::{collect, ReportError, ReportSource};

/// Project `LAM` in `scope`, one plan, observations in A (2), B (1) and the blank fraction (2),
/// and a fraction `C` in the list with none.
fn fixture(data: &Path, scope: Scope) -> (Connection, String, Plan) {
    let conn = common::open(data);
    let pid = common::project(&conn, "Obra", "");
    projects::update_ref_settings(&conn, &pid, "LAM", DEFAULT_TEMPLATE, scope).unwrap();
    let plan = common::plan(&conn, data, &pid, "Piso 1", common::A4);
    for f in ["A", "A", "B", "", ""] {
        common::observation_in(&conn, data, &plan, 0.5, 0.5, f, "", &[common::photo(data, 64, 48, "2026-12-14T10:00:00.000Z")]);
    }
    fractions::add(&conn, &pid, "C").unwrap();
    (conn, pid, plan)
}

fn run(conn: &Connection, data: &Path, pid: &str, selection: Option<&[&str]>) -> Result<ReportSource, ReportError> {
    let sel: Option<Vec<String>> = selection.map(|s| s.iter().map(|c| c.to_string()).collect());
    collect(conn, data, pid, Lang::Pt, "UTC", 0, sel.as_deref())
}

fn frozen(conn: &Connection, pid: &str) -> Vec<String> {
    sequences::frozen_keys(conn, pid).unwrap()
}

#[test]
fn a_report_on_some_fractions_freezes_only_their_sequences() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let (conn, pid, _) = fixture(data, Scope::Fraction);
    assert!(frozen(&conn, &pid).is_empty());

    let src = run(&conn, data, &pid, Some(&["A"])).unwrap();
    assert_eq!(src.observations.len(), 2);
    assert!(src.observations.iter().all(|(o, _)| !o.provisional));
    assert_eq!(frozen(&conn, &pid), ["A"]);
    // The blank fraction alone freezes only the blank sequence.
    run(&conn, data, &pid, Some(&[""])).unwrap();
    assert_eq!(frozen(&conn, &pid), ["", "A"]);
    // A fraction with no observations in the report has nothing printed and nothing to freeze.
    let src = run(&conn, data, &pid, Some(&["C"])).unwrap();
    assert!(src.observations.is_empty());
    assert_eq!(frozen(&conn, &pid), ["", "A"]);
    // B still renumbers; A does not.
    let b: Vec<_> = observations::list_open_for_project(&conn, &pid).unwrap().into_iter().filter(|o| o.fraction == "B").collect();
    assert!(b[0].provisional);
    run(&conn, data, &pid, None).unwrap();
    assert_eq!(frozen(&conn, &pid), ["", "A", "B"], "all fractions: every sequence with an observation");
    let sources: Vec<String> =
        conn.prepare("SELECT DISTINCT source FROM sequence_freeze").unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
    assert_eq!(sources, ["report"]);
}

#[test]
fn numbered_per_project_any_report_freezes_the_whole_project() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let (conn, pid, _) = fixture(data, Scope::Project);
    run(&conn, data, &pid, Some(&["B"])).unwrap();
    assert_eq!(frozen(&conn, &pid), [""]);
    assert!(observations::list_open_for_project(&conn, &pid).unwrap().iter().all(|o| !o.provisional));
}

#[test]
fn a_refused_selection_freezes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let (conn, pid, _) = fixture(data, Scope::Fraction);
    assert!(matches!(run(&conn, data, &pid, Some(&[])), Err(ReportError::Core(CoreError::Validation(_)))));
    assert!(matches!(run(&conn, data, &pid, Some(&["A", "Z"])), Err(ReportError::Core(CoreError::Validation(_)))));
    assert!(frozen(&conn, &pid).is_empty());
    // The connection is usable afterwards (the transaction was rolled back, not left open).
    run(&conn, data, &pid, Some(&["A"])).unwrap();
    assert_eq!(frozen(&conn, &pid), ["A"]);
}

/// The refs a report printed stay true: a delete after `collect` (during the render, or later)
/// leaves a gap instead of renumbering them, and deleting the report never unfreezes.
#[test]
fn printed_refs_survive_a_later_delete_and_the_reports_delete() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let (conn, pid, _) = fixture(data, Scope::Fraction);
    let src = run(&conn, data, &pid, Some(&["A"])).unwrap();
    let printed: Vec<(String, String)> = src.observations.iter().map(|(o, _)| (o.id.clone(), o.display_ref.clone())).collect();
    assert_eq!(printed.iter().map(|(_, r)| r.as_str()).collect::<Vec<_>>(), ["LAM-A-01", "LAM-A-02"]);

    // The report is stored, then deleted from the history.
    let new = NewReport { name: "Obra - A - 2026-12-14 - PT.pdf".into(), lang: "pt".into(), fractions: Some(vec!["A".into()]), visit: None, pages: 1, created_at: src.created_at.clone() };
    let (_, meta) = reports::write_report(data, &pid, &clock::now_compact(), b"%PDF-1.7\n%stub\n", new).unwrap();
    reports::delete(data, &data.join("share"), &pid, &meta.id).unwrap();
    assert!(reports::list(data, &pid).unwrap().is_empty());
    assert_eq!(frozen(&conn, &pid), ["A"], "deleting a report does not unfreeze");

    observations::delete_pin(&conn, data, &printed[0].0).unwrap();
    assert_eq!(observations::get(&conn, &printed[1].0).unwrap().display_ref, printed[1].1, "the printed ref is unchanged");
}

/// Martín's addition (2026-12-14): the report crate freezes only through
/// `checkflat_core::repo::sequences::freeze`; the freeze table's SQL lives in the core alone.
#[test]
fn the_report_crate_has_no_freeze_sql_of_its_own() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut stack = vec![src];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                assert!(!text.contains("sequence_freeze"), "{} names the freeze table", path.display());
            }
        }
    }
}

/// D-030 finding 4: the card offers a chip for a code that observations carry but the fraction list
/// lacks (an import), so the report must accept it.
#[test]
fn a_code_missing_from_the_fraction_list_can_be_selected() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let (conn, pid, _) = fixture(data, Scope::Fraction);
    conn.execute("DELETE FROM fraction WHERE project_id = ?1 AND code = 'B'", [&pid]).unwrap();
    assert!(fractions::summary(&conn, &pid).unwrap().iter().any(|f| f.code == "B"), "the chip is there");
    let src = run(&conn, data, &pid, Some(&["b"])).unwrap();
    assert_eq!(src.fractions.as_deref(), Some(&["B".to_string()][..]));
    assert_eq!(src.observations.len(), 1);
    assert_eq!(frozen(&conn, &pid), ["B"]);
    assert!(run(&conn, data, &pid, Some(&["Z"])).is_err(), "a code nobody uses is still refused");
}
