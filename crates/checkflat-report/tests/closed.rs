//! Sprint 7c (D-032): the report in a project with visits. Open observations in ascending order,
//! then a separate text-only section with every closed observation since the project started; the
//! cover names the visit, its attendees (only when filled) and what this visit closed; the closed
//! ones go through `collect` and the freeze like the open ones.
mod common;

use std::path::Path;

use checkflat_core::i18n::Lang;
use checkflat_core::models::{Observation, Plan, Visit};
use checkflat_core::refs::{Scope, DEFAULT_TEMPLATE};
use checkflat_core::reports::{self, NewReport};
use checkflat_core::repo::{observations, projects, sequences, visits};
use checkflat_core::rusqlite::Connection;
use checkflat_report::{collect, prepare, render, ReportSource};

struct World {
    conn: Connection,
    pid: String,
    plan: Plan,
    /// What each visit created, by name.
    ids: std::collections::BTreeMap<&'static str, String>,
    visits: Vec<Visit>,
}

fn add(w: &mut World, data: &Path, name: &'static str, fraction: &str, text: &str, seed: u32) {
    let photo = common::photo_seeded(data, 120, 90, "2026-12-01T10:00:00.000Z", seed);
    let id = common::observation_in(&w.conn, data, &w.plan, 0.4, 0.4, fraction, text, &[photo]);
    w.ids.insert(name, id);
}

/// `LAM`, numbered per fraction, three visits:
/// - Visita 1 (1 Dec, no attendees): a1 and a2 in A, b1 in B, n1 with no fraction;
/// - Visita 2 (10 Dec, "Eng. Silva"): resolves a1 and b1, adds a3;
/// - Visita 3 (16 Dec, "Eng. Silva e o empreiteiro"), left open: resolves a2, adds a4.
///
/// So at Visita 3 the open ones are n1, a3 and a4; the closed ones are a1 and b1 (Visita 2) and a2
/// (Visita 3).
fn world(data: &Path) -> World {
    let conn = common::open(data);
    let pid = common::project(&conn, "Edifício Alvalade", "Rua Padre Américo 12, Lisboa");
    projects::update_ref_settings(&conn, &pid, "LAM", DEFAULT_TEMPLATE, Scope::Fraction).unwrap();
    let plan = common::plan(&conn, data, &pid, "Piso 1", common::A4);
    let mut w = World { conn, pid, plan, ids: Default::default(), visits: Vec::new() };

    let v1 = visits::start(&w.conn, &w.pid, "2026-12-01", "").unwrap();
    add(&mut w, data, "a1", "A", "a1: fissura na parede", 1);
    add(&mut w, data, "a2", "A", "a2: tomada sem tampa", 2);
    add(&mut w, data, "b1", "B", "b1: caixilharia desnivelada", 3);
    add(&mut w, data, "n1", "", "n1: lâmpada fundida no hall", 4);
    visits::close(&w.conn, &v1.id).unwrap();

    let v2 = visits::start(&w.conn, &w.pid, "2026-12-10", "Eng. Silva").unwrap();
    observations::resolve(&w.conn, &w.ids["a1"]).unwrap();
    observations::resolve(&w.conn, &w.ids["b1"]).unwrap();
    add(&mut w, data, "a3", "A", "a3: pintura por refazer", 5);
    visits::close(&w.conn, &v2.id).unwrap();

    let v3 = visits::start(&w.conn, &w.pid, "2026-12-16", "Eng. Silva e o empreiteiro").unwrap();
    observations::resolve(&w.conn, &w.ids["a2"]).unwrap();
    add(&mut w, data, "a4", "A", "a4: porta com folga", 6);
    w.visits = vec![v1, v2, v3];
    w
}

fn collect_in(w: &World, data: &Path, lang: Lang, selection: Option<&[&str]>) -> ReportSource {
    let sel: Option<Vec<String>> = selection.map(|s| s.iter().map(|c| c.to_string()).collect());
    collect(&w.conn, data, &w.pid, lang, "UTC", 0, sel.as_deref()).unwrap()
}

fn refs(list: &[Observation]) -> Vec<String> {
    list.iter().map(|o| o.display_ref.clone()).collect()
}

fn text_of(pdf: &[u8]) -> Vec<String> {
    let doc = lopdf::Document::load_mem(pdf).unwrap();
    doc.get_pages().keys().map(|&n| doc.extract_text(&[n]).unwrap()).collect()
}

#[test]
fn open_ones_by_reference_then_every_closed_one_since_the_start() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let w = world(data);
    let src = collect_in(&w, data, Lang::Pt, None);
    assert_eq!(src.visit.as_ref().map(|v| v.number), Some(3), "the open visit");
    // Open: the blank fraction first, then A by number; the resolved a1 and a2 are not here.
    let open: Vec<_> = src.observations.iter().map(|(o, _)| o.display_ref.clone()).collect();
    assert_eq!(open, ["LAM-01", "LAM-A-03", "LAM-A-04"]);
    // Closed: all of them, by reference like the open ones, whichever visit closed them.
    assert_eq!(refs(&src.closed), ["LAM-A-01", "LAM-A-02", "LAM-B-01"]);
    assert!(src.closed.iter().all(|o| !o.provisional), "closed refs are frozen too");

    let input = prepare(data, src).unwrap();
    let d = &input.data;
    assert_eq!(d.observations.len(), 3);
    assert_eq!(d.closed.iter().map(|c| c.display_ref.as_str()).collect::<Vec<_>>(), ["LAM-A-01", "LAM-A-02", "LAM-B-01"]);
    assert_eq!(d.closed_title, "Observações fechadas (3)");
    let a1 = &d.closed[0];
    assert_eq!((a1.opened.as_str(), a1.closed.as_str()), ("Aberta na Visita 1 · 01.12.2026", "Fechada na Visita 2 · 10.12.2026"));
    assert_eq!(a1.description, "a1: fissura na parede");
    assert_eq!(a1.plan_title, "Piso 1");
    assert_eq!(d.closed[1].closed, "Fechada na Visita 3 · 16.12.2026");
    // The English report speaks English.
    let en = prepare(data, collect_in(&w, data, Lang::En, None)).unwrap();
    assert_eq!(en.data.closed_title, "Closed observations (3)");
    assert_eq!(en.data.closed[0].closed, "Closed in visit 2 · 10.12.2026");
}

#[test]
fn the_cover_names_the_visit_and_lists_only_what_this_visit_closed() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let w = world(data);
    let input = prepare(data, collect_in(&w, data, Lang::Pt, None)).unwrap();
    let d = &input.data;
    let visit = d.visit.as_ref().unwrap();
    assert_eq!((visit.label.as_str(), visit.attendees.as_str()), ("Visita 3 · 16.12.2026", "Eng. Silva e o empreiteiro"));
    // a1 and b1 were closed in Visita 2: in the closed section, not on this cover.
    assert_eq!(d.closed_here.iter().map(|c| c.display_ref.as_str()).collect::<Vec<_>>(), ["LAM-A-02"]);
    assert_eq!(d.closed_here_title, "Fechadas nesta visita (1)");
    assert_eq!(d.closed_here[0].text, "a2: tomada sem tampa");

    let pages = text_of(&render(&input).unwrap().pdf);
    let cover = &pages[0];
    for want in ["Visita 3", "16.12.2026", "Participantes", "Eng. Silva e o empreiteiro", "Fechadas nesta visita (1)", "LAM-A-02"] {
        assert!(cover.contains(want), "cover lacks {want:?}: {cover}");
    }
    assert!(!cover.contains("LAM-A-01") && !cover.contains("LAM-B-01"), "closed in an earlier visit: {cover}");
    // The closed section follows the open observations and holds all three, text only.
    let rest = pages[1..].concat();
    for want in ["Observações fechadas (3)", "LAM-A-01", "LAM-A-02", "LAM-B-01", "Aberta na Visita 1", "Fechada na Visita 2", "a1: fissura na parede"] {
        assert!(rest.contains(want), "closed section lacks {want:?}: {rest}");
    }
    assert!(rest.find("LAM-A-04").unwrap() < rest.find("Observações fechadas").unwrap(), "open ones come first");
}

#[test]
fn attendees_are_shown_only_when_filled_and_a_visit_without_closures_has_no_list() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let w = world(data);
    // Visita 3 is open; take its attendees away, and look at it before it resolved anything: the
    // list is empty, so there is no heading either.
    visits::update(&w.conn, &w.visits[2].id, "2026-12-16", "").unwrap();
    let input = prepare(data, collect_in(&w, data, Lang::Pt, None)).unwrap();
    assert_eq!(input.data.visit.as_ref().unwrap().attendees, "");
    let cover = text_of(&render(&input).unwrap().pdf).remove(0);
    assert!(cover.contains("Visita 3"), "{cover}");
    assert!(!cover.contains("Participantes"), "no attendees, no label: {cover}");

    observations::reopen(&w.conn, &w.ids["a2"]).unwrap();
    let input = prepare(data, collect_in(&w, data, Lang::Pt, None)).unwrap();
    assert!(input.data.closed_here.is_empty());
    let cover = text_of(&render(&input).unwrap().pdf).remove(0);
    assert!(!cover.contains("Fechadas nesta visita"), "nothing closed here, no heading: {cover}");
    // a2 is open again and so out of the closed section.
    assert_eq!(input.data.closed.len(), 2);
}

#[test]
fn closed_observations_bring_no_images_and_a_report_of_only_closed_ones_renders() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let w = world(data);
    for key in ["n1", "a3", "a4"] {
        observations::resolve(&w.conn, &w.ids[key]).unwrap();
    }
    let src = collect_in(&w, data, Lang::En, None);
    assert!(src.observations.is_empty());
    assert_eq!(src.closed.len(), 6);
    let input = prepare(data, src).unwrap();
    assert!(input.files.is_empty(), "no snapshot, no photo for a closed observation: {:?}", input.files.iter().map(|f| &f.0).collect::<Vec<_>>());
    assert_eq!(input.stats.observations, 0);
    let pages = text_of(&render(&input).unwrap().pdf);
    assert!(pages[0].contains("No open observations."), "{}", pages[0]);
    assert!(pages[0].contains("Closed in this visit (4)"), "{}", pages[0]);
    assert!(pages.concat().contains("Closed observations (6)"));
    // The closed observations' photos stay on disk and in the database: the report only does not print them.
    for key in ["a1", "b1"] {
        assert_eq!(checkflat_core::repo::photos::list_for_observation(&w.conn, &w.ids[key]).unwrap().len(), 1);
    }
}

/// A description has no length limit. In the closed section an entry taller than a page must flow
/// over the next page, as the open ones do (`keep` lets a block taller than KEEP_MAX break); an
/// unbreakable block would overflow the page and be clipped.
#[test]
fn a_closed_description_longer_than_a_page_flows_over_the_next_pages() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let w = world(data);
    for key in ["n1", "a3", "a4"] {
        observations::resolve(&w.conn, &w.ids[key]).unwrap();
    }
    let long: Vec<String> = (1..=150).map(|i| format!("Linha {i:03} da descrição longa.")).collect();
    observations::update_observation(&w.conn, data, &w.ids["a1"], &long.join("\n"), &[], &[], &[]).unwrap();
    let pdf = render(&prepare(data, collect_in(&w, data, Lang::Pt, None)).unwrap()).unwrap().pdf;
    let pages = text_of(&pdf);
    let first = pages.iter().position(|p| p.contains("Linha 001")).expect("the description starts somewhere");
    let last = pages.iter().position(|p| p.contains("Linha 150")).expect("and ends somewhere");
    assert!(last >= first + 2, "150 lines span at least three pages, got pages {first}..{last} of {}", pages.len());
    // The entries after it are still printed, on the pages after.
    assert!(pages[last..].concat().contains("LAM-B-01"), "{:?}", &pages[last..]);
}

#[test]
fn a_selection_applies_to_the_closed_section_and_a_closed_only_fraction_freezes() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let w = world(data);
    assert!(sequences::frozen_keys(&w.conn, &w.pid).unwrap().is_empty());
    // B has only a closed observation: nothing open to print, one closed to list.
    let src = collect_in(&w, data, Lang::Pt, Some(&["B"]));
    assert!(src.observations.is_empty());
    assert_eq!(refs(&src.closed), ["LAM-B-01"]);
    assert_eq!(sequences::frozen_keys(&w.conn, &w.pid).unwrap(), ["B"], "the closed ref is printed, so its sequence freezes");
    let input = prepare(data, src).unwrap();
    assert_eq!(input.data.closed.len(), 1);
    assert_eq!(input.data.fractions, "B");
    // The cover's list follows the selection too: a2 is in A.
    assert!(input.data.closed_here.is_empty());

    // A: two open, two closed; the others are untouched.
    let src = collect_in(&w, data, Lang::Pt, Some(&["a"]));
    assert_eq!(src.observations.iter().map(|(o, _)| o.display_ref.as_str()).collect::<Vec<_>>(), ["LAM-A-03", "LAM-A-04"]);
    assert_eq!(refs(&src.closed), ["LAM-A-01", "LAM-A-02"]);
    assert_eq!(sequences::frozen_keys(&w.conn, &w.pid).unwrap(), ["A", "B"]);
    // The blank fraction is still provisional: renumbering is allowed there.
    let n1 = observations::get(&w.conn, &w.ids["n1"]).unwrap();
    assert!(n1.provisional);
    // A report with no closed observation in the selection has no closed section.
    let input = prepare(data, collect_in(&w, data, Lang::Pt, Some(&[""]))).unwrap();
    assert!(input.data.closed.is_empty());
    let text = text_of(&render(&input).unwrap().pdf).concat();
    assert!(!text.contains("Observações fechadas"), "{text}");
}

#[test]
fn a_report_before_any_visit_or_with_a_closed_visit_still_names_one() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let conn = common::open(data);
    let pid = common::project(&conn, "Sem visitas", "");
    let input = prepare(data, collect(&conn, data, &pid, Lang::Pt, "UTC", 0, None).unwrap()).unwrap();
    assert!(input.data.visit.is_none() && input.data.closed.is_empty());
    let cover = text_of(&render(&input).unwrap().pdf).remove(0);
    assert!(!cover.contains("Visita") && !cover.contains("Participantes"), "{cover}");

    // After the visit ends and before the next starts, the report is of the latest one.
    let w = world(data);
    let _ = (conn, pid);
    visits::close(&w.conn, &w.visits[2].id).unwrap();
    let src = collect_in(&w, data, Lang::Pt, None);
    assert_eq!(src.visit.as_ref().map(|v| v.number), Some(3));
    assert_eq!(src.report_visit().map(|v| (v.number, v.date)), Some((3, "2026-12-16".into())));
}

#[test]
fn the_history_records_the_visit_and_old_metadata_without_one_still_lists() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let w = world(data);
    let src = collect_in(&w, data, Lang::Pt, None);
    let new = NewReport {
        name: "Edifício Alvalade - 2026-12-16 - PT.pdf".into(),
        lang: "pt".into(),
        fractions: None,
        visit: src.report_visit(),
        pages: 2,
        created_at: src.created_at.clone(),
    };
    let (_, meta) = reports::write_report(data, &w.pid, "20261216T100000000Z", b"%PDF-1.7\n%stub\n", new).unwrap();
    let v = meta.visit.clone().unwrap();
    assert_eq!((v.number, v.date.as_str(), v.id.as_str()), (3, "2026-12-16", w.visits[2].id.as_str()));
    assert_eq!(meta.v, 2, "the metadata version did not change: a report made by 7b stays readable");
    assert_eq!(reports::list(data, &w.pid).unwrap()[0].visit, meta.visit);

    // The same file as Sprint 7b wrote it: no `visit` key at all.
    let path = data.join("reports").join(format!("{}-20261216T100000000Z.json", w.pid));
    let mut json: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert!(json.as_object_mut().unwrap().remove("visit").is_some());
    std::fs::write(&path, serde_json::to_vec_pretty(&json).unwrap()).unwrap();
    let listed = reports::list(data, &w.pid).unwrap();
    assert_eq!(listed.len(), 1, "an old report is not hidden");
    assert_eq!(listed[0].visit, None);
    assert_eq!(listed[0].name, meta.name);
}

/// Writes the sample report (Visita 3 of the fixture) to `target/report-tests/visit-3.pdf`, for a look at the layout.
#[test]
#[ignore]
fn write_visit_sample() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let w = world(data);
    let input = prepare(data, collect_in(&w, data, Lang::Pt, None)).unwrap();
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/report-tests");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("visit-3.pdf"), render(&input).unwrap().pdf).unwrap();
}
