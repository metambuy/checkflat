//! Report content. [`collect`] reads everything the report needs from the database (rows only,
//! fast, under the connection lock); [`prepare`] turns it into the template's data plus the image
//! files (tile manifests verified on disk, snapshots from the tile cache, photos through the
//! annotation hook), with no database access.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use checkflat_core::annotation;
use checkflat_core::i18n::{t, Lang};
use checkflat_core::models::{Observation, Photo, Plan, Project, Visit};
use checkflat_core::paths::plan_tiles_dir;
use checkflat_core::refs;
use checkflat_core::repo::tiles::{self, TileManifest};
use checkflat_core::repo::sequences::{self, FreezeSource};
use checkflat_core::repo::{fractions, observations, photos, plans, projects, visits};
use checkflat_core::reports::{fraction_names, ReportVisit};
use checkflat_core::CoreError;
use checkflat_core::rusqlite::Connection;
use serde::Serialize;

use crate::snapshot;
use crate::time::Clock;
use crate::{annotate, Result};

pub struct PlanSource {
    pub plan: Plan,
    /// The plan's tile cache; [`prepare`] reads and verifies its manifest (a plan never opened on
    /// this device has none).
    pub tiles_dir: PathBuf,
}

/// Everything read from the database for one report.
pub struct ReportSource {
    pub project: Project,
    pub lang: Lang,
    pub clock: Clock,
    /// When the report was made (UTC RFC 3339, taken in [`collect`]): the cover's date, the date in
    /// the file name and the metadata's `createdAt` all come from this one instant (D-028).
    pub created_at: String,
    /// The fractions the report includes (canonical codes, `""` = observations without a fraction),
    /// `None` = all of them (D-030).
    pub fractions: Option<Vec<String>>,
    /// The same, as the cover and the file name say it, in the report's language: `Todas`/`All`, or
    /// the codes in natural order with the blank fraction first (`Sem fração`/`No fraction`).
    pub fraction_names: Vec<String>,
    pub plans: Vec<PlanSource>,
    /// The included open observations by reference — fraction (natural order, blank first), then
    /// number — each with its photos in the order they were added (D-030, replacing "newest first").
    pub observations: Vec<(Observation, Vec<Photo>)>,
    /// The visit the report is made in: the open one, else the latest (D-032); `None` when the
    /// project has had none.
    pub visit: Option<Visit>,
    /// The project's visits, so a closed observation can say which one opened and closed it.
    pub visits: Vec<Visit>,
    /// Every closed observation of the selected fractions since the project started, by reference
    /// like the open ones; the report prints them without photos but with the plan crop (client
    /// 2026-10-01 and 2026-12-17, D-032, D-033). "Closed" is `resolved_at` alone: an observation a
    /// later visit reopened is in `observations`, not here, whatever `resolved_visit_id` says.
    pub closed: Vec<Observation>,
}

impl ReportSource {
    /// The visit as the report's metadata names it.
    pub fn report_visit(&self) -> Option<ReportVisit> {
        self.visit.as_ref().map(|v| ReportVisit { id: v.id.clone(), number: v.number, date: v.date.clone() })
    }
}

/// The selection as the project's canonical codes: each `""` or a code the project knows (listed, or
/// carried by its observations: the chips the card offers, [`fractions::known`]; matched like
/// everywhere, Unicode case-insensitively), no duplicates, in natural order. An empty
/// selection or an unknown code is refused: a report of nothing, or of a typo, is a mistake.
pub(crate) fn resolve_selection(conn: &Connection, project_id: &str, codes: &[String]) -> Result<Vec<String>> {
    if codes.is_empty() {
        return Err(CoreError::Validation("no fraction selected".into()).into());
    }
    let mut out: Vec<String> = Vec::new();
    for code in codes {
        let code = refs::validate_code(code)?;
        let canonical = if code.is_empty() {
            code
        } else {
            fractions::known(conn, project_id, &code)?.ok_or_else(|| CoreError::Validation(format!("unknown fraction: {code}")))?
        };
        if !out.contains(&canonical) {
            out.push(canonical);
        }
    }
    out.sort_by(|a, b| refs::fraction_cmp(a, b));
    Ok(out)
}

/// Whether a report of this (resolved) selection includes the observation; `None` = all fractions.
pub(crate) fn in_selection(selection: Option<&[String]>, o: &Observation) -> bool {
    selection.is_none_or(|sel| sel.iter().any(|c| c.to_lowercase() == o.fraction.to_lowercase()))
}

/// `zone`: IANA time-zone name of the device; `utc_offset_min`: its current offset (fallback);
/// `selection`: the fractions to include, `None` for all (D-030).
///
/// Also **freezes the numbering sequences of the observations it returns**, open and closed
/// (D-031, D-032), through
/// [`sequences::freeze`], in one transaction with the reads: the refs the PDF will print can then
/// never change, not even by a delete during the render. A run that fails or is killed after
/// this point still froze them (the safe side: gaps stay; Martín's decision 1, 2026-12-14). A
/// report with no observations freezes nothing, and an error here (a refused selection) rolls
/// everything back. `conn` must not be inside a transaction already.
pub fn collect(conn: &Connection, data_dir: &Path, project_id: &str, lang: Lang, zone: &str, utc_offset_min: i32, selection: Option<&[String]>) -> Result<ReportSource> {
    let tx = conn.unchecked_transaction().map_err(CoreError::from)?;
    let mut source = read_source(&tx, data_dir, project_id, lang, zone, utc_offset_min, selection)?;
    // The closed section prints refs too (D-032), so its sequences freeze like the open ones.
    let keys = source.observations.iter().map(|(o, _)| o.seq_key.as_str()).chain(source.closed.iter().map(|o| o.seq_key.as_str()));
    sequences::freeze(&tx, project_id, keys, FreezeSource::Report)?;
    tx.commit().map_err(CoreError::from)?;
    for o in source.observations.iter_mut().map(|(o, _)| o).chain(source.closed.iter_mut()) {
        o.provisional = false;
    }
    Ok(source)
}

fn read_source(conn: &Connection, data_dir: &Path, project_id: &str, lang: Lang, zone: &str, utc_offset_min: i32, selection: Option<&[String]>) -> Result<ReportSource> {
    let project = projects::get(conn, project_id)?;
    let selection = selection.map(|codes| resolve_selection(conn, project_id, codes)).transpose()?;
    let plans = plans::list_for_project(conn, project_id)?
        .into_iter()
        .map(|plan| PlanSource { tiles_dir: plan_tiles_dir(&plan.project_id, &plan.id).resolve(data_dir), plan })
        .collect();
    // The same selection and the same order for the open and the closed observations.
    let select = |mut list: Vec<Observation>| {
        list.retain(|o| in_selection(selection.as_deref(), o));
        list.sort_by(|a, b| refs::fraction_cmp(&a.fraction, &b.fraction).then(a.seq.cmp(&b.seq)).then_with(|| a.id.cmp(&b.id)));
        list
    };
    let open = select(observations::list_open_for_project(conn, project_id)?);
    let closed = select(observations::list_closed_for_project(conn, project_id)?);
    let observations = open
        .into_iter()
        .map(|o| Ok((photos::list_for_observation(conn, &o.id)?, o)))
        .map(|r: Result<_>| r.map(|(p, o)| (o, p)))
        .collect::<Result<Vec<_>>>()?;
    let fraction_names = fraction_names(selection.as_deref(), &t(lang, "report.fractions_all", &[]), &t(lang, "report.no_fraction", &[]));
    Ok(ReportSource {
        project,
        lang,
        clock: Clock::new(zone, utc_offset_min),
        created_at: checkflat_core::clock::now_iso(),
        fractions: selection,
        fraction_names,
        plans,
        observations,
        visit: visits::current(conn, project_id)?,
        visits: visits::list(conn, project_id)?,
        closed,
    })
}

// ---- what the template sees (`sys.inputs.data`, JSON) ----

#[derive(Debug, Clone, Serialize)]
pub struct ReportData {
    pub lang: &'static str,
    pub region: Option<&'static str>,
    pub title: String,
    pub date: String,
    /// The fractions the report includes, as the cover says them: `Todas` or the codes.
    pub fractions: String,
    pub project: ProjectData,
    pub labels: Labels,
    /// The visit the report is made in (D-032); `None` for a project with no visit.
    pub visit: Option<VisitData>,
    /// "Closed in this visit (n)" / "Fechadas nesta visita (n)", and the list under it (the cover).
    pub closed_here_title: String,
    pub closed_here: Vec<ClosedHereData>,
    pub observations: Vec<ObservationData>,
    /// "Closed observations (n)": the separate section after the open ones, without photos.
    pub closed_title: String,
    pub closed: Vec<ClosedData>,
}

/// The cover's visit line, and the attendees only when someone is named.
#[derive(Debug, Clone, Serialize)]
pub struct VisitData {
    /// `Visita 2 · 16.12.2026`.
    pub label: String,
    pub attendees: String,
}

/// One line of the cover's list of what this visit closed.
#[derive(Debug, Clone, Serialize)]
pub struct ClosedHereData {
    #[serde(rename = "ref")]
    pub display_ref: String,
    pub plan_title: String,
    /// The start of the description, on one line.
    pub text: String,
}

/// One closed observation of the closed section: no photos, no overview; the plan crop with the
/// pin's label, as an open observation has it.
#[derive(Debug, Clone, Serialize)]
pub struct ClosedData {
    #[serde(rename = "ref")]
    pub display_ref: String,
    pub marker: String,
    pub plan_title: String,
    pub crop: Option<CropData>,
    pub description: String,
    /// `Aberta na Visita 1 · 10.12.2026`.
    pub opened: String,
    /// `Fechada na Visita 2 · 16.12.2026`.
    pub closed: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProjectData {
    pub name: String,
    pub address: String,
    pub code: String,
}

/// Translated in Rust (`i18n::t`), so the template never reads the string files.
#[derive(Debug, Clone, Serialize)]
pub struct Labels {
    pub date: String,
    pub fractions: String,
    pub id: String,
    pub plan: String,
    pub description: String,
    pub images: String,
    pub no_snapshot: String,
    pub no_observations: String,
    pub attendees: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ObservationData {
    #[serde(rename = "ref")]
    pub display_ref: String,
    /// The short label the app's pin shows (`refs::marker`); the crop's pin carries it too.
    pub marker: String,
    pub plan_title: String,
    pub description: String,
    /// `Reaberta · fechada na Visita 2 · 10.12.2026` for an observation a later visit reopened
    /// (its `resolved_visit_id` kept, D-033); empty for every other.
    pub reopened: String,
    pub crop: Option<CropData>,
    pub overview: Option<OverviewData>,
    pub photos: Vec<PhotoData>,
}

/// The crop image and where the pin sits in it (fractions of its width/height).
#[derive(Debug, Clone, Serialize)]
pub struct CropData {
    pub file: String,
    pub aspect: f64,
    pub pin_x: f64,
    pub pin_y: f64,
}

/// The plan's overview image and the crop window to outline on it (fractions).
#[derive(Debug, Clone, Serialize)]
pub struct OverviewData {
    pub file: String,
    pub aspect: f64,
    pub box_x: f64,
    pub box_y: f64,
    pub box_w: f64,
    pub box_h: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct PhotoData {
    pub file: String,
    /// Height over width; the frame is sized from it (portrait photos are height-capped).
    pub aspect: f64,
    /// `n. dd.mm.yyyy hh:mm`, local time.
    pub caption: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub observations: usize,
    /// Closed observations printed with a plan crop (the closed section, D-033).
    pub closed: usize,
    pub photos: usize,
    /// Photos whose file could not be read or decoded; the report leaves them out.
    pub skipped_photos: usize,
    /// Observations, open or closed, without a plan snapshot (plan not prepared on this device).
    pub without_snapshot: usize,
    pub snapshot_ms: u64,
    pub photo_ms: u64,
}

/// Template data plus the virtual files it references (`img/…`).
pub struct ReportInput {
    pub data: ReportData,
    pub files: Vec<(String, Vec<u8>)>,
    pub stats: Stats,
}

fn labels(lang: Lang) -> Labels {
    let s = |k: &str| t(lang, k, &[]);
    Labels {
        date: s("report.date"),
        fractions: s("report.fractions"),
        id: s("report.id"),
        plan: s("report.plan"),
        description: s("report.description"),
        images: s("report.images"),
        no_snapshot: s("report.no_snapshot"),
        no_observations: s("report.no_observations"),
        attendees: s("report.attendees"),
    }
}

/// The line of an open observation that a later visit reopened: where it had been closed. Empty for
/// the others, and for one whose closing visit is gone.
fn reopened_note(lang: Lang, o: &Observation) -> String {
    match (o.resolved_at.as_deref(), o.resolved_visit_number, o.resolved_visit_date.as_deref()) {
        (None, Some(number), Some(date)) => t(lang, "report.reopened", &[("number", &number.to_string()), ("date", &dmy(date))]),
        _ => String::new(),
    }
}

/// `yyyy-mm-dd` (a visit's date) as `dd.mm.yyyy`; anything else as it is.
fn dmy(date: &str) -> String {
    match date.split('-').collect::<Vec<_>>()[..] {
        [y, m, d] if y.len() == 4 && m.len() == 2 && d.len() == 2 => format!("{d}.{m}.{y}"),
        _ => date.to_string(),
    }
}

/// The start of a description on one line: whitespace collapsed, cut after `max` characters.
fn description_start(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = flat.chars().collect();
    if chars.len() <= max {
        flat
    } else {
        format!("{}…", chars[..max - 1].iter().collect::<String>().trim_end())
    }
}

/// The crop of one observation from its plan's tiles, as a file added to `files`: the same window
/// and encoding for an open and for a closed observation, longest side `px` ([`snapshot::CROP_PX`]
/// for an open one, [`snapshot::CLOSED_CROP_PX`] for a closed one, D-033). `None` when the crop cannot
/// be made (logged); the window is returned either way, for the overview's box.
fn make_crop(p: &PlanSource, manifest: &TileManifest, obs: &Observation, file: String, px: u32, files: &mut Vec<(String, Vec<u8>)>) -> (snapshot::Window, Option<CropData>) {
    let win = snapshot::window(obs.x_norm, obs.y_norm, manifest.width_pt, manifest.height_pt);
    let crop = snapshot::crop_level(manifest, px)
        .map(|level| snapshot::crop(&p.tiles_dir, level, &win, px))
        .transpose()
        .unwrap_or_else(|e| {
            log::warn!("observation {}: crop failed ({e}); shown without", obs.display_ref);
            None
        })
        .map(|s| {
            let (pin_x, pin_y) = snapshot::pin_in_window(&win, obs.x_norm, obs.y_norm);
            let data = CropData { file: file.clone(), aspect: s.aspect(), pin_x, pin_y };
            files.push((file, s.png));
            data
        });
    (win, crop)
}

/// Image work, no database: the tile manifests are read and verified here (one `stat` per tile
/// file), then snapshots and photos. Overviews are made once per plan and shared by its
/// observations.
pub fn prepare(data_dir: &Path, src: ReportSource) -> Result<ReportInput> {
    let ReportSource { project, lang, clock, created_at, fraction_names, plans, observations, visit, visits, closed, .. } = src;
    let plan_titles: HashMap<String, String> = plans.iter().map(|p| (p.plan.id.clone(), p.plan.title.clone())).collect();
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut stats = Stats { observations: observations.len(), ..Stats::default() };
    let plans: HashMap<&str, (&PlanSource, Option<TileManifest>)> =
        plans.iter().map(|p| (p.plan.id.as_str(), (p, tiles::read_manifest(&p.tiles_dir)))).collect();
    let mut overviews: HashMap<String, Option<(String, f64)>> = HashMap::new();

    let mut out = Vec::with_capacity(observations.len());
    for (i, (obs, photos)) in observations.iter().enumerate() {
        let plan = plans.get(obs.plan_id.as_str());
        let plan_title = plan.map(|(p, _)| p.plan.title.clone()).unwrap_or_default();

        let started = Instant::now();
        let (crop, overview) = match plan.and_then(|(p, m)| m.as_ref().map(|m| (*p, m))) {
            Some((p, manifest)) => {
                let (win, crop) = make_crop(p, manifest, obs, format!("img/crop-{i}.png"), snapshot::CROP_PX, &mut files);
                let overview = overviews
                    .entry(p.plan.id.clone())
                    .or_insert_with(|| match snapshot::overview(&p.tiles_dir, manifest) {
                        Ok(s) => {
                            let file = format!("img/overview-{}.png", files.len());
                            let aspect = s.aspect();
                            files.push((file.clone(), s.png));
                            Some((file, aspect))
                        }
                        Err(e) => {
                            log::warn!("plan {}: overview failed ({e})", p.plan.title);
                            None
                        }
                    })
                    .clone()
                    .map(|(file, aspect)| OverviewData { file, aspect, box_x: win.x, box_y: win.y, box_w: win.w, box_h: win.h });
                (crop, overview)
            }
            None => (None, None),
        };
        if crop.is_none() {
            stats.without_snapshot += 1;
        }
        stats.snapshot_ms += started.elapsed().as_millis() as u64;

        let started = Instant::now();
        let mut photo_data = Vec::with_capacity(photos.len());
        for (j, photo) in photos.iter().enumerate() {
            // A stored annotation that no longer parses is logged and the photo shown without it.
            let annotation = annotation::parse_stored(photo.annotation_json.as_deref());
            let prepared = std::fs::read(photo.file_path.resolve(data_dir))
                .map_err(crate::ReportError::Io)
                .and_then(|bytes| annotate::report_photo(&bytes, annotation.as_ref()));
            match prepared {
                Ok(p) => {
                    let file = format!("img/photo-{i}-{j}.jpg");
                    photo_data.push(PhotoData {
                        file: file.clone(),
                        aspect: f64::from(p.height) / f64::from(p.width),
                        // Numbered over the photos actually shown: a skipped one leaves no gap.
                        caption: format!("{}. {}", photo_data.len() + 1, clock.date_time(&photo.taken_at)),
                    });
                    files.push((file, p.jpeg));
                    stats.photos += 1;
                }
                Err(e) => {
                    log::warn!("observation {}: photo {} skipped ({e})", obs.display_ref, photo.id);
                    stats.skipped_photos += 1;
                }
            }
        }
        stats.photo_ms += started.elapsed().as_millis() as u64;

        out.push(ObservationData {
            display_ref: obs.display_ref.clone(),
            marker: obs.marker.clone(),
            plan_title,
            description: obs.description.clone(),
            reopened: reopened_note(lang, obs),
            crop,
            overview,
            photos: photo_data,
        });
    }

    // The closed section: a crop each, from the tiles one at a time like the open ones, and no
    // photo and no overview (D-033). The cover's list is text.
    let n = |k: usize| k.to_string();
    let visit_label = |id: Option<&str>| id.and_then(|id| visits.iter().find(|v| v.id == id));
    let closed_data: Vec<ClosedData> = closed
        .iter()
        .enumerate()
        .map(|(k, o)| {
            let crop = match plans.get(o.plan_id.as_str()).and_then(|(p, m)| m.as_ref().map(|m| (*p, m))) {
                Some((p, manifest)) => make_crop(p, manifest, o, format!("img/closed-crop-{k}.png"), snapshot::CLOSED_CROP_PX, &mut files).1,
                None => None,
            };
            if crop.is_none() {
                stats.without_snapshot += 1;
            }
            let opened = match visit_label(o.created_visit_id.as_deref()) {
                Some(v) => t(lang, "report.opened_in", &[("number", &n(v.number as usize)), ("date", &dmy(&v.date))]),
                None => t(lang, "report.opened_on", &[("date", &clock.date(&o.created_at))]),
            };
            let closed = match (visit_label(o.resolved_visit_id.as_deref()), o.resolved_at.as_deref()) {
                (Some(v), _) => t(lang, "report.closed_in", &[("number", &n(v.number as usize)), ("date", &dmy(&v.date))]),
                (None, Some(at)) => t(lang, "report.closed_on", &[("date", &clock.date(at))]),
                (None, None) => String::new(),
            };
            ClosedData {
                display_ref: o.display_ref.clone(),
                marker: o.marker.clone(),
                crop,
                plan_title: plan_titles.get(&o.plan_id).cloned().unwrap_or_default(),
                description: o.description.clone(),
                opened,
                closed,
            }
        })
        .collect();
    stats.closed = closed_data.iter().filter(|c| c.crop.is_some()).count();
    let closed_here: Vec<ClosedHereData> = visit
        .as_ref()
        .map(|v| {
            closed
                .iter()
                .filter(|o| o.resolved_at.is_some() && o.resolved_visit_id.as_deref() == Some(v.id.as_str()))
                .map(|o| ClosedHereData {
                    display_ref: o.display_ref.clone(),
                    plan_title: plan_titles.get(&o.plan_id).cloned().unwrap_or_default(),
                    text: description_start(&o.description, 80),
                })
                .collect()
        })
        .unwrap_or_default();
    let visit_data = visit.as_ref().map(|v| VisitData {
        label: t(lang, "report.visit_line", &[("number", &n(v.number as usize)), ("date", &dmy(&v.date))]),
        attendees: v.attendees.clone(),
    });

    let data = ReportData {
        lang: lang.code(),
        region: match lang {
            Lang::Pt => Some("PT"),
            Lang::En => None,
        },
        title: t(lang, "report.title", &[]),
        date: clock.date(&created_at),
        fractions: fraction_names.join(", "),
        project: ProjectData { name: project.name, address: project.address, code: project.code },
        labels: labels(lang),
        visit: visit_data,
        closed_here_title: t(lang, "report.closed_here", &[("count", &n(closed_here.len()))]),
        closed_here,
        observations: out,
        closed_title: t(lang, "report.closed_title", &[("count", &n(closed_data.len()))]),
        closed: closed_data,
    };
    Ok(ReportInput { data, files, stats })
}
