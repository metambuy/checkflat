//! Sprint 7c (D-032), 7d (D-033): the report in a project with visits. Open observations in
//! ascending order, then a separate section, without photos but with the plan crop, with every
//! closed observation since the project started; an observation a later visit reopened is open; the
//! cover names the visit, its attendees (only when filled) and what this visit closed; the closed
//! ones go through `collect` and the freeze like the open ones.
mod common;

use std::path::Path;

use checkflat_core::i18n::Lang;
use checkflat_core::models::{Observation, Plan, Visit};
use checkflat_core::refs::{Scope, DEFAULT_TEMPLATE};
use checkflat_core::reports::{self, NewReport};
use checkflat_core::repo::{fractions, observations, projects, sequences, visits};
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
fn closed_observations_bring_no_photos_and_a_report_of_only_closed_ones_renders() {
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
    // The fixture's plan has no tile pyramid: no crop, so no image at all, and the placeholder says why.
    assert!(input.files.is_empty(), "no snapshot, no photo for a closed observation: {:?}", input.files.iter().map(|f| &f.0).collect::<Vec<_>>());
    assert_eq!((input.stats.observations, input.stats.closed, input.stats.without_snapshot), (0, 0, 6));
    assert!(input.data.closed.iter().all(|c| c.crop.is_none()));
    let pages = text_of(&render(&input).unwrap().pdf);
    assert!(pages[1..].concat().contains("Plan not prepared on this device"), "the placeholder stands where the crop would be");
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

/// Writes the sample report (Visita 3 of the fixture, with a plan pyramid, a reopened observation
/// and ten closed entries of different lengths) to `target/report-tests/visit-3.pdf`, for a look at
/// the layout.
#[test]
#[ignore]
fn write_visit_sample() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let w = world(data);
    common::pyramid_with(&w.conn, data, &w.plan, &[1024, 2048, 4096], common::tile_grey);
    observations::reopen(&w.conn, &w.ids["a1"]).unwrap();
    let lines = [1, 3, 25, 2, 6, 1, 18, 4, 1, 10];
    for k in 0..10usize {
        let text = "Fissura horizontal na parede da sala, junto ao rodapé, com cerca de 1,2 m de comprimento e abertura visível.\n".repeat(lines[k]);
        let fraction = ["A", "B", ""][k % 3];
        let id = common::observation_in(&w.conn, data, &w.plan, 0.1 + 0.08 * k as f64, 0.15 + 0.07 * k as f64, fraction, &text, &[common::photo_seeded(data, 120, 90, "2026-12-16T10:00:00.000Z", 40 + k as u32)]);
        observations::resolve(&w.conn, &id).unwrap();
    }
    let input = prepare(data, collect_in(&w, data, Lang::Pt, None)).unwrap();
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/report-tests");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("visit-3.pdf"), render(&input).unwrap().pdf).unwrap();
}

/// The fixture's plan with a tile pyramid, so closed entries get their crop.
fn with_tiles(w: &World, data: &Path) {
    common::pyramid(&w.conn, data, &w.plan, &[1024, 2048, 4096]);
}

fn files_named<'a>(input: &'a checkflat_report::ReportInput, prefix: &str) -> Vec<&'a str> {
    input.files.iter().map(|f| f.0.as_str()).filter(|n| n.starts_with(prefix)).collect()
}

/// D-033: every closed entry has the plan crop and its pin's label, and no photo and no overview
/// of its own; the open ones are as before.
#[test]
fn each_closed_entry_has_its_crop_with_the_pin_label_and_no_photo_or_overview() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let w = world(data);
    with_tiles(&w, data);
    let input = prepare(data, collect_in(&w, data, Lang::Pt, None)).unwrap();
    let d = &input.data;
    assert_eq!(d.closed.len(), 3);
    for c in &d.closed {
        let crop = c.crop.as_ref().unwrap_or_else(|| panic!("{} has no crop", c.display_ref));
        assert!(crop.file.starts_with("img/closed-crop-"), "{}", crop.file);
        assert!((0.0..=1.0).contains(&crop.pin_x) && (0.0..=1.0).contains(&crop.pin_y));
    }
    assert_eq!(d.closed.iter().map(|c| c.marker.as_str()).collect::<Vec<_>>(), ["A-01", "A-02", "B-01"], "the label the app's pin shows");
    // Open: 3 crops, 3 photos, one overview; closed: 3 crops and nothing else.
    assert_eq!(files_named(&input, "img/crop-").len(), 3);
    assert_eq!(files_named(&input, "img/closed-crop-").len(), 3);
    assert_eq!(files_named(&input, "img/photo-").len(), 3, "only the open observations' photos");
    assert_eq!(files_named(&input, "img/overview-").len(), 1, "one per plan, for the open ones");
    assert_eq!((input.stats.observations, input.stats.closed, input.stats.photos, input.stats.without_snapshot), (3, 3, 3, 0));
    // The PDF prints them, with the label on the pin.
    let rest = text_of(&render(&input).unwrap().pdf)[1..].concat();
    let closed_text = &rest[rest.find("Observações fechadas").unwrap()..];
    for want in ["A-01", "A-02", "B-01", "LAM-A-01", "Aberta na Visita 1"] {
        assert!(closed_text.contains(want), "closed section lacks {want:?}: {closed_text}");
    }
    assert!(!closed_text.contains("Planta não preparada"), "{closed_text}");
}

/// The crop is one function for both sections: the same observation open and closed gets the same
/// window, the same pin and the same aspect, but a closed one is 600 px on its long side and an
/// open one 800 (D-033: the closed section grows for the project's life and the compile holds
/// every crop).
#[test]
fn a_closed_crop_is_the_same_window_at_600_px_and_the_open_one_at_800() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let w = world(data);
    with_tiles(&w, data);
    let crop_of = |input: &checkflat_report::ReportInput, section_closed: bool, ref_: &str| {
        let c = if section_closed {
            input.data.closed.iter().find(|c| c.display_ref == ref_).unwrap().crop.clone().unwrap()
        } else {
            input.data.observations.iter().find(|o| o.display_ref == ref_).unwrap().crop.clone().unwrap()
        };
        let png = input.files.iter().find(|f| f.0 == c.file).unwrap().1.clone();
        let img = image::load_from_memory(&png).unwrap();
        ((c.pin_x, c.pin_y, c.aspect), image::GenericImageView::dimensions(&img))
    };
    let closed = prepare(data, collect_in(&w, data, Lang::Pt, None)).unwrap();
    let (pin_closed, (cw, ch)) = crop_of(&closed, true, "LAM-A-02");
    assert_eq!(cw.max(ch), 600, "closed: {cw}×{ch}");
    // Visita 3 is open: reopen a2 there (it was closed in Visita 3 itself, an undo) and compare.
    observations::reopen(&w.conn, &w.ids["a2"]).unwrap();
    let open = prepare(data, collect_in(&w, data, Lang::Pt, None)).unwrap();
    let (pin_open, (ow, oh)) = crop_of(&open, false, "LAM-A-02");
    assert_eq!(ow.max(oh), 800, "open: {ow}×{oh}");
    assert_eq!(pin_open, pin_closed, "same pin, same aspect");
}

/// The audit (Martín, 2026-12-17): `resolved_at` is the only thing that makes an observation
/// closed. a1 was closed in Visita 2 and is reopened in Visita 3, so it has no `resolved_at` and
/// still has `resolved_visit_id`; each reader of those columns must see an open observation.
#[test]
fn a_reopened_observation_is_open_everywhere() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let w = world(data);
    with_tiles(&w, data);
    let a1 = &w.ids["a1"];
    let before = observations::get(&w.conn, a1).unwrap();
    assert_eq!((before.resolved_visit_number, before.resolved_at.is_some()), (Some(2), true));
    let re = observations::reopen(&w.conn, a1).unwrap();
    assert!(re.resolved_at.is_none() && re.resolved_visit_id == before.resolved_visit_id, "the premise: open, closing visit kept");

    // Core: lists, the visit's counts, the Fractions summary (what the project and report cards say).
    let ids = |list: Vec<Observation>| list.into_iter().map(|o| o.id).collect::<Vec<_>>();
    assert!(ids(observations::list_open_for_project(&w.conn, &w.pid).unwrap()).contains(a1));
    assert!(!ids(observations::list_closed_for_project(&w.conn, &w.pid).unwrap()).contains(a1));
    assert!(observations::list_for_plan(&w.conn, &w.plan.id).unwrap().iter().any(|o| &o.id == a1 && o.resolved_at.is_none()), "the plan's pin is not green");
    let s = visits::status(&w.conn, &w.pid).unwrap();
    // Open now: n1, a1, a3, a4; resolved in Visita 3: a2 only; a1 (kept Visita 2) is not counted there.
    assert_eq!((s.open_total, s.resolved_here, s.carried_open, s.new_here), (4, 1, 3, 1));
    let sum: Vec<_> = fractions::summary(&w.conn, &w.pid).unwrap().into_iter().map(|f| (f.code, f.count, f.closed)).collect();
    assert_eq!(sum, [("".to_string(), 1, 0), ("A".into(), 3, 1), ("B".into(), 0, 1)]);
    // Visita 2 has the kept pointer but is closed and used: the discard rule does not count a
    // reopened observation as resolved there, and a closed visit never goes anyway.
    assert_eq!(visits::discard(&w.conn, &w.visits[1].id).unwrap_err().code(), "visit_in_use");

    // Report: collect puts it with the open ones and freezes its sequence, and out of the closed ones.
    let src = collect_in(&w, data, Lang::Pt, None);
    assert!(src.observations.iter().any(|(o, _)| &o.id == a1) && !src.closed.iter().any(|o| &o.id == a1));
    assert!(sequences::frozen_keys(&w.conn, &w.pid).unwrap().contains(&"A".to_string()));
    let input = prepare(data, src).unwrap();
    let d = &input.data;
    let open: Vec<_> = d.observations.iter().map(|o| o.display_ref.as_str()).collect();
    assert_eq!(open, ["LAM-01", "LAM-A-01", "LAM-A-03", "LAM-A-04"]);
    assert_eq!(d.closed.iter().map(|c| c.display_ref.as_str()).collect::<Vec<_>>(), ["LAM-A-02", "LAM-B-01"]);
    assert_eq!(d.closed_here.iter().map(|c| c.display_ref.as_str()).collect::<Vec<_>>(), ["LAM-A-02"], "the cover lists what this visit closed, not what it reopened");
    assert_eq!(d.closed_title, "Observações fechadas (2)");
    let note = |r: &str| d.observations.iter().find(|o| o.display_ref == r).unwrap().reopened.clone();
    assert_eq!(note("LAM-A-01"), "Reaberta · fechada na Visita 2 · 10.12.2026");
    assert_eq!(note("LAM-A-03"), "", "an observation that was never closed has no line");
    // The PDF says the same.
    let pages = text_of(&render(&input).unwrap().pdf);
    let cover = &pages[0];
    assert!(cover.contains("Fechadas nesta visita (1)") && cover.contains("LAM-A-02") && !cover.contains("LAM-A-01"), "{cover}");
    let body = pages[1..].concat();
    let closed_at = body.find("Observações fechadas (2)").unwrap();
    assert!(body.find("LAM-A-01").unwrap() < closed_at, "a1 is among the open ones");
    assert!(!body[closed_at..].contains("LAM-A-01"), "and not in the closed section: {}", &body[closed_at..]);
    assert!(body.contains("Reaberta · fechada na Visita 2 · 10.12.2026"));
    // Its entry has the photos of an open one and a crop.
    let entry = d.observations.iter().find(|o| o.display_ref == "LAM-A-01").unwrap();
    assert_eq!((entry.photos.len(), entry.crop.is_some(), entry.overview.is_some()), (1, true, true));
}

/// One observation through five visits (the table of the plan, section 3): a report made in each
/// says what that visit knew. The crop is the same bytes whether open or closed.
#[test]
fn closed_reopened_and_closed_again_is_reported_by_the_visit_it_is_made_in() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let conn = common::open(data);
    let pid = common::project(&conn, "Edifício Alvalade", "");
    projects::update_ref_settings(&conn, &pid, "LAM", DEFAULT_TEMPLATE, Scope::Project).unwrap();
    let plan = common::plan(&conn, data, &pid, "Piso 1", common::A4);
    common::pyramid(&conn, data, &plan, &[1024, 2048, 4096]);
    let report = |lang| prepare(data, collect(&conn, data, &pid, lang, "UTC", 0, None).unwrap()).unwrap();
    let cover_and_rest = |input: &checkflat_report::ReportInput| {
        let mut pages = text_of(&render(input).unwrap().pdf);
        let cover = pages.remove(0);
        (cover, pages.concat())
    };

    let v1 = visits::start(&conn, &pid, "2026-12-01", "").unwrap();
    let x = common::observation(&conn, data, &plan, 0.4, 0.4, "x: fissura", &[common::photo_seeded(data, 120, 90, "2026-12-01T10:00:00.000Z", 1)]);
    visits::close(&conn, &v1.id).unwrap();

    // V2: closed in it. On the cover and in the closed section.
    let v2 = visits::start(&conn, &pid, "2026-12-10", "").unwrap();
    observations::resolve(&conn, &x).unwrap();
    let r2 = report(Lang::Pt);
    let (cover, rest) = cover_and_rest(&r2);
    assert!(cover.contains("Fechadas nesta visita (1)") && cover.contains("LAM-01"), "{cover}");
    assert!(rest.contains("Fechada na Visita 2 · 10.12.2026") && !rest.contains("Reaberta"), "{rest}");
    assert!(r2.data.observations.is_empty() && r2.data.closed.len() == 1);
    let closed_crop = {
        let f = &r2.data.closed[0].crop.as_ref().unwrap().file;
        r2.files.iter().find(|x| &x.0 == f).unwrap().1.clone()
    };
    visits::close(&conn, &v2.id).unwrap();

    // V3: reopened. Open again, with the note, not on the cover, no closed section.
    let v3 = visits::start(&conn, &pid, "2026-12-16", "").unwrap();
    observations::reopen(&conn, &x).unwrap();
    let r3 = report(Lang::Pt);
    let (cover, rest) = cover_and_rest(&r3);
    assert!(!cover.contains("Fechadas nesta visita"), "{cover}");
    assert!(rest.contains("Reaberta · fechada na Visita 2 · 10.12.2026") && !rest.contains("Observações fechadas"), "{rest}");
    assert_eq!((r3.data.observations.len(), r3.data.closed.len()), (1, 0));
    assert_eq!(r3.data.observations[0].reopened, "Reaberta · fechada na Visita 2 · 10.12.2026");
    let open_crop = {
        let f = &r3.data.observations[0].crop.as_ref().unwrap().file;
        r3.files.iter().find(|x| &x.0 == f).unwrap().1.clone()
    };
    // The same window, at 800 px open and 600 px closed (the other test checks the sizes).
    let (open_img, closed_img) = (image::load_from_memory(&open_crop).unwrap(), image::load_from_memory(&closed_crop).unwrap());
    assert!(image::GenericImageView::dimensions(&closed_img).0 < image::GenericImageView::dimensions(&open_img).0);
    // English says it in English.
    assert_eq!(report(Lang::En).data.observations[0].reopened, "Reopened · closed in visit 2 · 10.12.2026");
    visits::close(&conn, &v3.id).unwrap();

    // V4: closed again. On the cover, closed in Visita 4 (the old closure is gone).
    let v4 = visits::start(&conn, &pid, "2026-12-20", "").unwrap();
    observations::resolve(&conn, &x).unwrap();
    let r4 = report(Lang::Pt);
    let (cover, rest) = cover_and_rest(&r4);
    assert!(cover.contains("Fechadas nesta visita (1)") && cover.contains("LAM-01"), "{cover}");
    assert!(rest.contains("Fechada na Visita 4 · 20.12.2026") && !rest.contains("Visita 2") && !rest.contains("Reaberta"), "{rest}");
    visits::close(&conn, &v4.id).unwrap();

    // V5: still closed in Visita 4; the cover does not list it again.
    visits::start(&conn, &pid, "2026-12-22", "").unwrap();
    let r5 = report(Lang::Pt);
    let (cover, rest) = cover_and_rest(&r5);
    assert!(!cover.contains("Fechadas nesta visita"), "{cover}");
    assert!(rest.contains("Observações fechadas (1)") && rest.contains("Fechada na Visita 4 · 20.12.2026"), "{rest}");
    assert_eq!(observations::list_for_project(&conn, &pid).unwrap().len(), 1, "one observation, one number, all along");
}

/// The closed section's layout, with crops: each entry's ID, its text and its crop are on one page
/// (two entries to a page when they are short), and a description taller than the crop goes under
/// it instead of making the entry run past the page.
#[test]
fn closed_entries_stay_whole_on_a_page_two_to_a_page() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let w = world(data);
    with_tiles(&w, data);
    for key in ["n1", "a3", "a4"] {
        observations::resolve(&w.conn, &w.ids[key]).unwrap();
    }
    // Ten entries with descriptions from one line to about 25, each ending in a marker; the longer
    // ones are taller than the 80 mm crop and go below it.
    let lines = [1, 3, 25, 2, 6, 1, 18, 4, 1, 10];
    for (k, key) in ["a1", "a2", "b1", "n1", "a3", "a4"].iter().enumerate() {
        let text = format!("{} E{k}E", "Fissura horizontal na parede da sala, junto ao rodapé.\n".repeat(lines[k]));
        observations::update_observation(&w.conn, data, &w.ids[key], &text, &[], &[], &[]).unwrap();
    }
    // Four more closed ones so there are ten.
    for (k, n) in (6..10).zip(0u32..) {
        let text = format!("{} E{k}E", "Pintura por refazer no teto do quarto, com manchas.\n".repeat(lines[k]));
        let id = common::observation_in(&w.conn, data, &w.plan, 0.2 + 0.1 * f64::from(n), 0.7, "A", &text, &[common::photo_seeded(data, 120, 90, "2026-12-16T10:00:00.000Z", 20 + n)]);
        observations::resolve(&w.conn, &id).unwrap();
    }
    let input = prepare(data, collect_in(&w, data, Lang::Pt, None)).unwrap();
    assert_eq!((input.data.closed.len(), files_named(&input, "img/closed-crop-").len()), (10, 10));
    let pdf = render(&input).unwrap().pdf;
    let doc = lopdf::Document::load_mem(&pdf).unwrap();
    let pages = text_of(&pdf);
    // Each entry's first line and its last marker are on one page.
    let entry_pages: Vec<u32> = input.data.closed.iter().map(|c| {
        let idx = (0..pages.len()).filter(|&p| pages[p].contains(&format!("ID: {}", c.display_ref))).collect::<Vec<_>>();
        assert_eq!(idx.len(), 1, "{} printed once: {idx:?}", c.display_ref);
        idx[0] as u32 + 1
    }).collect();
    for (k, c) in input.data.closed.iter().enumerate() {
        let text = &c.description;
        let marker = text.rsplit(' ').next().unwrap();
        assert!(pages[entry_pages[k] as usize - 1].contains(marker), "{}: its text ({marker}) is on the page of its ID", c.display_ref);
    }
    // On every page of the section: as many crops as entries, and at least one page has two.
    let mut per_page = std::collections::BTreeMap::<u32, usize>::new();
    for p in &entry_pages {
        *per_page.entry(*p).or_default() += 1;
    }
    for (page, n) in &per_page {
        // Drawn images (`Do`), not distinct ones: Typst shares identical bytes between entries.
        let content = lopdf::content::Content::decode(&doc.get_page_content(doc.get_pages()[page])).unwrap();
        let images = content.operations.iter().filter(|o| o.operator == "Do").count();
        assert_eq!(images, *n, "page {page}: a crop for each of its {n} entries");
    }
    assert!(per_page.values().any(|&n| n >= 2), "short entries share a page: {per_page:?}");
    assert!(per_page.values().all(|&n| n <= 3), "{per_page:?}");
}

/// Sprint 8b (D-035): the project exported on the phone and imported on the laptop gives the same
/// report, once the laptop has the plan's tiles: open, closed and reopened, refs, visits, captions.
#[test]
fn the_report_is_the_same_after_an_export_and_an_import() {
    use checkflat_core::archive::{export, import};
    let (phone, laptop) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let w = world(phone.path());
    observations::reopen(&w.conn, &w.ids["a1"]).unwrap();
    common::pyramid(&w.conn, phone.path(), &w.plan, &[1024, 2048]);
    let share = phone.path().join("cache/reports");
    let e = export::export(&w.conn, phone.path(), &w.pid, &share, "2026-12-28", "0.2.0").unwrap();

    let conn = common::open(laptop.path());
    let file = std::fs::File::open(export::exported(&share, &w.pid, &e.id).unwrap()).unwrap();
    let token = import::stage(laptop.path(), file).unwrap();
    import::import(&conn, laptop.path(), &token, &import::Choice::New).unwrap();
    common::pyramid(&conn, laptop.path(), &w.plan, &[1024, 2048]);

    let report = |conn: &Connection, data: &Path, selection: Option<&[String]>| {
        let mut source = collect(conn, data, &w.pid, Lang::Pt, "UTC", 0, selection).unwrap();
        source.created_at = "2026-12-28T10:00:00.000Z".into();
        text_of(&render(&prepare(data, source).unwrap()).unwrap().pdf)
    };
    let (there, here) = (report(&w.conn, phone.path(), None), report(&conn, laptop.path(), None));
    assert_eq!(there, here);
    let all = here.join("\n");
    assert!(all.contains("Reaberta · fechada na Visita 2 · 10.12.2026") && all.contains("Observações fechadas") && all.contains("a4: porta com folga"), "{all}");
    let b = [String::from("B")];
    assert_eq!(report(&w.conn, phone.path(), Some(&b)), report(&conn, laptop.path(), Some(&b)), "one fraction");
}

/// A made-up project exported by the 0.2.0 APK on the emulator (`checkflat-core/tests/archive.rs`),
/// reported on this system: on the Windows job, an Android archive in a Windows report.
#[test]
fn an_archive_from_the_android_app_gives_a_report() {
    use checkflat_core::archive::import;
    let laptop = tempfile::tempdir().unwrap();
    let conn = common::open(laptop.path());
    let file: &[u8] = include_bytes!("../../checkflat-core/tests/fixtures/android-0.2.0.zip");
    let token = import::stage(laptop.path(), file).unwrap();
    let pid = import::import(&conn, laptop.path(), &token, &import::Choice::New).unwrap();
    for plan in checkflat_core::repo::plans::list_for_project(&conn, &pid).unwrap() {
        common::pyramid(&conn, laptop.path(), &plan, &[1024, 2048]);
    }
    let source = collect(&conn, laptop.path(), &pid, Lang::Pt, "Europe/Lisbon", 0, None).unwrap();
    let all = text_of(&render(&prepare(laptop.path(), source).unwrap()).unwrap().pdf).join("\n");
    for text in ["Edifício Exemplo", "EX-Ático-04", "Rodapé solto", "EX-Loja-02", "Observações fechadas", "EX-R/C-01", "Humidade na parede"] {
        assert!(all.contains(text), "{text:?} in {all}");
    }
}
