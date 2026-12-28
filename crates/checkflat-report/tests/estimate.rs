//! Sprint 8a (D-034): the counts behind the memory warning, read from a project.
mod common;

use checkflat_core::refs::{Scope, DEFAULT_TEMPLATE};
use checkflat_core::repo::{observations, projects, sequences};
use checkflat_report::estimate::estimate;

#[test]
fn it_counts_what_the_selection_prints_and_freezes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let conn = common::open(data);
    let pid = common::project(&conn, "Obra", "");
    projects::update_ref_settings(&conn, &pid, "LAM", DEFAULT_TEMPLATE, Scope::Fraction).unwrap();
    let one = common::plan(&conn, data, &pid, "Piso 1", common::A4);
    let two = common::plan(&conn, data, &pid, "Piso 2", common::A4);
    let photos = |n: u32| (0..n).map(|i| common::photo_seeded(data, 64, 48, "2026-12-14T10:00:00.000Z", i)).collect::<Vec<_>>();
    common::observation_in(&conn, data, &one, 0.5, 0.5, "A", "", &photos(3));
    common::observation_in(&conn, data, &two, 0.5, 0.5, "A", "", &photos(1));
    common::observation_in(&conn, data, &one, 0.5, 0.5, "B", "", &photos(2));
    let closed = common::observation_in(&conn, data, &one, 0.5, 0.5, "B", "", &photos(3));
    observations::resolve(&conn, &closed).unwrap();

    let get = |sel: Option<&[&str]>| {
        let sel: Option<Vec<String>> = sel.map(|s| s.iter().map(|c| c.to_string()).collect());
        estimate(&conn, &pid, sel.as_deref())
    };
    let all = get(None).unwrap();
    assert_eq!((all.open, all.photos, all.closed), (3, 6, 1), "a closed observation's photos are not printed");
    let a = get(Some(&["a"])).unwrap();
    assert_eq!((a.open, a.photos, a.closed), (2, 4, 0));
    let b = get(Some(&["B"])).unwrap();
    assert_eq!((b.open, b.photos, b.closed), (1, 2, 1));
    // A has observations on two plans, B on one: a second overview.
    assert!((a.mb - (317.0 + 2.0 * 1.1 + 4.0 * 0.9 + 2.2)).abs() < 1e-9, "{a:?}");
    assert!((b.mb - (317.0 + 1.1 + 2.0 * 0.9 + 1.37)).abs() < 1e-9, "{b:?}");
    assert!(get(Some(&["Z"])).is_err() && get(Some(&[])).is_err(), "refused like the report itself");
    assert!(sequences::frozen_keys(&conn, &pid).unwrap().is_empty());
}
