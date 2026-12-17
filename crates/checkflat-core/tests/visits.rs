//! Sprint 7c (D-032): visits, what an observation and a photo record, resolve and reopen, the
//! carry-over across visits, and what the visit does to the Fractions summary.
mod common;

use std::path::Path;

use checkflat_core::models::{Observation, Plan, Visit};
use checkflat_core::refs::Scope;
use checkflat_core::reports;
use checkflat_core::repo::sequences::{self, FreezeSource};
use checkflat_core::repo::{fractions, observations, photos, plans, projects, visits};
use checkflat_core::rusqlite::Connection;
use checkflat_core::{db, CoreError};

const TEMPLATE: &str = "{PROJ}-{FRAC}-{SEQ:2}";

/// A project `LAM` in `scope`, one plan, no visit.
fn setup(data: &Path, scope: Scope) -> (Connection, String, Plan) {
    let conn = db::open(&data.join("checkflat.db")).unwrap().conn;
    let pid = projects::create(&conn, "Edifício Alvalade", "").unwrap().id;
    projects::update_ref_settings(&conn, &pid, "LAM", TEMPLATE, scope).unwrap();
    let staged = plans::stage(data, std::io::Cursor::new(checkflat_core::pdf::make_pdf(&[(2384.0, 1684.0)], 0))).unwrap();
    let plan = plans::import(&conn, data, &pid, &staged.token, "Piso 1").unwrap();
    (conn, pid, plan)
}

fn start(conn: &Connection, pid: &str, date: &str) -> Visit {
    visits::start(conn, pid, date, "").unwrap()
}

fn add(conn: &Connection, plan: &Plan, fraction: &str) -> Observation {
    // `observations::create_observation` itself, so the open-visit rule is the one under test.
    observations::create_observation(conn, &common::data_dir_of(conn), &plan.id, 0.5, 0.5, fraction, "texto", &common::one_photo(conn)).unwrap()
}

fn code(e: CoreError) -> &'static str {
    e.code()
}

#[test]
fn one_open_visit_per_project_numbered_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, pid, _) = setup(dir.path(), Scope::Project);
    assert!(visits::open_for(&conn, &pid).unwrap().is_none());
    assert!(visits::current(&conn, &pid).unwrap().is_none());
    let one = visits::start(&conn, &pid, " 2026-12-10 ", "  Eng. Silva e o empreiteiro  ").unwrap();
    assert_eq!((one.number, one.date.as_str(), one.attendees.as_str()), (1, "2026-12-10", "Eng. Silva e o empreiteiro"));
    assert!(one.is_open() && one.closed_at.is_none());
    assert_eq!(code(visits::start(&conn, &pid, "2026-12-11", "").unwrap_err()), "visit_open", "a second open visit is refused");
    assert_eq!(visits::open_for(&conn, &pid).unwrap().unwrap().id, one.id);

    let closed = visits::close(&conn, &one.id).unwrap();
    assert!(closed.closed_at.is_some());
    assert_eq!(visits::close(&conn, &one.id).unwrap().closed_at, closed.closed_at, "closing a closed visit changes nothing");
    assert!(visits::open_for(&conn, &pid).unwrap().is_none());
    assert_eq!(visits::current(&conn, &pid).unwrap().unwrap().id, one.id, "no open visit: the latest");

    let two = start(&conn, &pid, "2026-12-16");
    assert_eq!(two.number, 2);
    assert_eq!(visits::current(&conn, &pid).unwrap().unwrap().id, two.id, "the open one wins");
    let all = visits::list(&conn, &pid).unwrap();
    assert_eq!(all.iter().map(|v| v.number).collect::<Vec<_>>(), [1, 2]);

    // Another project is independent.
    let other = projects::create(&conn, "Outra", "").unwrap().id;
    assert_eq!(start(&conn, &other, "2026-12-16").number, 1);
    assert_eq!(code(visits::start(&conn, "missing", "2026-12-16", "").unwrap_err()), "not_found");
    assert_eq!(code(visits::close(&conn, "missing").unwrap_err()), "not_found");
}

#[test]
fn dates_and_attendees_are_validated_and_editable_after_closing() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, pid, _) = setup(dir.path(), Scope::Project);
    for bad in ["", "16.12.2026", "2026-13-01", "2026-02-30", "2026-1-5", "2026-12-16T10:00", "hoje"] {
        assert_eq!(code(visits::start(&conn, &pid, bad, "").unwrap_err()), "validation", "{bad:?}");
    }
    assert!(visits::start(&conn, &pid, "2028-02-29", "").is_ok(), "a leap day");
    let long = "x".repeat(visits::ATTENDEES_MAX + 1);
    let v = visits::current(&conn, &pid).unwrap().unwrap();
    assert_eq!(code(visits::update(&conn, &v.id, "2026-12-16", &long).unwrap_err()), "validation");
    assert!(visits::update(&conn, &v.id, "2026-12-16", &"é".repeat(visits::ATTENDEES_MAX)).is_ok(), "characters, not bytes");
    visits::close(&conn, &v.id).unwrap();
    let edited = visits::update(&conn, &v.id, "2026-12-15", "Eng. Silva").unwrap();
    assert_eq!((edited.date.as_str(), edited.attendees.as_str()), ("2026-12-15", "Eng. Silva"));
    assert!(edited.closed_at.is_some(), "editing does not reopen it");
    assert_eq!(code(visits::update(&conn, "missing", "2026-12-15", "").unwrap_err()), "not_found");
}

#[test]
fn an_observation_needs_an_open_visit_and_records_it_with_its_photos() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, pid, plan) = setup(dir.path(), Scope::Project);
    let err = observations::create_observation(&conn, dir.path(), &plan.id, 0.5, 0.5, "", "", &common::one_photo(&conn)).unwrap_err();
    assert_eq!(code(err), "no_open_visit");
    assert_eq!(common::count(&conn, "observation"), 0);
    assert_eq!(std::fs::read_dir(dir.path().join("tmp")).map(|d| d.count()).unwrap_or(0), 1, "the staged photo is still staged: nothing moved");

    let v1 = start(&conn, &pid, "2026-12-10");
    let a = add(&conn, &plan, "");
    assert_eq!(a.created_visit_id.as_deref(), Some(v1.id.as_str()));
    assert!(photos::list_for_observation(&conn, &a.id).unwrap().iter().all(|p| p.visit_id.as_deref() == Some(v1.id.as_str())));

    // After the visit ends, a new observation is refused again; an edit adds photos with no visit.
    visits::close(&conn, &v1.id).unwrap();
    assert_eq!(code(observations::create_observation(&conn, dir.path(), &plan.id, 0.5, 0.5, "", "", &common::one_photo(&conn)).unwrap_err()), "no_open_visit");
    let edit_photo = common::staged_photo(dir.path());
    observations::update_observation(&conn, dir.path(), &a.id, "texto", &[edit_photo], &[], &[]).unwrap();
    let ps = photos::list_for_observation(&conn, &a.id).unwrap();
    assert_eq!(ps.len(), 2);
    assert_eq!(ps[1].visit_id, None, "an office edit with no visit open leaves the visit empty");

    // In a later visit, photos added to an old observation record that visit.
    let v2 = start(&conn, &pid, "2026-12-16");
    observations::update_observation(&conn, dir.path(), &a.id, "texto", &[common::staged_photo(dir.path())], &[], &[]).unwrap();
    let ps = photos::list_for_observation(&conn, &a.id).unwrap();
    assert_eq!(ps[2].visit_id.as_deref(), Some(v2.id.as_str()));
    assert_eq!(ps[0].visit_id.as_deref(), Some(v1.id.as_str()), "the first photo keeps the visit it was taken in");
}

#[test]
fn resolve_stores_the_visit_and_time_and_reopen_in_the_same_visit_is_an_undo() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, pid, plan) = setup(dir.path(), Scope::Project);
    let v1 = start(&conn, &pid, "2026-12-10");
    let a = add(&conn, &plan, "");
    let b = add(&conn, &plan, "");

    let r = observations::resolve(&conn, &a.id).unwrap();
    assert_eq!(r.resolved_visit_id.as_deref(), Some(v1.id.as_str()), "it may be resolved in the visit that created it");
    assert_eq!((r.resolved_visit_number, r.resolved_visit_date.as_deref()), (Some(1), Some("2026-12-10")));
    assert!(r.resolved_at.is_some());
    assert_eq!(observations::resolve(&conn, &a.id).unwrap().resolved_at, r.resolved_at, "resolving twice changes nothing");
    assert_eq!(observations::get(&conn, &b.id).unwrap().resolved_at, None);

    let open = observations::reopen(&conn, &a.id).unwrap();
    assert_eq!((open.resolved_visit_id, open.resolved_visit_number, open.resolved_at), (None, None, None), "reopened in the same visit: nothing of the resolution is left");
    assert_eq!(observations::reopen(&conn, &a.id).unwrap().resolved_at, None, "reopening an open one changes nothing");
    observations::resolve(&conn, &a.id).unwrap();

    // The visit ends: nothing can be resolved or reopened without an open visit.
    visits::close(&conn, &v1.id).unwrap();
    assert_eq!(code(observations::resolve(&conn, &b.id).unwrap_err()), "no_open_visit");
    assert_eq!(code(observations::reopen(&conn, &a.id).unwrap_err()), "no_open_visit");
    assert_eq!(observations::get(&conn, &a.id).unwrap().resolved_visit_id.as_deref(), Some(v1.id.as_str()), "refused: unchanged");
    assert_eq!(code(observations::resolve(&conn, "missing").unwrap_err()), "not_found");
    assert_eq!(code(observations::reopen(&conn, "missing").unwrap_err()), "not_found");
}

/// Client 2026-12-17 (D-033): a closed problem that comes back is reopened with the same number, in
/// a later visit. Only the last closure is kept: while open again it still names the visit that had
/// closed it, and closing it again replaces that.
#[test]
fn a_closed_observation_is_reopened_in_a_later_visit_with_the_same_number() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, pid, plan) = setup(dir.path(), Scope::Project);
    let get = |id: &str| observations::get(&conn, id).unwrap();
    let v1 = start(&conn, &pid, "2026-12-01");
    let a = add(&conn, &plan, "");
    let b = add(&conn, &plan, "");
    observations::resolve(&conn, &a.id).unwrap();
    visits::close(&conn, &v1.id).unwrap();

    let v2 = start(&conn, &pid, "2026-12-10");
    let r = observations::resolve(&conn, &b.id).unwrap();
    assert_eq!(r.resolved_visit_id.as_deref(), Some(v2.id.as_str()));
    visits::close(&conn, &v2.id).unwrap();

    // Visita 3 reopens the one Visita 1 closed: same ref, open, the closing visit kept.
    let v3 = start(&conn, &pid, "2026-12-16");
    let re = observations::reopen(&conn, &a.id).unwrap();
    assert_eq!((re.display_ref.as_str(), re.seq), (a.display_ref.as_str(), a.seq), "the same number");
    assert_eq!(re.resolved_at, None, "open");
    assert_eq!(re.resolved_visit_id.as_deref(), Some(v1.id.as_str()), "the visit that had closed it is kept");
    assert_eq!((re.resolved_visit_number, re.resolved_visit_date.as_deref()), (Some(1), Some("2026-12-01")));
    assert_eq!(re.created_visit_id, a.created_visit_id, "and where it was opened");
    assert_eq!(observations::reopen(&conn, &a.id).unwrap(), re, "reopening an open one changes nothing, the kept visit included");

    // Closed again in Visita 3: this closure replaces the old one.
    let again = observations::resolve(&conn, &a.id).unwrap();
    assert_eq!((again.resolved_visit_id.as_deref(), again.resolved_visit_number), (Some(v3.id.as_str()), Some(3)));
    assert!(again.resolved_at.is_some());
    visits::close(&conn, &v3.id).unwrap();

    // Visita 4 reopens it once more (and b, closed in Visita 2); an undo in the same visit forgets it all.
    let v4 = start(&conn, &pid, "2026-12-20");
    for id in [&a.id, &b.id] {
        let o = observations::reopen(&conn, id).unwrap();
        assert!(o.resolved_at.is_none() && o.resolved_visit_id.is_some());
    }
    assert_eq!(get(&b.id).resolved_visit_number, Some(2));
    let c = add(&conn, &plan, "");
    observations::resolve(&conn, &c.id).unwrap();
    let undone = observations::reopen(&conn, &c.id).unwrap();
    assert_eq!((undone.resolved_visit_id, undone.resolved_visit_number), (None, None), "resolved and reopened in the same visit: nothing is left of it");
    assert_eq!(visits::get(&conn, &v4.id).unwrap().number, 4);
    // Numbers are the ones they always were.
    assert_eq!((get(&a.id).seq, get(&b.id).seq, get(&c.id).seq), (1, 2, 3));
}

/// A reopened observation keeps `resolved_visit_id` and has no `resolved_at`. Every count and list
/// that is about "resolved" must go by `resolved_at`; a visit's own numbers must not count it.
#[test]
fn a_reopened_observation_is_not_counted_as_resolved_in_the_visit_that_closed_it() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, pid, plan) = setup(dir.path(), Scope::Project);
    let v1 = start(&conn, &pid, "2026-12-01");
    let a = add(&conn, &plan, "");
    observations::resolve(&conn, &a.id).unwrap();
    visits::close(&conn, &v1.id).unwrap();

    let v2 = start(&conn, &pid, "2026-12-10");
    observations::reopen(&conn, &a.id).unwrap();
    // Visita 2 has recorded nothing it could be named by, so a mistaken one can still be cancelled…
    visits::discard(&conn, &v2.id).unwrap();
    assert!(observations::get(&conn, &a.id).unwrap().resolved_at.is_none(), "…and the observation stays open");
    // …and the latest visit is Visita 1 again, which must not count the observation as resolved
    // (its `resolved_visit_id` still points there).
    let s = visits::status(&conn, &pid).unwrap();
    assert_eq!(s.visit.as_ref().map(|v| v.number), Some(1));
    assert_eq!((s.resolved_here, s.open_total, s.carried_open, s.new_here), (0, 1, 0, 1), "open, created in Visita 1, not resolved in it");
    // Visita 1 has the observation as created in it, so it still cannot be discarded: ended anyway.
    assert_eq!(code(visits::discard(&conn, &v1.id).unwrap_err()), "visit_in_use");
}

#[test]
fn reopening_does_not_touch_the_numbers_of_a_frozen_or_a_provisional_sequence() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, pid, plan) = setup(dir.path(), Scope::Project);
    let v1 = start(&conn, &pid, "2026-12-01");
    let [a, b, c] = [add(&conn, &plan, ""), add(&conn, &plan, ""), add(&conn, &plan, "")];
    observations::resolve(&conn, &b.id).unwrap();
    visits::close(&conn, &v1.id).unwrap();
    start(&conn, &pid, "2026-12-10");
    let counter = |c: &Connection| projects::get(c, &pid).unwrap().next_seq;
    assert_eq!(counter(&conn), 4);

    // Provisional: reopening renumbers nothing, and a later delete renumbers as in 7b.
    let re = observations::reopen(&conn, &b.id).unwrap();
    assert_eq!((re.display_ref.as_str(), re.provisional, counter(&conn)), ("LAM-02", true, 4));
    observations::delete_pin(&conn, dir.path(), &a.id).unwrap();
    assert_eq!(observations::get(&conn, &b.id).unwrap().display_ref, "LAM-01", "the reopened one moves down with the rest, like any other");
    assert_eq!(observations::get(&conn, &c.id).unwrap().display_ref, "LAM-02");

    // Frozen: the gap stays, the number is the same after resolve → reopen.
    sequences::freeze(&conn, &pid, [""], FreezeSource::Report).unwrap();
    observations::resolve(&conn, &c.id).unwrap();
    let re = observations::reopen(&conn, &c.id).unwrap();
    assert_eq!((re.display_ref.as_str(), re.provisional), ("LAM-02", false));
    observations::delete_pin(&conn, dir.path(), &b.id).unwrap();
    assert_eq!(observations::get(&conn, &c.id).unwrap().display_ref, "LAM-02", "frozen: no renumbering");
}

#[test]
fn a_follow_up_carries_the_open_ones_across_three_visits() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, pid, plan) = setup(dir.path(), Scope::Project);
    let status = |c: &Connection| visits::status(c, &pid).unwrap();
    assert_eq!(status(&conn).visit, None);
    assert_eq!((status(&conn).carried_open, status(&conn).open_total), (0, 0));

    let v1 = start(&conn, &pid, "2026-12-01");
    let [a, b, c] = [add(&conn, &plan, ""), add(&conn, &plan, ""), add(&conn, &plan, "")];
    let s = status(&conn);
    assert_eq!((s.new_here, s.carried_open, s.resolved_here, s.open_total), (3, 0, 0, 3));
    visits::close(&conn, &v1.id).unwrap();
    assert_eq!((status(&conn).new_here, status(&conn).open_total), (3, 3), "after it ends, the card still shows the latest visit");

    let v2 = start(&conn, &pid, "2026-12-08");
    let s = status(&conn);
    assert_eq!((s.carried_open, s.new_here, s.resolved_here), (3, 0, 0), "everything still open comes along");
    observations::resolve(&conn, &a.id).unwrap();
    let d = add(&conn, &plan, "");
    let s = status(&conn);
    assert_eq!((s.carried_open, s.new_here, s.resolved_here, s.open_total), (2, 1, 1, 3));
    assert_eq!(s.visit.as_ref().map(|v| v.id.as_str()), Some(v2.id.as_str()));
    visits::close(&conn, &v2.id).unwrap();

    let v3 = start(&conn, &pid, "2026-12-16");
    observations::resolve(&conn, &b.id).unwrap();
    observations::resolve(&conn, &d.id).unwrap();
    let s = status(&conn);
    assert_eq!((s.carried_open, s.new_here, s.resolved_here, s.open_total), (1, 0, 2, 1), "only c is left open, carried from visit 1");
    let open: Vec<_> = observations::list_open_for_project(&conn, &pid).unwrap().into_iter().map(|o| o.id).collect();
    assert_eq!(open, std::slice::from_ref(&c.id));
    let closed: Vec<_> = observations::list_closed_for_project(&conn, &pid).unwrap();
    assert_eq!(closed.len(), 3);
    assert_eq!(observations::list_for_project(&conn, &pid).unwrap().len(), 4);
    let by = |id: &str| closed.iter().find(|o| o.id == id).unwrap().resolved_visit_id.clone();
    assert_eq!((by(&a.id), by(&b.id), by(&d.id)), (Some(v2.id.clone()), Some(v3.id.clone()), Some(v3.id.clone())));
    // The ones created in visit 1 and resolved later still say where they came from.
    assert_eq!(closed.iter().find(|o| o.id == b.id).unwrap().created_visit_id.as_deref(), Some(v1.id.as_str()));
}

#[test]
fn only_an_empty_open_visit_can_be_discarded() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, pid, plan) = setup(dir.path(), Scope::Project);
    let v1 = start(&conn, &pid, "2026-12-10");
    visits::discard(&conn, &v1.id).unwrap();
    assert!(visits::list(&conn, &pid).unwrap().is_empty());
    assert_eq!(start(&conn, &pid, "2026-12-10").number, 1, "the number is free again");

    let v = visits::current(&conn, &pid).unwrap().unwrap();
    let a = add(&conn, &plan, "");
    assert_eq!(code(visits::discard(&conn, &v.id).unwrap_err()), "visit_in_use", "an observation was created in it");
    visits::close(&conn, &v.id).unwrap();
    assert_eq!(code(visits::discard(&conn, &v.id).unwrap_err()), "visit_in_use", "a closed visit stays");

    let v2 = start(&conn, &pid, "2026-12-16");
    observations::resolve(&conn, &a.id).unwrap();
    assert_eq!(code(visits::discard(&conn, &v2.id).unwrap_err()), "visit_in_use", "an observation was resolved in it");
    observations::reopen(&conn, &a.id).unwrap();
    visits::discard(&conn, &v2.id).unwrap();
    assert_eq!(visits::list(&conn, &pid).unwrap().len(), 1);

    // A photo taken in it (an edit of an older observation) also counts.
    let v3 = start(&conn, &pid, "2026-12-17");
    observations::update_observation(&conn, dir.path(), &a.id, "texto", &[common::staged_photo(dir.path())], &[], &[]).unwrap();
    assert_eq!(code(visits::discard(&conn, &v3.id).unwrap_err()), "visit_in_use");
    assert_eq!(code(visits::discard(&conn, "missing").unwrap_err()), "not_found");
}

#[test]
fn starting_a_visit_can_end_the_open_one_in_the_same_step() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, pid, _plan) = setup(dir.path(), Scope::Project);
    let v1 = start(&conn, &pid, "2026-12-10");
    // Without `replacing` it is refused, as before.
    assert_eq!(code(visits::start(&conn, &pid, "2026-12-16", "").unwrap_err()), "visit_open");
    // A bad date fails before anything is ended: the old visit is still open.
    assert_eq!(code(visits::start_replacing(&conn, &pid, Some(&v1.id), "16-12-2026", "").unwrap_err()), "validation");
    assert!(visits::current(&conn, &pid).unwrap().unwrap().is_open());
    // Naming a visit that is not this project's open one ends nothing and is still refused.
    let other = projects::create(&conn, "Outra obra", "").unwrap().id;
    let other_visit = start(&conn, &other, "2026-12-10");
    assert_eq!(code(visits::start_replacing(&conn, &pid, Some(&other_visit.id), "2026-12-16", "").unwrap_err()), "visit_open");
    assert!(visits::get(&conn, &other_visit.id).unwrap().is_open(), "another project's visit is not touched");
    assert!(visits::get(&conn, &v1.id).unwrap().is_open());
    // The real thing: the old one ends and the new one is number 2, open.
    let v2 = visits::start_replacing(&conn, &pid, Some(&v1.id), "2026-12-16", "Eng. Silva").unwrap();
    assert_eq!((v2.number, v2.date.as_str(), v2.attendees.as_str()), (2, "2026-12-16", "Eng. Silva"));
    assert!(v2.is_open());
    assert!(!visits::get(&conn, &v1.id).unwrap().is_open());
    assert_eq!(visits::list(&conn, &pid).unwrap().iter().filter(|v| v.is_open()).count(), 1);
}

#[test]
fn a_visit_that_a_report_names_cannot_be_discarded() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let (conn, pid, _plan) = setup(data, Scope::Project);
    let v1 = start(&conn, &pid, "2026-12-10");
    let report = |v: Option<&Visit>, name: &str| reports::NewReport {
        name: name.into(),
        lang: "pt".into(),
        fractions: None,
        visit: v.map(|v| reports::ReportVisit { id: v.id.clone(), number: v.number, date: v.date.clone() }),
        pages: 1,
        created_at: "2026-12-10T10:00:00.000Z".into(),
    };
    // A report of another moment, naming no visit, does not matter.
    reports::write_report(data, &pid, "20261210T100000000Z", b"%PDF", report(None, "Obra - 2026-12-10.pdf")).unwrap();
    // A report naming it does: a new visit would take its number again.
    reports::write_report(data, &pid, "20261210T110000000Z", b"%PDF", report(Some(&v1), "Obra - 2026-12-10 - Visita 1.pdf")).unwrap();
    assert_eq!(code(visits::discard_unreported(&conn, data, &v1.id).unwrap_err()), "visit_in_use");
    assert!(visits::get(&conn, &v1.id).is_ok(), "still there");
    // Delete the report from the history and the visit started by mistake can go.
    reports::delete(data, &data.join("share"), &pid, "20261210T110000000Z").unwrap();
    visits::discard_unreported(&conn, data, &v1.id).unwrap();
    assert!(visits::list(&conn, &pid).unwrap().is_empty());
    assert_eq!(code(visits::discard_unreported(&conn, data, "missing").unwrap_err()), "not_found");
}

#[test]
fn a_resolved_observation_keeps_its_place_and_renumbers_while_its_sequence_is_provisional() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, pid, plan) = setup(dir.path(), Scope::Project);
    start(&conn, &pid, "2026-12-10");
    let [a, b, c] = [add(&conn, &plan, ""), add(&conn, &plan, ""), add(&conn, &plan, "")];
    observations::resolve(&conn, &b.id).unwrap();
    assert_eq!(observations::get(&conn, &b.id).unwrap().display_ref, "LAM-02", "resolving does not renumber");
    // The first is deleted before any report: the resolved one moves down with the rest.
    observations::delete_pin(&conn, dir.path(), &a.id).unwrap();
    let b2 = observations::get(&conn, &b.id).unwrap();
    assert_eq!((b2.display_ref.as_str(), b2.provisional), ("LAM-01", true));
    assert!(b2.resolved_at.is_some());
    assert_eq!(observations::get(&conn, &c.id).unwrap().display_ref, "LAM-02");
    // A report that includes the closed one freezes the sequence like any other (checkflat-report).
    sequences::freeze(&conn, &pid, [""], FreezeSource::Report).unwrap();
    observations::delete_pin(&conn, dir.path(), &b.id).unwrap();
    assert_eq!(observations::get(&conn, &c.id).unwrap().display_ref, "LAM-02", "frozen: the gap stays");
}

#[test]
fn the_fractions_summary_counts_closed_and_keeps_a_fraction_that_has_only_closed_ones() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, pid, plan) = setup(dir.path(), Scope::Fraction);
    start(&conn, &pid, "2026-12-10");
    let a1 = add(&conn, &plan, "A");
    add(&conn, &plan, "A");
    let blank = add(&conn, &plan, "");
    let b1 = add(&conn, &plan, "B");
    fractions::add(&conn, &pid, "C").unwrap();
    let sum = |c: &Connection| fractions::summary(c, &pid).unwrap().into_iter().map(|f| (f.code, f.count, f.closed)).collect::<Vec<_>>();
    assert_eq!(sum(&conn), [("".to_string(), 1, 0), ("A".into(), 2, 0), ("B".into(), 1, 0), ("C".into(), 0, 0)]);
    observations::resolve(&conn, &a1.id).unwrap();
    observations::resolve(&conn, &blank.id).unwrap();
    observations::resolve(&conn, &b1.id).unwrap();
    assert_eq!(
        sum(&conn),
        [("".to_string(), 0, 1), ("A".into(), 1, 1), ("B".into(), 0, 1), ("C".into(), 0, 0)],
        "the blank fraction stays while it has only closed observations (it can still be put in a report)"
    );
}

#[test]
fn deleting_the_project_removes_its_visits() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, pid, plan) = setup(dir.path(), Scope::Project);
    start(&conn, &pid, "2026-12-10");
    let a = add(&conn, &plan, "");
    observations::resolve(&conn, &a.id).unwrap();
    projects::delete(&conn, dir.path(), &pid).unwrap();
    for table in ["visit", "observation", "photo"] {
        assert_eq!(common::count(&conn, table), 0, "{table}");
    }
}
