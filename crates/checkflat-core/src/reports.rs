//! Generated reports: the history of PDFs per project, their metadata and the copies handed to
//! other apps (Sprint 5; metadata, readable names and share copies since Sprint 6a, D-028; the
//! history and the fraction selection since Sprint 7a, D-030).
//!
//! Layout under the app data dir: `reports/<project_id>-<stamp>.pdf` and its metadata
//! `reports/<project_id>-<stamp>.json` ([`ReportMeta`]), outside `projects/` and `tmp/`; the stamp
//! is the report's id. Every report is kept until the user deletes it ([`delete`]) or its project
//! goes. The startup sweep quarantines the files of projects that no longer exist and the leftovers
//! of an interrupted generation, and converts the single `reports/<project_id>.json` of v0.1
//! ([`sweep_orphans`]); it never removes a report whose metadata it cannot read.
//!
//! Open/Share hand another app a **copy** under the app cache dir,
//! `<cache>/reports/<project_id>/<stamp>/<readable name>` ([`share_copy`]): Tauri's data dir on
//! Android is the package root, which a FileProvider cannot serve, and the plugin's provider exposes
//! only the cache's `reports/` (and the camera's `captures/`) folder (D-028). The copy also carries
//! the name the recipient sees ([`display_name`]). Windows saves a copy where the user chooses
//! ([`save_copy`], D-029). Every file this module writes goes through [`write_via_part`].
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use crate::paths::{RelPath, SweepReport, REPORTS_DIR};
use crate::{ids, CoreError, Result};

/// The per-report metadata format (v1 was one `<project_id>.json` per project, D-028).
pub const META_VERSION: u32 = 2;
const LEGACY_META_VERSION: u32 = 1;

/// What is known about one report (`reports/<project_id>-<stamp>.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportMeta {
    pub v: u32,
    /// The report's id: the stamp of its file name.
    pub id: String,
    /// The stored PDF's file name in `reports/` (`<project_id>-<stamp>.pdf`).
    pub file: String,
    /// The name other apps show ([`display_name`]), fixed at generation: a later project rename
    /// does not change it under the PDF's own cover.
    pub name: String,
    /// `en` | `pt`.
    pub lang: String,
    /// The fractions the report includes, canonical codes with `""` for observations without a
    /// fraction; `None` = all of them (D-030).
    pub fractions: Option<Vec<String>>,
    /// The visit the report was made in (D-032), `None` for a report made before visits or in a
    /// project with none. Added without a new `v`: a reader of version 2 ignores the field, and a
    /// file without it reads as `None`, so no existing report disappears from the history.
    #[serde(default)]
    pub visit: Option<ReportVisit>,
    pub pages: usize,
    pub bytes: u64,
    /// UTC RFC 3339: when the report was generated; its cover date is this instant's local date.
    pub created_at: String,
    /// The report was made on another device and came with an imported project ([`adopt`], D-035): its
    /// PDF is there, not here. Added without a new `v`, like `visit`; written only when true.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pdf_elsewhere: bool,
}

/// The visit a report names on its cover: what the history shows ("Visita 2").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportVisit {
    pub id: String,
    pub number: i64,
    /// `yyyy-mm-dd`, the visit's own date.
    pub date: String,
}

/// The 6a/6b metadata, one per project. Read only to convert it ([`sweep_orphans`]).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyMeta {
    v: u32,
    file: String,
    name: String,
    lang: String,
    pages: usize,
    bytes: u64,
    created_at: String,
}

/// What the caller knows about a new report; [`write_report`] adds the id, file name and size.
#[derive(Debug, Clone)]
pub struct NewReport {
    pub name: String,
    pub lang: String,
    pub fractions: Option<Vec<String>>,
    pub visit: Option<ReportVisit>,
    pub pages: usize,
    pub created_at: String,
}

const PDF_PART: &str = ".pdf.part";
const META_EXT: &str = ".json";
const META_PART: &str = ".json.part";
/// Share copies older than this are removed before the next copy is made (the plugin's camera and
/// picker cache copies follow the same rule).
const SHARE_COPY_MAX_AGE: Duration = Duration::from_secs(24 * 3600);
/// Characters Windows refuses in file names, which some receiving apps also mangle.
const FORBIDDEN: &[char] = &['/', '\\', ':', '*', '?', '"', '<', '>', '|'];
/// The project-name part of a readable name, in bytes: file names are limited to 255 bytes, and
/// Portuguese letters take two.
const NAME_MAX_BYTES: usize = 100;
/// The fractions part of a readable name, in bytes.
const NAME_FRACTIONS_MAX_BYTES: usize = 60;
const NAME_FALLBACK: &str = "Checkflat";

fn check_id(project_id: &str) -> Result<()> {
    if ids::is_id(project_id) {
        Ok(())
    } else {
        Err(CoreError::Validation("invalid project id".into()))
    }
}

/// A report id: a [`crate::clock::now_compact`] value, ASCII letters and digits only (it goes into
/// file names and share-copy paths).
fn check_stamp(stamp: &str) -> Result<()> {
    if is_stamp(stamp) {
        Ok(())
    } else {
        Err(CoreError::Validation("invalid report id".into()))
    }
}

pub(crate) fn is_stamp(stamp: &str) -> bool {
    !stamp.is_empty() && stamp.len() <= 40 && stamp.chars().all(|c| c.is_ascii_alphanumeric())
}

/// The stored PDF: `reports/<project_id>-<stamp>.pdf`; `stamp` is a [`crate::clock::now_compact`]
/// value.
pub fn report_file(project_id: &str, stamp: &str) -> RelPath {
    RelPath::new(&format!("{REPORTS_DIR}/{project_id}-{stamp}.pdf")).expect("valid")
}

/// The report's metadata: `reports/<project_id>-<stamp>.json`.
pub fn meta_file(project_id: &str, stamp: &str) -> RelPath {
    RelPath::new(&format!("{REPORTS_DIR}/{project_id}-{stamp}{META_EXT}")).expect("valid")
}

/// The one metadata file per project of v0.1: `reports/<project_id>.json`.
fn legacy_meta_file(project_id: &str) -> RelPath {
    RelPath::new(&format!("{REPORTS_DIR}/{project_id}{META_EXT}")).expect("valid")
}

/// Control characters and `/ \ : * ? " < > |` become spaces, runs of whitespace one space.
fn clean_part(s: &str) -> String {
    let cleaned: String = s.chars().map(|c| if c.is_control() || FORBIDDEN.contains(&c) { ' ' } else { c }).collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `s` cut to `max` bytes on a character boundary.
fn cut(s: &str, max: usize) -> &str {
    let mut end = s.len().min(max);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// The fractions as the cover and the file name name them, in natural order with the blank fraction
/// first: `None` (all) is the single word `all`; a selection is its codes, `""` shown as `blank`.
pub fn fraction_names(selection: Option<&[String]>, all: &str, blank: &str) -> Vec<String> {
    let Some(codes) = selection else { return vec![all.to_string()] };
    let mut sorted: Vec<&String> = codes.iter().collect();
    sorted.sort_by(|a, b| crate::refs::fraction_cmp(a, b));
    sorted.dedup();
    sorted.into_iter().map(|c| if c.is_empty() { blank.to_string() } else { c.clone() }).collect()
}

/// The fractions part of a readable name: the names joined with `, `, cleaned like the project
/// name; over [`NAME_FRACTIONS_MAX_BYTES`] it keeps the first names that fit followed by ` +N` for
/// the N left out (a single name that is too long is cut).
fn fractions_part(names: &[String]) -> String {
    let parts: Vec<String> = names.iter().map(|n| clean_part(n)).filter(|n| !n.is_empty()).collect();
    if parts.is_empty() {
        return String::new();
    }
    for k in (1..=parts.len()).rev() {
        let mut s = parts[..k].join(", ");
        if k < parts.len() {
            s.push_str(&format!(" +{}", parts.len() - k));
        }
        if s.len() <= NAME_FRACTIONS_MAX_BYTES {
            return s;
        }
    }
    let rest = parts.len() - 1;
    let suffix = if rest > 0 { format!(" +{rest}") } else { String::new() };
    let first = cut(&parts[0], NAME_FRACTIONS_MAX_BYTES - suffix.len()).trim_end();
    format!("{first}{suffix}")
}

/// The project name as the start of a readable file name (also an exported project's, D-035).
pub(crate) fn name_base(project_name: &str) -> String {
    let collapsed = clean_part(project_name);
    let trimmed = cut(&collapsed, NAME_MAX_BYTES).trim_matches(|c: char| c == ' ' || c == '.' || c == '-');
    if trimmed.is_empty() { NAME_FALLBACK.to_string() } else { trimmed.to_string() }
}

/// The name a recipient sees: `"<project name> - <fractions> - <date> - <LANG>.pdf"`, `date` as
/// `yyyy-mm-dd`, `lang` the report's language code (`pt` → `PT`), so the EN and PT reports of one
/// day differ (Martín's P30 check, D-028). `fractions` are the names [`fraction_names`] gives
/// (`Todas`/`All`, or the codes), so the report of one apartment is told from the report of all.
/// The project name is cut to [`NAME_MAX_BYTES`] on a character boundary and then loses spaces,
/// dots and hyphens at both ends (no hidden file, no trailing space from the cut). Accents are
/// kept. An empty project name is [`NAME_FALLBACK`].
pub fn display_name(project_name: &str, fractions: &[String], date: &str, lang: &str) -> String {
    let base = name_base(project_name);
    let fractions = fractions_part(fractions);
    let sep = if fractions.is_empty() { String::new() } else { format!(" - {fractions}") };
    format!("{base}{sep} - {date} - {}.pdf", lang.to_ascii_uppercase())
}

/// A readable name as [`display_name`] makes it; anything else in the metadata is not used as a
/// file name.
pub(crate) fn is_safe_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name.ends_with(".pdf")
        && !name.starts_with('.')
        && !name.chars().any(|c| c.is_control() || FORBIDDEN.contains(&c))
}

/// The stored file a metadata entry may point at: `<project_id>-<stamp>.pdf`, nothing else.
fn is_own_file(project_id: &str, file: &str) -> bool {
    stamp_in(project_id, file).is_some()
}

/// The `<stamp>` of `<project_id>-<stamp>.pdf`.
fn stamp_in<'a>(project_id: &str, file: &'a str) -> Option<&'a str> {
    file.strip_prefix(project_id).and_then(|r| r.strip_prefix('-')).and_then(|r| r.strip_suffix(".pdf")).filter(|s| is_stamp(s))
}

/// The one writer of every file this module makes (the stored report and its metadata, share copies,
/// saved copies): creates `part`, lets `fill` write it, fsyncs, then renames it to `dest`; the part
/// file is removed on failure (a failed removal is logged unless there was nothing to remove). So
/// `dest` is always whole, and a rule about these writes (the Windows lock handling in D-029) is
/// changed once.
pub(crate) fn write_via_part(dest: &Path, part: &Path, fill: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>) -> std::io::Result<()> {
    let written = std::fs::File::create(part).and_then(|mut f| {
        fill(&mut f)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(part, dest)
    });
    if written.is_err() {
        if let Err(rm) = std::fs::remove_file(part) {
            if rm.kind() != std::io::ErrorKind::NotFound {
                log::warn!("could not remove {}: {rm}", part.display());
            }
        }
    }
    written
}

/// `<name>.part` next to `dest`.
pub(crate) fn part_of(dest: &Path) -> Result<PathBuf> {
    let Some(file_name) = dest.file_name() else { return Err(CoreError::Validation("path without a file name".into())) };
    let mut part_name = file_name.to_os_string();
    part_name.push(".part");
    Ok(dest.with_file_name(part_name))
}

/// Writes a generated report and its metadata; returns the PDF's absolute path and the metadata.
/// The PDF and then the JSON each go through [`write_via_part`]. **Nothing else is removed:** every
/// report is kept (D-030, replacing D-028's prune), so a failed generation leaves the history as it
/// was. If the metadata cannot be written, the new PDF is removed again and the error returned. A
/// `name` that is not a safe file name ([`display_name`] always makes one) is refused
/// (`Validation`) before anything is written: [`list`] would not show such a report, and
/// [`share_copy`] would not hand it out.
pub fn write_report(data_dir: &Path, project_id: &str, stamp: &str, pdf: &[u8], new: NewReport) -> Result<(PathBuf, ReportMeta)> {
    check_id(project_id)?;
    check_stamp(stamp)?;
    if !is_safe_name(&new.name) {
        return Err(CoreError::Validation(format!("report name not safe: {:?}", new.name)));
    }
    let dest = report_file(project_id, stamp).resolve(data_dir);
    let dir = dest.parent().expect("report_file has a parent").to_path_buf();
    std::fs::create_dir_all(&dir)?;
    let file = dest.file_name().expect("report_file has a name").to_string_lossy().into_owned();
    write_via_part(&dest, &part_of(&dest)?, |f| f.write_all(pdf))?;
    let meta = ReportMeta {
        v: META_VERSION,
        id: stamp.to_string(),
        file,
        name: new.name,
        lang: new.lang,
        fractions: new.fractions,
        visit: new.visit,
        pages: new.pages,
        bytes: pdf.len() as u64,
        created_at: new.created_at,
        pdf_elsewhere: false,
    };
    let json = serde_json::to_vec_pretty(&meta).map_err(|e| CoreError::Validation(format!("report metadata: {e}")))?;
    let meta_path = meta_file(project_id, stamp).resolve(data_dir);
    if let Err(e) = write_via_part(&meta_path, &part_of(&meta_path)?, |f| f.write_all(&json)) {
        if let Err(rm) = std::fs::remove_file(&dest) {
            log::warn!("could not remove {} after its metadata failed: {rm}", dest.display());
        }
        return Err(e.into());
    }
    Ok((dest, meta))
}

/// One report's metadata if it is readable and matches its files: this version, its id the stamp
/// of the file name, the PDF it names its own, a safe name, and the PDF there with the recorded
/// size (or known to be on another device). Anything else reads as `None` (a read never fails).
fn read_meta(data_dir: &Path, project_id: &str, stamp: &str) -> Option<ReportMeta> {
    let raw = std::fs::read(meta_file(project_id, stamp).resolve(data_dir)).ok()?;
    let meta: ReportMeta = match serde_json::from_slice(&raw) {
        Ok(m) => m,
        Err(_) => {
            log::warn!("report metadata {project_id}-{stamp} unreadable");
            return None;
        }
    };
    if meta.v != META_VERSION || meta.id != stamp || !is_own_file(project_id, &meta.file) || stamp_in(project_id, &meta.file) != Some(stamp) || !is_safe_name(&meta.name) {
        log::warn!("report metadata {project_id}-{stamp} not usable: {meta:?}");
        return None;
    }
    if meta.pdf_elsewhere {
        return Some(meta);
    }
    let pdf = data_dir.join(REPORTS_DIR).join(&meta.file);
    let ok = std::fs::symlink_metadata(&pdf).map(|m| m.file_type().is_file() && m.len() == meta.bytes).unwrap_or(false);
    ok.then_some(meta)
}

/// The project's reports, newest first (D-030). Reports whose metadata or PDF is missing or does
/// not match read as absent. Only an invalid project id is an error.
pub fn list(data_dir: &Path, project_id: &str) -> Result<Vec<ReportMeta>> {
    check_id(project_id)?;
    let Ok(entries) = std::fs::read_dir(data_dir.join(REPORTS_DIR)) else { return Ok(Vec::new()) };
    let mut out: Vec<ReportMeta> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let stamp = name.strip_prefix(project_id)?.strip_prefix('-')?.strip_suffix(META_EXT)?.to_string();
            is_stamp(&stamp).then_some(stamp)
        })
        .filter_map(|stamp| read_meta(data_dir, project_id, &stamp))
        .collect();
    out.sort_by(|a, b| b.id.cmp(&a.id));
    Ok(out)
}

/// One of the project's reports by id; `None` when there is none such (or it is unusable).
pub fn get(data_dir: &Path, project_id: &str, report_id: &str) -> Result<Option<ReportMeta>> {
    check_id(project_id)?;
    check_stamp(report_id)?;
    Ok(read_meta(data_dir, project_id, report_id))
}

/// Adds a report made on another device to the project's history (an imported project, D-035): its
/// metadata, with [`ReportMeta::pdf_elsewhere`]. A report already here stays as it is, so one made on
/// this device keeps its PDF.
pub(crate) fn adopt(data_dir: &Path, project_id: &str, r: &crate::archive::format::ReportRow) -> Result<()> {
    check_id(project_id)?;
    check_stamp(&r.id)?;
    let dest = meta_file(project_id, &r.id).resolve(data_dir);
    if is_real_file(&dest) {
        return Ok(());
    }
    let meta = ReportMeta {
        v: META_VERSION,
        id: r.id.clone(),
        file: format!("{project_id}-{}.pdf", r.id),
        name: r.name.clone(),
        lang: r.lang.clone(),
        fractions: r.fractions.clone(),
        visit: r.visit.clone(),
        pages: r.pages,
        bytes: r.bytes,
        created_at: r.created_at.clone(),
        pdf_elsewhere: true,
    };
    let json = serde_json::to_vec_pretty(&meta).map_err(|e| CoreError::Validation(format!("report metadata: {e}")))?;
    std::fs::create_dir_all(data_dir.join(REPORTS_DIR))?;
    write_via_part(&dest, &part_of(&dest)?, |f| f.write_all(&json))?;
    Ok(())
}

/// [`get`] for a report whose PDF is on this device: `None` also when it is on another.
fn get_with_pdf(data_dir: &Path, project_id: &str, report_id: &str) -> Result<Option<ReportMeta>> {
    Ok(get(data_dir, project_id, report_id)?.filter(|m| !m.pdf_elsewhere))
}

/// Copies a report to `<share_root>/<project_id>/<stamp>/<readable name>` for another app to read,
/// and returns the copy's path; `None` when there is no such report. A folder per report (D-029):
/// **a copy already made for this report is reused**, never rewritten, and its age starts again, so
/// the next purge (of any project) cannot take a copy another app was just handed. On Windows a PDF
/// viewer such as Acrobat keeps the file it shows locked, so replacing it would fail when Open is
/// pressed again (and so would the age refresh: that is logged, not an error). A new report gets a
/// new folder, so a copy still held open never blocks it. A new copy goes through [`write_via_part`],
/// so a copy under the final name is always whole. Copies older than a day are removed first (a
/// held one stays until it is released). Each project has its own folder, so two projects with the
/// same name on the same day never share a copy.
pub fn share_copy(data_dir: &Path, project_id: &str, report_id: &str, share_root: &Path) -> Result<Option<PathBuf>> {
    let Some(meta) = get_with_pdf(data_dir, project_id, report_id)? else { return Ok(None) };
    purge_share_copies(share_root, SystemTime::now());
    let dir = share_root.join(project_id).join(&meta.id);
    let dest = dir.join(&meta.name);
    if std::fs::symlink_metadata(&dest).is_ok_and(|m| m.file_type().is_file() && m.len() == meta.bytes) {
        if let Err(e) = touch(&dest) {
            log::warn!("could not refresh the age of share copy {}: {e}", dest.display());
        }
        return Ok(Some(dest));
    }
    std::fs::create_dir_all(&dir)?;
    let source = data_dir.join(REPORTS_DIR).join(&meta.file);
    // The copy's age is its own (a clone may carry the source's mtime), so the purge counts from now.
    write_via_part(&dest, &part_of(&dest)?, |f| {
        std::io::copy(&mut std::fs::File::open(&source)?, f)?;
        f.set_modified(SystemTime::now())
    })?;
    Ok(Some(dest))
}

/// Sets the file's modified time to now: a share copy's age counts from its last hand-off.
pub(crate) fn touch(p: &Path) -> std::io::Result<()> {
    std::fs::File::options().write(true).open(p)?.set_modified(SystemTime::now())
}

/// Copies a report to `dest`, a path the user chose in a save dialog (Windows' "Save a copy…",
/// D-029), and returns it; `None` when there is no such report. The copy goes through
/// [`write_via_part`], so `dest` is never half written and an existing file there is replaced only
/// by a whole copy. On failure the part file is removed, for example when a PDF viewer holds `dest`
/// open on Windows.
pub fn save_copy(data_dir: &Path, project_id: &str, report_id: &str, dest: &Path) -> Result<Option<PathBuf>> {
    let Some(meta) = get_with_pdf(data_dir, project_id, report_id)? else { return Ok(None) };
    let part = part_of(dest).map_err(|_| CoreError::Validation("save path without a file name".into()))?;
    let source = data_dir.join(REPORTS_DIR).join(&meta.file);
    write_via_part(dest, &part, |f| std::io::copy(&mut std::fs::File::open(&source)?, f).map(|_| ()))?;
    Ok(Some(dest.to_path_buf()))
}

/// Deletes one report: its metadata first (so it is gone from the history at once, and a failure
/// leaves the report whole), then the PDF, then its share-copy folder. A PDF or copy that cannot be
/// removed (held open by a viewer on Windows) is logged and left: the startup sweep quarantines a
/// PDF without metadata, and the age purge removes a held share copy. Deleting a report that is not there
/// succeeds.
pub fn delete(data_dir: &Path, share_root: &Path, project_id: &str, report_id: &str) -> Result<()> {
    check_id(project_id)?;
    check_stamp(report_id)?;
    match std::fs::remove_file(meta_file(project_id, report_id).resolve(data_dir)) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let pdf = report_file(project_id, report_id).resolve(data_dir);
    if is_real_file(&pdf) {
        if let Err(e) = std::fs::remove_file(&pdf) {
            log::warn!("report {report_id} deleted but its PDF could not be removed: {e}");
        }
    }
    let copies = share_root.join(project_id).join(report_id);
    if is_real_dir(&copies) {
        if let Err(e) = std::fs::remove_dir_all(&copies) {
            log::warn!("report {report_id} deleted but its share copies could not be removed: {e}");
        }
    }
    Ok(())
}

/// Removes files older than [`SHARE_COPY_MAX_AGE`] under `share_root`: in the project folders (the
/// flat copies of Sprint 6a) and in their per-report folders, then the folders left empty. A file
/// that cannot be removed (held open on Windows) is logged and stays. Never follows symlinks. Runs at
/// startup (D-036) and before each new copy; an exported project is a share copy too, so one younger
/// than a day stays (D-035).
pub fn purge_share_copies(share_root: &Path, now: SystemTime) {
    let Ok(dirs) = std::fs::read_dir(share_root) else { return };
    for d in dirs.flatten() {
        let dir = d.path();
        if is_real_dir(&dir) {
            purge_old_files(&dir, now, 1);
            let _ = std::fs::remove_dir(&dir); // only succeeds when empty
        }
    }
}

/// [`purge_share_copies`] for one folder, `depth` levels of subfolders down.
fn purge_old_files(dir: &Path, now: SystemTime, depth: u32) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        let Ok(m) = std::fs::symlink_metadata(&p) else { continue };
        if m.file_type().is_dir() && depth > 0 {
            purge_old_files(&p, now, depth - 1);
            let _ = std::fs::remove_dir(&p);
        } else if m.file_type().is_file() {
            let old = m.modified().ok().and_then(|t| now.duration_since(t).ok()).is_some_and(|age| age > SHARE_COPY_MAX_AGE);
            if old {
                if let Err(e) = std::fs::remove_file(&p) {
                    log::warn!("could not remove share copy {}: {e}", p.display());
                }
            }
        }
    }
}

/// Removes the project's share copies (`<share_root>/<project_id>/`), when the project is deleted.
pub fn remove_share_copies(share_root: &Path, project_id: &str) -> Result<()> {
    check_id(project_id)?;
    let dir = share_root.join(project_id);
    if is_real_dir(&dir) {
        std::fs::remove_dir_all(&dir)?;
    }
    Ok(())
}

/// Removes all of the project's reports, their metadata and any part files (when the project is
/// deleted; the reports are client data). Failures are logged: a leftover is removed by the next
/// sweep.
pub fn remove_for_project(data_dir: &Path, project_id: &str) -> Result<()> {
    check_id(project_id)?;
    let Ok(entries) = std::fs::read_dir(data_dir.join(REPORTS_DIR)) else { return Ok(()) };
    for f in entries.flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        if owner_of(&name) == Some(project_id) && is_real_file(&f.path()) {
            if let Err(e) = std::fs::remove_file(f.path()) {
                log::warn!("could not remove report file {name}: {e}");
            }
        }
    }
    Ok(())
}

/// The project a file in `reports/` belongs to: `<uuid>-<stamp>.pdf`, `….pdf.part`, `….json`,
/// `….json.part`, or v0.1's `<uuid>.json` / `<uuid>.json.part`; `None` for any other name.
fn owner_of(name: &str) -> Option<&str> {
    const ID_LEN: usize = 36;
    if name.len() <= ID_LEN || !name.is_char_boundary(ID_LEN) {
        return None;
    }
    let (id, rest) = name.split_at(ID_LEN);
    let report = rest.starts_with('-') && [".pdf", PDF_PART, META_EXT, META_PART].iter().any(|ext| rest.ends_with(ext));
    let legacy = rest == META_EXT || rest == META_PART;
    (ids::is_id(id) && (report || legacy)).then_some(id)
}

/// What the sweep may do with a report's metadata file and the PDF it names (D-030, review of PR #11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MetaState {
    /// Whole and matching its PDF (or its PDF is on another device): the report is in the history.
    Valid,
    /// Readable, this version, its own PDF, but that PDF is missing or has another size: an
    /// interrupted generation or a torn write. Its files go to the quarantine.
    Orphan,
    /// Could not be read now, does not parse, has another version (a newer build rolled back) or
    /// names something else: kept with its PDF, and logged. Never judged from a failed read.
    Keep,
}

/// The size of the regular file at `pdf`: `Ok(None)` when there is none, `Err` for anything else
/// (a failed stat, a directory or a symlink in its place), which the sweep never acts on.
fn pdf_len(pdf: &Path) -> std::result::Result<Option<u64>, String> {
    match std::fs::symlink_metadata(pdf) {
        Ok(m) if m.file_type().is_file() => Ok(Some(m.len())),
        Ok(_) => Err("not a regular file".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// How the sweep treats `reports/<project_id>-<stamp>.json`. Unlike [`read_meta`] (the history
/// shows only whole reports), only a metadata file that is fully readable and points at a missing or
/// different-size PDF is an orphan; every other doubt keeps the files.
fn meta_state(root: &Path, project_id: &str, stamp: &str, warnings: &mut Vec<String>) -> MetaState {
    let rel = format!("{REPORTS_DIR}/{project_id}-{stamp}{META_EXT}");
    let mut keep = |why: String| {
        log::warn!("sweep kept {rel} and its PDF: {why}");
        warnings.push(format!("kept {rel}: {why}"));
        MetaState::Keep
    };
    let raw = match std::fs::read(root.join(&rel)) {
        Ok(raw) => raw,
        Err(e) => return keep(format!("unreadable ({e})")),
    };
    let value: serde_json::Value = match serde_json::from_slice(&raw) {
        Ok(v) => v,
        Err(e) => return keep(format!("does not parse ({e})")),
    };
    if value.get("v").and_then(|v| v.as_u64()) != Some(u64::from(META_VERSION)) {
        return keep(format!("version {} (this build reads {META_VERSION})", value.get("v").map_or("none".into(), |v| v.to_string())));
    }
    let meta: ReportMeta = match serde_json::from_value(value) {
        Ok(m) => m,
        Err(e) => return keep(format!("does not parse ({e})")),
    };
    if meta.id != stamp || stamp_in(project_id, &meta.file) != Some(stamp) || !is_safe_name(&meta.name) {
        return keep("names another file or an unsafe name".into());
    }
    if meta.pdf_elsewhere {
        return MetaState::Valid;
    }
    match pdf_len(&root.join(REPORTS_DIR).join(&meta.file)) {
        Ok(Some(len)) if len == meta.bytes => MetaState::Valid,
        Ok(_) => MetaState::Orphan,
        Err(e) => keep(format!("its PDF cannot be checked ({e})")),
    }
}

/// What became of v0.1's `reports/<project_id>.json` ([`convert_legacy`]).
#[derive(Debug, Clone, PartialEq, Eq)]
enum Legacy {
    /// Converted to the per-report file of its PDF and removed.
    Converted,
    /// Left in place for a later start, with its PDF: the conversion failed, or the file could not
    /// be read or understood now. `None` when the file did not say which PDF is its own: then no
    /// metadata-less PDF of that project is touched.
    Kept(Option<String>),
    /// Readable, but its PDF is missing or has another size: an orphan like [`MetaState::Orphan`].
    Orphan,
}

/// Converts v0.1's `reports/<project_id>.json` into the per-report file of the PDF it names, with
/// every fraction (`None`: those reports held everything), and removes it. The new file exists
/// (whole, through [`write_via_part`]) before the old one goes, so a kill in between loses nothing
/// and the next start finishes the job. If the new file cannot be written, or the old one cannot be
/// read or understood, both the old file and its PDF stay ([`Legacy::Kept`]) and the next start
/// tries again: the sweep never removes the client's v0.1 report because of a failed write or read.
fn convert_legacy(root: &Path, project_id: &str, warnings: &mut Vec<String>) -> Legacy {
    let rel = format!("{REPORTS_DIR}/{project_id}{META_EXT}");
    let legacy = legacy_meta_file(project_id).resolve(root);
    let mut kept = |stamp: Option<String>, why: String| {
        log::warn!("sweep kept {rel}: {why}");
        warnings.push(format!("kept {rel}: {why}"));
        Legacy::Kept(stamp)
    };
    let raw = match std::fs::read(&legacy) {
        Ok(raw) => raw,
        Err(e) => return kept(None, format!("unreadable ({e})")),
    };
    let m: LegacyMeta = match serde_json::from_slice(&raw) {
        Ok(m) => m,
        Err(e) => return kept(None, format!("does not parse ({e})")),
    };
    let Some(stamp) = stamp_in(project_id, &m.file).map(str::to_string) else {
        return kept(None, "names another file".into());
    };
    if m.v != LEGACY_META_VERSION || !is_safe_name(&m.name) {
        return kept(Some(stamp), format!("version {} or an unsafe name", m.v));
    }
    match pdf_len(&root.join(REPORTS_DIR).join(&m.file)) {
        Ok(Some(len)) if len == m.bytes => {}
        Ok(_) => return Legacy::Orphan,
        Err(e) => return kept(Some(stamp), format!("its PDF cannot be checked ({e})")),
    }
    let dest = meta_file(project_id, &stamp).resolve(root);
    let meta = ReportMeta {
        v: META_VERSION,
        id: stamp.clone(),
        file: m.file,
        name: m.name,
        lang: m.lang,
        fractions: None,
        visit: None,
        pages: m.pages,
        bytes: m.bytes,
        created_at: m.created_at,
        pdf_elsewhere: false,
    };
    // A real file there is this conversion's own, from a start killed before the removal below.
    let written = if is_real_file(&dest) {
        Ok(())
    } else {
        serde_json::to_vec_pretty(&meta)
            .map_err(std::io::Error::other)
            .and_then(|json| write_via_part(&dest, &part_of(&dest).map_err(std::io::Error::other)?, |f| f.write_all(&json)))
    };
    if let Err(e) = written {
        let why = format!("could not write {REPORTS_DIR}/{project_id}-{stamp}{META_EXT} ({e}); the next start tries again");
        return kept(Some(stamp), why);
    }
    if let Err(e) = std::fs::remove_file(&legacy) {
        log::warn!("could not remove the converted {rel}: {e}");
    }
    Legacy::Converted
}

/// Startup sweep step (called by [`crate::paths::sweep_orphans`]). Every report is kept until the
/// user deletes it or its project goes (D-030), so the sweep only **quarantines** (moves to
/// `projects/.trash/<project_id>-<stamp>/reports/`, purged after 7 days like every quarantine entry,
/// D-010), never removes, and only:
/// - the report files of projects that no longer exist;
/// - for live projects, the leftovers of an interrupted generation (D-029, D-030): part files; a PDF
///   with no metadata file at all (a kill between the PDF's rename and the metadata's, or a PDF a
///   viewer held when the user deleted its report on Windows); metadata whose PDF is missing or has
///   another size, with that PDF.
///
/// Metadata that cannot be read now, does not parse, has another version or names another file is
/// kept with its PDF and logged ([`meta_state`]). For live projects it first converts v0.1's single
/// metadata file ([`convert_legacy`]); a PDF that file names stays while the file does. No report
/// can be in progress meanwhile: the sweep runs at startup, before any command is served. Regular
/// files only, inside the data dir (`root` is the canonical data dir).
pub(crate) fn sweep_orphans(root: &Path, live: &HashSet<String>, trash_root: &Path, sweep_stamp: &str, report: &mut SweepReport) {
    let Ok(entries) = std::fs::read_dir(root.join(REPORTS_DIR)) else { return };
    let files: Vec<(String, PathBuf)> = entries.flatten().map(|f| (f.file_name().to_string_lossy().into_owned(), f.path())).collect();
    // v0.1's one metadata file per live project, converted before anything is judged.
    let mut legacy: HashMap<String, Legacy> = HashMap::new();
    for (name, p) in &files {
        if let Some(owner) = owner_of(name).filter(|o| live.contains(*o) && name.as_str() == format!("{o}{META_EXT}")) {
            if is_real_file(p) {
                legacy.insert(owner.to_string(), convert_legacy(root, owner, &mut report.warnings));
            }
        }
    }
    let mut states: HashMap<(String, String), MetaState> = HashMap::new();
    for (name, p) in &files {
        let Some(owner) = owner_of(name) else { continue };
        let contained = p.canonicalize().map(|c| c.starts_with(root)).unwrap_or(false);
        if !is_real_file(p) || !contained {
            continue;
        }
        if live.contains(owner) {
            let orphan = if name.ends_with(".part") {
                true
            } else if name.as_str() == format!("{owner}{META_EXT}") {
                legacy.get(owner) == Some(&Legacy::Orphan)
            } else {
                let rest = &name[owner.len() + 1..];
                let (stamp, is_pdf) = match rest.strip_suffix(".pdf") {
                    Some(s) => (s, true),
                    None => (rest.strip_suffix(META_EXT).unwrap_or(rest), false),
                };
                let state = *states.entry((owner.to_string(), stamp.to_string())).or_insert_with(|| {
                    let meta = root.join(REPORTS_DIR).join(format!("{owner}-{stamp}{META_EXT}"));
                    match std::fs::symlink_metadata(&meta) {
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => MetaState::Orphan,
                        _ if !is_stamp(stamp) => MetaState::Keep,
                        _ => meta_state(root, owner, stamp, &mut report.warnings),
                    }
                });
                // A PDF without metadata of its own may still be v0.1's, named by the old file
                // that could not be converted this time.
                let legacy_pdf = is_pdf
                    && match legacy.get(owner) {
                        Some(Legacy::Kept(Some(s))) => s == stamp,
                        Some(Legacy::Kept(None)) => true,
                        _ => false,
                    };
                state == MetaState::Orphan && !legacy_pdf
            };
            if !orphan {
                continue;
            }
        }
        let dest = trash_root.join(format!("{owner}-{sweep_stamp}")).join(REPORTS_DIR).join(name);
        crate::paths::quarantine(p, &dest, &format!("{REPORTS_DIR}/{name}"), report);
    }
}

fn is_real_file(p: &Path) -> bool {
    std::fs::symlink_metadata(p).map(|m| m.file_type().is_file()).unwrap_or(false)
}
fn is_real_dir(p: &Path) -> bool {
    std::fs::symlink_metadata(p).map(|m| m.file_type().is_dir()).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DATE: &str = "2026-10-22";
    const S1: &str = "20261012T100000000Z";
    const S2: &str = "20261012T110000000Z";
    const S3: &str = "20261012T120000000Z";

    fn new_report(name: &str) -> NewReport {
        NewReport { name: name.into(), lang: "pt".into(), fractions: None, visit: None, pages: 3, created_at: "2026-10-22T10:00:00.000Z".into() }
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    fn set_age(p: &Path, hours: u64) {
        let f = std::fs::File::options().write(true).open(p).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(hours * 3600)).unwrap();
    }

    fn newest(data: &Path, p: &str) -> Option<ReportMeta> {
        list(data, p).unwrap().into_iter().next()
    }

    fn all(c: &[&str]) -> Vec<String> {
        c.iter().map(|s| s.to_string()).collect()
    }

    const SWEEP: &str = "20261213T090000000Z";

    /// The report sweep as the startup sweep runs it: quarantine under `projects/.trash/`.
    fn sweep(root: &Path, live: &HashSet<String>) -> SweepReport {
        let mut report = SweepReport::default();
        sweep_orphans(root, live, &root.join("projects/.trash"), SWEEP, &mut report);
        report
    }

    /// Where the sweep quarantines `reports/<name>` of project `p`.
    fn trashed(root: &Path, p: &str, name: &str) -> PathBuf {
        root.join(format!("projects/.trash/{p}-{SWEEP}/reports/{name}"))
    }

    fn sorted(v: &[String]) -> Vec<String> {
        let mut v = v.to_vec();
        v.sort();
        v
    }

    #[test]
    fn paths() {
        assert_eq!(report_file("p", S1).as_str(), "reports/p-20261012T100000000Z.pdf");
        assert_eq!(meta_file("p", S1).as_str(), "reports/p-20261012T100000000Z.json");
        assert_eq!(legacy_meta_file("p").as_str(), "reports/p.json");
    }

    #[test]
    fn display_name_cleans_cuts_and_keeps_accents() {
        let todas = all(&["Todas"]);
        assert_eq!(display_name("Perf A1 4a", &todas, DATE, "pt"), "Perf A1 4a - Todas - 2026-10-22 - PT.pdf");
        assert_eq!(display_name("Perf A1 4a", &all(&["All"]), DATE, "en"), "Perf A1 4a - All - 2026-10-22 - EN.pdf", "the two languages of one day differ");
        assert_eq!(display_name("Perf A1 4a", &all(&["1D", "2E"]), DATE, "pt"), "Perf A1 4a - 1D, 2E - 2026-10-22 - PT.pdf", "an apartment's report differs from the whole");
        assert_eq!(display_name("Perf A1 4a", &[], DATE, "pt"), "Perf A1 4a - 2026-10-22 - PT.pdf", "no names, no part");
        assert_eq!(display_name("Rua 5/7: \"Bloco A\"", &todas, DATE, "pt"), "Rua 5 7 Bloco A - Todas - 2026-10-22 - PT.pdf");
        assert_eq!(display_name("Edifício São João", &todas, DATE, "pt"), "Edifício São João - Todas - 2026-10-22 - PT.pdf");
        assert_eq!(display_name("  ..Obra.  ", &todas, DATE, "pt"), "Obra - Todas - 2026-10-22 - PT.pdf");
        assert_eq!(display_name("a\u{0}b\tc\nd*e?f<g>h|i\\j", &todas, DATE, "en"), "a b c d e f g h i j - Todas - 2026-10-22 - EN.pdf");
        assert_eq!(display_name("///", &todas, DATE, "pt"), "Checkflat - Todas - 2026-10-22 - PT.pdf");
        assert_eq!(display_name("", &todas, DATE, "pt"), "Checkflat - Todas - 2026-10-22 - PT.pdf");
        assert_eq!(display_name(" - . - ", &todas, DATE, "pt"), "Checkflat - Todas - 2026-10-22 - PT.pdf");
        // Fraction codes are cleaned like the project name.
        assert_eq!(display_name("Obra", &all(&["R/C", "1º"]), DATE, "pt"), "Obra - R C, 1º - 2026-10-22 - PT.pdf");
        // 99 ASCII bytes + "ç" (2 bytes) crosses 100: the cut falls before the "ç".
        let long = format!("{}ç tail", "a".repeat(99));
        assert_eq!(display_name(&long, &todas, DATE, "pt"), format!("{} - Todas - {DATE} - PT.pdf", "a".repeat(99)));
        // A cut that ends on a space loses it.
        let spaced = format!("{} b{}", "a".repeat(99), "c".repeat(20));
        assert_eq!(display_name(&spaced, &todas, DATE, "pt"), format!("{} - Todas - {DATE} - PT.pdf", "a".repeat(99)));
        for n in ["Perf A1 4a", "Rua 5/7: \"Bloco A\"", "///", &long] {
            assert!(is_safe_name(&display_name(n, &todas, DATE, "pt")), "{n:?}");
        }
        assert!(display_name(&"ã".repeat(200), &todas, DATE, "pt").len() <= 100 + " - Todas - 2026-10-22 - PT.pdf".len());
    }

    #[test]
    fn many_fractions_are_cut_to_whole_codes_and_a_count() {
        let codes: Vec<String> = (1..=30).map(|i| format!("{i}D")).collect();
        let part = fractions_part(&codes);
        assert!(part.len() <= NAME_FRACTIONS_MAX_BYTES, "{part}");
        assert!(part.starts_with("1D, 2D, 3D"), "{part}");
        let shown = part.split(" +").next().unwrap().split(", ").count();
        assert!(part.ends_with(&format!(" +{}", 30 - shown)), "the codes left out are counted: {part}");
        // Whole codes only: every shown code is one of the list.
        assert!(part.split(" +").next().unwrap().split(", ").all(|c| codes.iter().any(|x| x == c)));
        // Under the limit: all of them, no count.
        assert_eq!(fractions_part(&all(&["1D", "2E", "PC"])), "1D, 2E, PC");
        // One code too long for the limit is cut, not dropped.
        let one = fractions_part(&[ "x".repeat(100) ]);
        assert_eq!(one.len(), NAME_FRACTIONS_MAX_BYTES);
        let two = fractions_part(&["x".repeat(100), "y".into()]);
        assert!(two.ends_with(" +1") && two.len() <= NAME_FRACTIONS_MAX_BYTES, "{two}");
        assert!(is_safe_name(&display_name("Obra", &codes, DATE, "pt")));
    }

    #[test]
    fn fraction_names_are_sorted_naturally_with_the_blank_first() {
        assert_eq!(fraction_names(None, "Todas", "Sem fração"), ["Todas"]);
        let sel = all(&["10A", "", "2E", "pc"]);
        assert_eq!(fraction_names(Some(&sel), "Todas", "Sem fração"), ["Sem fração", "2E", "10A", "pc"]);
        assert_eq!(fraction_names(Some(&sel), "All", "No fraction")[0], "No fraction");
    }

    #[test]
    fn write_keeps_every_report_and_its_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let (p1, p2) = (ids::new_id(), ids::new_id());
        let (first, meta) = write_report(data, &p1, S1, b"%PDF-1", new_report("Obra - 2026-10-12.pdf")).unwrap();
        assert_eq!(first, data.join(format!("reports/{p1}-{S1}.pdf")));
        assert_eq!((meta.id.as_str(), meta.v), (S1, 2));
        assert_eq!(meta.file, format!("{p1}-{S1}.pdf"));
        assert_eq!((meta.bytes, meta.pages, meta.lang.as_str(), meta.fractions.clone()), (6, 3, "pt", None));
        assert_eq!(list(data, &p1).unwrap(), std::slice::from_ref(&meta));
        write_report(data, &p2, S1, b"%PDF-2", new_report("Outra - 2026-10-12.pdf")).unwrap();
        std::fs::write(data.join(format!("reports/{p1}-notes.txt")), b"not a report").unwrap();

        // A second report for p1 (with a fraction selection) keeps the first: history, no prune.
        let mut sel = new_report("Obra - 1D - 2026-10-12.pdf");
        sel.fractions = Some(all(&["1D", ""]));
        let (second, meta2) = write_report(data, &p1, S2, b"%PDF-33", sel).unwrap();
        assert_eq!(std::fs::read(&second).unwrap(), b"%PDF-33");
        assert_eq!(std::fs::read(&first).unwrap(), b"%PDF-1", "the earlier report is untouched");
        assert_eq!(meta2.fractions, Some(all(&["1D", ""])));
        assert_eq!(list(data, &p1).unwrap(), [meta2.clone(), meta.clone()], "newest first");
        assert_eq!(list(data, &p2).unwrap().len(), 1, "p2's list is its own");
        assert_eq!(get(data, &p1, S1).unwrap(), Some(meta));
        assert_eq!(get(data, &p1, S2).unwrap(), Some(meta2));
        assert_eq!(get(data, &p1, S3).unwrap(), None);
        assert_eq!(get(data, &p2, S2).unwrap(), None, "another project's id");
        let mut expected = vec![
            format!("{p1}-{S1}.json"),
            format!("{p1}-{S1}.pdf"),
            format!("{p1}-{S2}.json"),
            format!("{p1}-{S2}.pdf"),
            format!("{p1}-notes.txt"),
            format!("{p2}-{S1}.json"),
            format!("{p2}-{S1}.pdf"),
        ];
        expected.sort();
        assert_eq!(names(&data.join("reports")), expected);
    }

    #[test]
    fn write_refuses_a_name_that_is_not_a_safe_file_name() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let p = ids::new_id();
        let too_long = format!("{}.pdf", "a".repeat(252));
        // `display_name` does not clean `lang`, so a hostile one shows up here, not in a file name.
        let hostile_lang = display_name("Obra", &all(&["Todas"]), DATE, "p/t");
        let unsafe_names = ["", "no-suffix", "../x.pdf", "a/b.pdf", "a\\b.pdf", ".hidden.pdf", "a\nb.pdf", "a:b.pdf", &too_long, &hostile_lang];

        // Nothing is written: not the PDF, not the metadata, not even the reports dir.
        for bad in unsafe_names {
            let err = write_report(data, &p, S1, b"%PDF-1", new_report(bad));
            assert!(matches!(err, Err(CoreError::Validation(_))), "{bad:?}");
        }
        assert!(!data.join("reports").exists());
        // A report id that is not letters and digits is refused too.
        for bad in ["", "../x", "a-b", "a b", "a/b"] {
            assert!(matches!(write_report(data, &p, bad, b"%PDF", new_report("x.pdf")), Err(CoreError::Validation(_))), "{bad:?}");
        }

        // A refused name leaves the history as it was.
        let (_, before) = write_report(data, &p, S1, b"%PDF-1", new_report("Obra - 2026-10-12.pdf")).unwrap();
        let listing = names(&data.join("reports"));
        assert!(write_report(data, &p, S2, b"%PDF-2", new_report("../x.pdf")).is_err());
        assert_eq!(names(&data.join("reports")), listing);
        assert_eq!(list(data, &p).unwrap(), [before]);
    }

    #[test]
    fn a_failed_write_keeps_the_history() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let p = ids::new_id();
        let (_, before) = write_report(data, &p, S1, b"%PDF-1", new_report("Obra - 2026-10-12.pdf")).unwrap();

        // The PDF's destination is blocked by a directory: an error, no part file, the old report kept.
        std::fs::create_dir(data.join(format!("reports/{p}-{S2}.pdf"))).unwrap();
        assert!(matches!(write_report(data, &p, S2, b"%PDF-2", new_report("x.pdf")), Err(CoreError::Io(_))));
        assert!(!data.join(format!("reports/{p}-{S2}.pdf.part")).exists());
        assert_eq!(list(data, &p).unwrap(), std::slice::from_ref(&before));

        // The metadata cannot be written (its name is a directory): the new PDF is removed again, and
        // nothing earlier is touched.
        std::fs::create_dir(data.join(format!("reports/{p}-{S3}.json"))).unwrap();
        assert!(write_report(data, &p, S3, b"%PDF-3", new_report("x.pdf")).is_err());
        assert!(!data.join(format!("reports/{p}-{S3}.pdf")).exists());
        assert!(!data.join(format!("reports/{p}-{S3}.json.part")).exists());
        assert!(data.join(format!("reports/{}", before.file)).exists(), "the earlier PDF stays");
        assert_eq!(list(data, &p).unwrap(), [before]);
    }

    #[test]
    fn a_report_is_listed_only_when_its_metadata_matches_its_file() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let p = ids::new_id();
        assert!(list(data, &p).unwrap().is_empty(), "no reports dir");
        let (pdf, meta) = write_report(data, &p, S1, b"%PDF-1", new_report("Obra - 2026-10-12.pdf")).unwrap();
        let meta_path = meta_file(&p, S1).resolve(data);
        let write_meta = |m: &ReportMeta| std::fs::write(&meta_path, serde_json::to_vec(m).unwrap()).unwrap();

        write_meta(&ReportMeta { bytes: 7, ..meta.clone() });
        assert_eq!(newest(data, &p), None, "size mismatch");
        write_meta(&ReportMeta { v: 3, ..meta.clone() });
        assert_eq!(newest(data, &p), None, "unknown version");
        write_meta(&ReportMeta { v: 1, ..meta.clone() });
        assert_eq!(newest(data, &p), None, "an old version is not read as a new file");
        write_meta(&ReportMeta { file: "../checkflat.db".into(), ..meta.clone() });
        assert_eq!(newest(data, &p), None, "a file that is not this project's report");
        write_meta(&ReportMeta { file: format!("{p}-{S2}.pdf"), ..meta.clone() });
        assert_eq!(newest(data, &p), None, "a file that is another report's");
        write_meta(&ReportMeta { id: S2.into(), ..meta.clone() });
        assert_eq!(newest(data, &p), None, "an id that is not the file name's stamp");
        write_meta(&ReportMeta { name: "../../x.pdf".into(), ..meta.clone() });
        assert_eq!(newest(data, &p), None, "an unsafe name");
        std::fs::write(&meta_path, b"{ not json").unwrap();
        assert_eq!(newest(data, &p), None, "garbled");
        write_meta(&meta);
        assert_eq!(newest(data, &p), Some(meta));
        std::fs::remove_file(&pdf).unwrap();
        assert_eq!(newest(data, &p), None, "PDF gone");

        // A report with no metadata (v0.1's, before conversion) is not listed.
        let q = ids::new_id();
        std::fs::write(data.join(format!("reports/{q}-{S1}.pdf")), b"%PDF").unwrap();
        assert!(list(data, &q).unwrap().is_empty());
    }

    #[test]
    fn ids_that_are_not_uuids_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let share = data.join("cache");
        for bad in ["..", "../x", "p1", ""] {
            assert!(matches!(list(data, bad), Err(CoreError::Validation(_))), "{bad:?}");
            assert!(matches!(get(data, bad, S1), Err(CoreError::Validation(_))));
            assert!(matches!(share_copy(data, bad, S1, &share), Err(CoreError::Validation(_))));
            assert!(matches!(save_copy(data, bad, S1, &share.join("x.pdf")), Err(CoreError::Validation(_))));
            assert!(matches!(delete(data, &share, bad, S1), Err(CoreError::Validation(_))));
            assert!(matches!(remove_for_project(data, bad), Err(CoreError::Validation(_))));
            assert!(matches!(remove_share_copies(&share, bad), Err(CoreError::Validation(_))));
            assert!(matches!(write_report(data, bad, S1, b"%PDF", new_report("x.pdf")), Err(CoreError::Validation(_))));
        }
        let p = ids::new_id();
        for bad in ["..", "../x", "a/b", ""] {
            assert!(matches!(get(data, &p, bad), Err(CoreError::Validation(_))), "{bad:?}");
            assert!(matches!(share_copy(data, &p, bad, &share), Err(CoreError::Validation(_))));
            assert!(matches!(delete(data, &share, &p, bad), Err(CoreError::Validation(_))));
        }
    }

    /// Holds `p` open the way a PDF viewer such as Acrobat does on Windows: others may read it but
    /// not delete, rename or replace it. std's own `File::open` shares delete on Windows, so it
    /// would hold nothing there. On Unix an open file never blocks a rename or a delete; there the
    /// same tests check that nothing changes.
    fn hold(p: &Path) -> std::fs::File {
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_SHARE_READ: u32 = 0x1;
            std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(p).unwrap()
        }
        #[cfg(not(windows))]
        std::fs::File::open(p).unwrap()
    }
    /// Whether a held file blocks its removal and replacement (Windows only).
    const HELD_BLOCKS: bool = cfg!(windows);

    #[test]
    fn share_copy_has_a_folder_per_report_and_purges_old_copies() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let share = dir.path().join("cache/reports");
        let (p, q) = (ids::new_id(), ids::new_id());
        assert_eq!(share_copy(&data, &p, S1, &share).unwrap(), None, "no report yet");

        write_report(&data, &p, S1, b"%PDF-p", new_report("Obra - 2026-10-22.pdf")).unwrap();
        write_report(&data, &q, S1, b"%PDF-q", new_report("Obra - 2026-10-22.pdf")).unwrap();
        let cp = share_copy(&data, &p, S1, &share).unwrap().unwrap();
        let cq = share_copy(&data, &q, S1, &share).unwrap().unwrap();
        assert_eq!(cp, share.join(&p).join(S1).join("Obra - 2026-10-22.pdf"));
        assert_eq!(cq, share.join(&q).join(S1).join("Obra - 2026-10-22.pdf"), "same name, own folder");
        assert_eq!(std::fs::read(&cp).unwrap(), b"%PDF-p");
        assert_eq!(std::fs::read(&cq).unwrap(), b"%PDF-q");

        // The same report again: the copy is reused, not rewritten (same length, other bytes, so
        // the size check still takes it for the copy).
        std::fs::write(&cp, b"%PDF-X").unwrap();
        assert_eq!(share_copy(&data, &p, S1, &share).unwrap().unwrap(), cp);
        assert_eq!(std::fs::read(&cp).unwrap(), b"%PDF-X");
        std::fs::write(&cp, b"%PDF-p").unwrap();
        assert_eq!(names(cp.parent().unwrap()), ["Obra - 2026-10-22.pdf"], "no part file left");

        // A second report of the same name gets its own folder, and both can be handed out: the
        // history lets the user open the earlier one again.
        write_report(&data, &p, S2, b"%PDF-p2", new_report("Obra - 2026-10-22.pdf")).unwrap();
        let cp2 = share_copy(&data, &p, S2, &share).unwrap().unwrap();
        assert_eq!(cp2, share.join(&p).join(S2).join("Obra - 2026-10-22.pdf"));
        assert_eq!(std::fs::read(&cp2).unwrap(), b"%PDF-p2");
        assert_eq!(std::fs::read(&cp).unwrap(), b"%PDF-p");
        assert_eq!(share_copy(&data, &p, S1, &share).unwrap().unwrap(), cp);

        // Copies older than a day go before the next copy, then their folders; younger ones stay, as
        // do flat copies from Sprint 6a until they are old.
        set_age(&cp, 25);
        let stale_6a = share.join(&p).join("Obra - 2026-10-20.pdf");
        std::fs::write(&stale_6a, b"%PDF-old").unwrap();
        set_age(&stale_6a, 25);
        let young_6a = share.join(&p).join("Obra - 2026-10-21.pdf");
        std::fs::write(&young_6a, b"%PDF-young").unwrap();
        set_age(&young_6a, 23);
        set_age(&cq, 25);
        share_copy(&data, &p, S2, &share).unwrap().unwrap();
        assert!(!cp.exists() && !cp.parent().unwrap().exists(), "the old copy and its folder");
        assert!(!stale_6a.exists());
        assert!(young_6a.exists());
        assert!(cp2.exists());
        assert!(!share.join(&q).exists(), "q's only copy was old: its folders are gone too");
        // The stored report itself is never aged out: its copy is made again.
        assert!(share_copy(&data, &p, S1, &share).unwrap().unwrap().exists());

        remove_share_copies(&share, &p).unwrap();
        assert!(!share.join(&p).exists());
        remove_share_copies(&share, &p).unwrap();
    }

    /// Ultrareview of PR #10: a copy handed out again starts its day again. One made 23 h ago and
    /// reused must outlive the purge that the next Open/Share runs a couple of hours later (of any
    /// project), or the app that was handed it would lose the file.
    #[test]
    fn a_reused_share_copy_survives_the_next_purge() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let share = dir.path().join("cache/reports");
        let (p, q) = (ids::new_id(), ids::new_id());
        write_report(&data, &p, S1, b"%PDF-p", new_report("Obra - 2026-10-22.pdf")).unwrap();
        write_report(&data, &q, S1, b"%PDF-q", new_report("Obra - 2026-10-22.pdf")).unwrap();
        let cp = share_copy(&data, &p, S1, &share).unwrap().unwrap();

        set_age(&cp, 23);
        assert_eq!(share_copy(&data, &p, S1, &share).unwrap().unwrap(), cp);
        let age = SystemTime::now().duration_since(std::fs::metadata(&cp).unwrap().modified().unwrap()).unwrap();
        assert!(age < Duration::from_secs(3600), "the reuse restarted the copy's age, got {age:?}");

        // Two hours later someone opens another project's report: p's copy is not old.
        purge_share_copies(&share, SystemTime::now() + Duration::from_secs(2 * 3600));
        assert!(cp.exists());
        assert_eq!(std::fs::read(&cp).unwrap(), b"%PDF-p");

        // Left alone, it still goes a day after its last hand-off (it is not kept forever), and
        // opening q's report now purges it.
        set_age(&cp, 25);
        share_copy(&data, &q, S1, &share).unwrap().unwrap();
        assert!(!cp.exists());
    }

    /// A new share copy is aged from its making, not from the stored PDF (which may be old): it is
    /// not purged by the next Open of another report.
    #[test]
    fn a_new_share_copy_of_an_old_report_is_young() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let share = dir.path().join("cache/reports");
        let (p, q) = (ids::new_id(), ids::new_id());
        let (stored, _) = write_report(&data, &p, S1, b"%PDF-p", new_report("Obra - 2026-10-22.pdf")).unwrap();
        write_report(&data, &q, S1, b"%PDF-q", new_report("Outra - 2026-10-22.pdf")).unwrap();
        set_age(&stored, 24 * 30);
        let copy = share_copy(&data, &p, S1, &share).unwrap().unwrap();
        let age = SystemTime::now().duration_since(std::fs::metadata(&copy).unwrap().modified().unwrap()).unwrap();
        assert!(age < Duration::from_secs(3600), "{age:?}");
        share_copy(&data, &q, S1, &share).unwrap().unwrap();
        assert!(copy.exists());
    }

    /// Windows: a PDF viewer keeps the copy it shows locked (D-029). Open again must not fail, a new
    /// report must not be blocked, and the purge must not fail over a held copy.
    #[test]
    fn share_copy_with_an_earlier_copy_held_open() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let share = dir.path().join("cache/reports");
        let p = ids::new_id();
        write_report(&data, &p, S1, b"%PDF-1", new_report("Obra - 2026-10-22 - PT.pdf")).unwrap();
        let first = share_copy(&data, &p, S1, &share).unwrap().unwrap();

        // Open again while the viewer holds the copy: the same file, untouched.
        let held = hold(&first);
        assert_eq!(share_copy(&data, &p, S1, &share).unwrap().unwrap(), first);
        assert_eq!(std::fs::read(&first).unwrap(), b"%PDF-1");
        // A new report while the old copy is held: its own folder.
        write_report(&data, &p, S2, b"%PDF-22", new_report("Obra - 2026-10-22 - PT.pdf")).unwrap();
        let second = share_copy(&data, &p, S2, &share).unwrap().unwrap();
        assert_ne!(second, first);
        assert_eq!(std::fs::read(&second).unwrap(), b"%PDF-22");
        drop(held);

        // A held copy past a day: the purge logs and goes on; the copy goes once it is released.
        set_age(&first, 25);
        let held = hold(&first);
        assert_eq!(share_copy(&data, &p, S2, &share).unwrap().unwrap(), second);
        assert_eq!(first.exists(), HELD_BLOCKS);
        drop(held);
        share_copy(&data, &p, S2, &share).unwrap().unwrap();
        assert!(!first.exists());
        assert!(second.exists());
    }

    /// Windows: generating while the viewer still shows an earlier stored report or a share copy. The
    /// history keeps every report, so nothing is removed and nothing can be blocked.
    #[test]
    fn generate_while_the_stored_report_or_a_copy_is_held_open() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let share = dir.path().join("cache/reports");
        let p = ids::new_id();
        let (pdf1, _) = write_report(&data, &p, S1, b"%PDF-1", new_report("Obra - 2026-10-22 - PT.pdf")).unwrap();
        let copy1 = share_copy(&data, &p, S1, &share).unwrap().unwrap();
        let (held_pdf, held_copy) = (hold(&pdf1), hold(&copy1));

        let (pdf2, meta2) = write_report(&data, &p, S2, b"%PDF-22", new_report("Obra - 2026-10-22 - EN.pdf")).unwrap();
        assert_eq!(newest(&data, &p), Some(meta2), "the new report is the newest");
        assert_eq!(std::fs::read(&pdf2).unwrap(), b"%PDF-22");
        assert!(pdf1.exists() && copy1.exists(), "nothing is removed by generating");
        assert_eq!(list(&data, &p).unwrap().len(), 2);
        drop((held_pdf, held_copy));
    }

    #[test]
    fn save_copy_writes_a_whole_copy_and_replaces_an_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let out = dir.path().join("Desktop");
        std::fs::create_dir_all(&out).unwrap();
        let dest = out.join("Obra - 2026-10-22 - PT.pdf");
        let p = ids::new_id();
        assert_eq!(save_copy(&data, &p, S1, &dest).unwrap(), None, "no report yet");
        assert!(!dest.exists());

        write_report(&data, &p, S1, b"%PDF-1", new_report("Obra - 2026-10-22 - PT.pdf")).unwrap();
        assert_eq!(save_copy(&data, &p, S1, &dest).unwrap(), Some(dest.clone()));
        assert_eq!(std::fs::read(&dest).unwrap(), b"%PDF-1");
        assert_eq!(names(&out), ["Obra - 2026-10-22 - PT.pdf"], "no part file left");

        // Another report of the history, over the existing file (the dialog asked before replacing).
        write_report(&data, &p, S2, b"%PDF-22", new_report("Obra - 2026-10-22 - PT.pdf")).unwrap();
        save_copy(&data, &p, S2, &dest).unwrap().unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"%PDF-22");
        assert_eq!(names(&out), ["Obra - 2026-10-22 - PT.pdf"]);
        save_copy(&data, &p, S1, &dest).unwrap().unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"%PDF-1", "an earlier report can be saved too");

        // A destination held open by a viewer: an error on Windows with the file as it was; no part
        // file left either way.
        write_report(&data, &p, S3, b"%PDF-333", new_report("Obra - 2026-10-22 - PT.pdf")).unwrap();
        let held = hold(&dest);
        let saved = save_copy(&data, &p, S3, &dest);
        assert_eq!(saved.is_err(), HELD_BLOCKS, "{saved:?}");
        drop(held);
        assert_eq!(std::fs::read(&dest).unwrap(), if HELD_BLOCKS { &b"%PDF-1"[..] } else { &b"%PDF-333"[..] });
        assert_eq!(names(&out), ["Obra - 2026-10-22 - PT.pdf"]);

        // A folder that does not exist: an error, nothing written.
        assert!(matches!(save_copy(&data, &p, S1, &dir.path().join("gone/x.pdf")), Err(CoreError::Io(_))));
        assert!(!dir.path().join("gone").exists());
    }

    /// The one writer: a whole file or nothing, and no part file left, whichever caller.
    #[test]
    fn write_via_part_leaves_a_whole_file_or_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("a.pdf");
        let part = part_of(&dest).unwrap();
        assert_eq!(part, dir.path().join("a.pdf.part"));
        write_via_part(&dest, &part, |f| f.write_all(b"one")).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"one");
        // A fill that fails halfway: the destination keeps its old bytes, the part file is gone.
        let err = write_via_part(&dest, &part, |f| {
            f.write_all(b"half")?;
            Err(std::io::Error::other("disk full"))
        });
        assert!(err.is_err());
        assert_eq!(std::fs::read(&dest).unwrap(), b"one");
        assert!(!part.exists());
        // A rename that fails (the destination is a directory): the part file is removed too.
        let blocked = dir.path().join("b.pdf");
        std::fs::create_dir(&blocked).unwrap();
        assert!(write_via_part(&blocked, &part_of(&blocked).unwrap(), |f| f.write_all(b"x")).is_err());
        assert_eq!(names(dir.path()), ["a.pdf", "b.pdf"]);
        // No folder for the part file: an error and nothing to remove.
        assert!(write_via_part(&dir.path().join("gone/c.pdf"), &dir.path().join("gone/c.pdf.part"), |f| f.write_all(b"x")).is_err());
        assert!(part_of(Path::new("/")).is_err());
    }

    #[test]
    fn delete_removes_the_pdf_its_metadata_and_its_copies_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let share = dir.path().join("cache/reports");
        let (p, q) = (ids::new_id(), ids::new_id());
        for (id, stamp) in [(&p, S1), (&p, S2), (&q, S1)] {
            write_report(&data, id, stamp, b"%PDF", new_report("Obra - 2026-10-22 - PT.pdf")).unwrap();
            share_copy(&data, id, stamp, &share).unwrap().unwrap();
        }
        delete(&data, &share, &p, S1).unwrap();
        assert_eq!(get(&data, &p, S1).unwrap(), None);
        assert!(!report_file(&p, S1).resolve(&data).exists() && !meta_file(&p, S1).resolve(&data).exists());
        assert!(!share.join(&p).join(S1).exists(), "its share copies");
        assert!(share.join(&p).join(S2).exists(), "the project's other report keeps its copy");
        assert_eq!(list(&data, &p).unwrap().len(), 1);
        assert_eq!(list(&data, &q).unwrap().len(), 1, "another project's report with the same id");
        assert!(share.join(&q).join(S1).exists());
        // Idempotent: a report that is gone is not an error.
        delete(&data, &share, &p, S1).unwrap();
        delete(&data, &share, &p, S3).unwrap();
        assert_eq!(list(&data, &p).unwrap().len(), 1);
    }

    /// Windows: deleting a report whose PDF a viewer holds. It leaves the history at once; the PDF
    /// that cannot go is a metadata-less leftover the next sweep quarantines.
    #[test]
    fn delete_with_the_pdf_held_open_still_leaves_the_history() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let share = dir.path().join("cache/reports");
        let p = ids::new_id();
        let (pdf, _) = write_report(&data, &p, S1, b"%PDF-1", new_report("Obra - 2026-10-22 - PT.pdf")).unwrap();
        let copy = share_copy(&data, &p, S1, &share).unwrap().unwrap();
        let (held, held_copy) = (hold(&pdf), hold(&copy));
        delete(&data, &share, &p, S1).unwrap();
        assert!(list(&data, &p).unwrap().is_empty());
        assert_eq!(pdf.exists(), HELD_BLOCKS);
        assert_eq!(copy.exists(), HELD_BLOCKS);
        drop((held, held_copy));
        let live: HashSet<String> = [p.clone()].into();
        // The sweep takes the canonical data dir (on Windows the `\\?\` form).
        let root = data.canonicalize().unwrap();
        sweep(&root, &live);
        assert!(!pdf.exists(), "the leftover PDF goes with the next sweep");
        assert_eq!(trashed(&root, &p, &format!("{p}-{S1}.pdf")).exists(), HELD_BLOCKS, "a held PDF goes into the quarantine");
    }

    #[test]
    fn remove_for_project_takes_all_that_projects_files() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let (p, q) = (ids::new_id(), ids::new_id());
        write_report(data, &p, S1, b"%PDF-p", new_report("P - 2026-10-22.pdf")).unwrap();
        write_report(data, &p, S2, b"%PDF-p2", new_report("P - 2026-10-22.pdf")).unwrap();
        write_report(data, &q, S1, b"%PDF-q", new_report("Q - 2026-10-22.pdf")).unwrap();
        std::fs::write(data.join(format!("reports/{p}-{S3}.pdf.part")), b"x").unwrap();
        std::fs::write(data.join(format!("reports/{p}-{S3}.json.part")), b"x").unwrap();
        std::fs::write(data.join(format!("reports/{p}.json")), b"x").unwrap();
        std::fs::write(data.join(format!("reports/{p}-notes.txt")), b"x").unwrap();
        remove_for_project(data, &p).unwrap();
        let mut expected = vec![format!("{p}-notes.txt"), format!("{q}-{S1}.pdf"), format!("{q}-{S1}.json")];
        expected.sort();
        assert_eq!(names(&data.join("reports")), expected);
        assert!(list(data, &p).unwrap().is_empty());
        let empty = tempfile::tempdir().unwrap();
        remove_for_project(empty.path(), &p).unwrap();
    }

    #[test]
    fn owner_of_recognises_report_files_only() {
        let p = ids::new_id();
        assert_eq!(owner_of(&format!("{p}-20261022T100000000Z.pdf")), Some(p.as_str()));
        assert_eq!(owner_of(&format!("{p}-20261022T100000000Z.pdf.part")), Some(p.as_str()));
        assert_eq!(owner_of(&format!("{p}-20261022T100000000Z.json")), Some(p.as_str()));
        assert_eq!(owner_of(&format!("{p}-20261022T100000000Z.json.part")), Some(p.as_str()));
        assert_eq!(owner_of(&format!("{p}.json")), Some(p.as_str()), "v0.1's metadata");
        assert_eq!(owner_of(&format!("{p}.json.part")), Some(p.as_str()));
        assert_eq!(owner_of(&format!("{p}-notes.txt")), None);
        assert_eq!(owner_of(&format!("{p}.pdf")), None);
        assert_eq!(owner_of("p1-20261022T100000000Z.pdf"), None);
        assert_eq!(owner_of(&format!("{}-x.pdf", p.to_uppercase())), None);
        assert_eq!(owner_of("ã"), None);
    }

    fn legacy_json(file: &str, bytes: u64, name: &str) -> Vec<u8> {
        serde_json::to_vec_pretty(&serde_json::json!({
            "v": 1, "file": file, "name": name, "lang": "en", "pages": 4, "bytes": bytes, "createdAt": "2026-10-22T10:00:00.000Z"
        }))
        .unwrap()
    }

    /// D-030: v0.1's `reports/<project>.json` becomes the per-report file of its PDF, as "all
    /// fractions"; the report shows in the history afterwards.
    #[test]
    fn the_sweep_converts_the_v01_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("reports")).unwrap();
        let p = ids::new_id();
        let pdf = format!("{p}-{S1}.pdf");
        std::fs::write(root.join("reports").join(&pdf), b"%PDF-v01").unwrap();
        std::fs::write(root.join(format!("reports/{p}.json")), legacy_json(&pdf, 8, "Obra - 2026-10-22 - EN.pdf")).unwrap();
        let live: HashSet<String> = [p.clone()].into();
        let report = sweep(&root, &live);
        assert_eq!(report, SweepReport::default(), "nothing quarantined, removed or warned");
        assert_eq!(names(&root.join("reports")), [format!("{p}-{S1}.json"), pdf.clone()], "the old file is gone, the new one is there");
        let m = list(&root, &p).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].id.as_str(), m[0].fractions.clone(), m[0].pages, m[0].bytes, m[0].lang.as_str()), (S1, None, 4, 8, "en"));
        assert_eq!(m[0].name, "Obra - 2026-10-22 - EN.pdf");
        assert_eq!(m[0].created_at, "2026-10-22T10:00:00.000Z");
        // A second sweep changes nothing.
        assert_eq!(sweep(&root, &live), SweepReport::default());
        assert_eq!(list(&root, &p).unwrap(), m);

        // A kill between writing the new file and removing the old one: the next start finishes.
        std::fs::write(root.join(format!("reports/{p}.json")), legacy_json(&pdf, 8, "Obra - 2026-10-22 - EN.pdf")).unwrap();
        sweep(&root, &live);
        assert_eq!(names(&root.join("reports")), [format!("{p}-{S1}.json"), pdf]);
        assert_eq!(list(&root, &p).unwrap(), m);
    }

    /// Review of PR #11, finding 1: a conversion whose new file cannot be written keeps the v0.1
    /// metadata **and its PDF** (before the fix the same sweep removed the PDF as a leftover, and the
    /// next start the metadata), and the next start converts it.
    #[test]
    fn a_failed_conversion_keeps_the_v01_report_for_the_next_start() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let r = root.join("reports");
        std::fs::create_dir_all(&r).unwrap();
        let p = ids::new_id();
        let pdf = format!("{p}-{S1}.pdf");
        let legacy = format!("{p}.json");
        std::fs::write(r.join(&pdf), b"%PDF-v01").unwrap();
        std::fs::write(r.join(&legacy), legacy_json(&pdf, 8, "Obra - 2026-10-22 - EN.pdf")).unwrap();
        // The new metadata's part file cannot be created: a directory stands in its place (a full
        // disk or an antivirus lock fails the same write on a device).
        let blocker = r.join(format!("{p}-{S1}.json.part"));
        std::fs::create_dir(&blocker).unwrap();
        let live: HashSet<String> = [p.clone()].into();

        let report = sweep(&root, &live);
        assert!(report.quarantined.is_empty() && report.removed.is_empty(), "{report:?}");
        assert!(report.warnings.iter().any(|w| w.contains(&legacy) && w.contains("tries again")), "{report:?}");
        assert!(r.join(&pdf).exists(), "the PDF stays");
        assert!(r.join(&legacy).exists(), "the v0.1 metadata stays");
        assert!(list(&root, &p).unwrap().is_empty(), "not in the history yet");
        // Another start that still cannot write changes nothing either.
        sweep(&root, &live);
        assert!(r.join(&pdf).exists() && r.join(&legacy).exists());

        // Writes work again: the next start converts it.
        std::fs::remove_dir(&blocker).unwrap();
        assert_eq!(sweep(&root, &live), SweepReport::default());
        assert_eq!(names(&r), [format!("{p}-{S1}.json"), pdf]);
        let m = list(&root, &p).unwrap();
        assert_eq!((m.len(), m[0].id.as_str(), m[0].bytes, m[0].fractions.clone()), (1, S1, 8, None));
    }

    /// v0.1 metadata the sweep cannot use. Readable but pointing at a missing PDF or one of another
    /// size: an orphan, quarantined with that PDF. Not parseable, or naming another file: kept, with
    /// the project's metadata-less PDF.
    #[test]
    fn an_unusable_v01_metadata_is_kept_or_quarantined_never_removed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let r = root.join("reports");
        std::fs::create_dir_all(&r).unwrap();
        let live_ids: Vec<String> = (0..4).map(|_| ids::new_id()).collect();
        let live: HashSet<String> = live_ids.iter().cloned().collect();
        let (garbled, wrong_size, foreign, missing) = (&live_ids[0], &live_ids[1], &live_ids[2], &live_ids[3]);
        std::fs::write(r.join(format!("{garbled}.json")), b"{ nope").unwrap();
        std::fs::write(r.join(format!("{garbled}-{S1}.pdf")), b"%PDF").unwrap();
        std::fs::write(r.join(format!("{wrong_size}.json")), legacy_json(&format!("{wrong_size}-{S1}.pdf"), 99, "x - 2026-10-22 - EN.pdf")).unwrap();
        std::fs::write(r.join(format!("{wrong_size}-{S1}.pdf")), b"%PDF").unwrap();
        std::fs::write(r.join(format!("{foreign}.json")), legacy_json("../checkflat.db", 4, "x - 2026-10-22 - EN.pdf")).unwrap();
        std::fs::write(r.join(format!("{missing}.json")), legacy_json(&format!("{missing}-{S1}.pdf"), 4, "x - 2026-10-22 - EN.pdf")).unwrap();

        let report = sweep(&root, &live);
        assert!(report.removed.is_empty(), "{report:?}");
        let expected = [format!("{wrong_size}.json"), format!("{wrong_size}-{S1}.pdf"), format!("{missing}.json")];
        assert_eq!(sorted(&report.quarantined), sorted(&expected.iter().map(|n| format!("reports/{n}")).collect::<Vec<_>>()));
        assert!(trashed(&root, wrong_size, &format!("{wrong_size}-{S1}.pdf")).exists());
        assert!(trashed(&root, missing, &format!("{missing}.json")).exists());
        assert_eq!(names(&r), sorted(&[format!("{garbled}-{S1}.pdf"), format!("{garbled}.json"), format!("{foreign}.json")]));
        assert_eq!(report.warnings.len(), 2, "{report:?}");
        for id in &live_ids {
            assert!(list(&root, id).unwrap().is_empty());
        }
    }

    /// D-029/D-030: what an interrupted generation leaves, per live project, goes to the quarantine.
    #[test]
    fn the_sweep_quarantines_leftovers_and_keeps_every_whole_report() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let p = ids::new_id();
        write_report(&root, &p, S1, b"%PDF-1", new_report("Obra - 2026-10-22 - PT.pdf")).unwrap();
        write_report(&root, &p, S2, b"%PDF-22", new_report("Obra - 2026-10-22 - PT.pdf")).unwrap();
        let r = root.join("reports");
        let leftovers = [
            format!("{p}-{S3}.pdf.part"),                 // a kill while the PDF was being written
            format!("{p}-{S3}.json.part"),                // …or its metadata
            format!("{p}-20261012T130000000Z.pdf"),       // a kill between the two renames: no metadata
            format!("{p}-20261012T140000000Z.json"),      // metadata without its PDF
        ];
        for name in &leftovers {
            std::fs::write(r.join(name), b"x").unwrap();
        }
        // The metadata without its PDF must be readable to be judged an orphan.
        let lost = ReportMeta { v: 2, id: "20261012T140000000Z".into(), file: format!("{p}-20261012T140000000Z.pdf"), name: "x.pdf".into(), lang: "pt".into(), fractions: None, visit: None, pages: 1, bytes: 4, created_at: "x".into(), pdf_elsewhere: false };
        std::fs::write(r.join(&leftovers[3]), serde_json::to_vec(&lost).unwrap()).unwrap();
        // Metadata whose PDF has another size is a leftover too (a torn write).
        std::fs::write(r.join(format!("{p}-20261012T150000000Z.pdf")), b"%PDF").unwrap();
        let torn = ReportMeta { v: 2, id: "20261012T150000000Z".into(), file: format!("{p}-20261012T150000000Z.pdf"), name: "x.pdf".into(), lang: "pt".into(), fractions: None, visit: None, pages: 1, bytes: 99, created_at: "x".into(), pdf_elsewhere: false };
        std::fs::write(r.join(format!("{p}-20261012T150000000Z.json")), serde_json::to_vec(&torn).unwrap()).unwrap();
        std::fs::write(r.join(format!("{p}-notes.txt")), b"not a report").unwrap();

        let live: HashSet<String> = [p.clone()].into();
        let report = sweep(&root, &live);
        let expected: Vec<String> = leftovers.iter().cloned().chain([format!("{p}-20261012T150000000Z.pdf"), format!("{p}-20261012T150000000Z.json")]).collect();
        assert_eq!(sorted(&report.quarantined), sorted(&expected.iter().map(|n| format!("reports/{n}")).collect::<Vec<_>>()));
        assert!(report.removed.is_empty() && report.warnings.is_empty(), "{report:?}");
        for name in &expected {
            assert!(trashed(&root, &p, name).exists(), "{name} in the quarantine");
        }
        assert_eq!(list(&root, &p).unwrap().len(), 2, "both whole reports stay");
        assert!(r.join(format!("{p}-notes.txt")).exists());
    }

    /// Review of PR #11, finding 2: metadata the sweep cannot read now, cannot parse, of another
    /// version (a newer build rolled back) or naming another file is kept **with its PDF**, and
    /// logged; before the fix the sweep removed both. Even when that PDF is missing: the sweep does
    /// not judge what it cannot read.
    #[test]
    fn metadata_the_sweep_cannot_read_or_understand_is_kept_with_its_pdf() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let r = root.join("reports");
        let p = ids::new_id();
        let stamps: Vec<String> = (0..6).map(|i| format!("20261012T1{i}0000000Z")).collect();
        for s in &stamps {
            write_report(&root, &p, s, b"%PDF-1", new_report("Obra - 2026-10-22 - PT.pdf")).unwrap();
        }
        let meta = |s: &str| r.join(format!("{p}-{s}.json"));
        let pdf = |s: &str| r.join(format!("{p}-{s}.pdf"));
        let v2: serde_json::Value = serde_json::from_slice(&std::fs::read(meta(&stamps[0])).unwrap()).unwrap();
        // 0: held so that it cannot be read (Windows: a scanner's exclusive open; Unix: no read
        //    permission). 1: does not parse. 2: version 3 with a new field. 3: version 3 whose PDF is
        //    missing. 4: names another report's PDF. 5: untouched.
        std::fs::write(meta(&stamps[1]), b"{ \"v\": 2, \"id\": ").unwrap();
        let mut v3 = v2.clone();
        v3["v"] = 3.into();
        v3["id"] = stamps[2].clone().into();
        v3["file"] = format!("{p}-{}.pdf", stamps[2]).into();
        v3["visit"] = "x".into();
        std::fs::write(meta(&stamps[2]), serde_json::to_vec(&v3).unwrap()).unwrap();
        v3["id"] = stamps[3].clone().into();
        v3["file"] = format!("{p}-{}.pdf", stamps[3]).into();
        std::fs::write(meta(&stamps[3]), serde_json::to_vec(&v3).unwrap()).unwrap();
        std::fs::remove_file(pdf(&stamps[3])).unwrap();
        let mut other = v2.clone();
        other["id"] = stamps[4].clone().into();
        std::fs::write(meta(&stamps[4]), serde_json::to_vec(&other).unwrap()).unwrap();
        #[cfg(windows)]
        let held = {
            use std::os::windows::fs::OpenOptionsExt;
            Some(std::fs::OpenOptions::new().read(true).share_mode(0).open(meta(&stamps[0])).unwrap())
        };
        #[cfg(unix)]
        let held = {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(meta(&stamps[0]), std::fs::Permissions::from_mode(0o000)).unwrap();
            // Root reads anything: then only the other cases are checked here.
            std::fs::read(meta(&stamps[0])).is_err().then_some(())
        };
        let before = names(&r);
        let live: HashSet<String> = [p.clone()].into();

        let report = sweep(&root, &live);
        assert!(report.quarantined.is_empty() && report.removed.is_empty(), "{report:?}");
        assert_eq!(names(&r), before, "every file stays");
        assert_eq!(report.warnings.len(), if held.is_some() { 5 } else { 4 }, "{report:?}");
        assert!(report.warnings.iter().any(|w| w.contains("version 3")), "{report:?}");
        #[cfg(windows)]
        drop(held);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(meta(&stamps[0]), std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        // Readable again: the report is back in the history, nothing was lost.
        let shown: Vec<String> = list(&root, &p).unwrap().into_iter().map(|m| m.id).collect();
        assert_eq!(shown, [stamps[5].clone(), stamps[0].clone()]);
    }

    /// A report that came with an imported project (D-035): in the history and kept by the sweep
    /// without a PDF, never handed out, deleted like any other.
    #[test]
    fn a_report_from_another_device_is_listed_without_its_pdf() {
        let dir = tempfile::tempdir().unwrap();
        let (data, share) = (dir.path(), dir.path().join("cache"));
        let p = ids::new_id();
        let (_, mine) = write_report(data, &p, S1, b"%PDF-1", new_report("Obra - 1.pdf")).unwrap();
        let row = |id: &str| {
            let mut r = crate::archive::format::ReportRow::from(mine.clone());
            r.id = id.into();
            r
        };
        adopt(data, &p, &row(S1)).unwrap();
        adopt(data, &p, &row(S2)).unwrap();
        let seen: Vec<_> = list(data, &p).unwrap().into_iter().map(|m| (m.id, m.pdf_elsewhere)).collect();
        assert_eq!(seen, [(S2.to_string(), true), (S1.to_string(), false)], "the one made here keeps its PDF");

        let live = HashSet::from([p.clone()]);
        let root = data.canonicalize().unwrap();
        assert_eq!(sweep(&root, &live), SweepReport::default());
        assert_eq!(list(data, &p).unwrap().len(), 2);

        assert_eq!(share_copy(data, &p, S2, &share).unwrap(), None);
        assert_eq!(save_copy(data, &p, S2, &data.join("x.pdf")).unwrap(), None);
        assert!(!data.join("x.pdf").exists());
        delete(data, &share, &p, S2).unwrap();
        assert_eq!(list(data, &p).unwrap(), [mine]);
        // Metadata written before the field existed, and by this version for its own reports, has none.
        let raw = std::fs::read_to_string(data.join(format!("reports/{p}-{S1}.json"))).unwrap();
        assert!(!raw.contains("pdfElsewhere"));
    }
}
