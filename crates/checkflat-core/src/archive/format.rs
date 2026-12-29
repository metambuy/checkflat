//! The archive format, version 1:
//!
//! ```text
//! manifest.json          versions, app version, export date, counts, photos whose file was missing
//! project.json           the project's rows and the metadata of its reports ([`Rows`])
//! plans/<plan_id>.pdf
//! photos/<photo_id>.jpg
//! ```
//!
//! Rows travel as JSON and not as a SQLite file: opening a foreign database runs its schema and
//! triggers. Entries are stored, not compressed: PDFs and JPEGs hardly shrink, and refusing
//! compressed entries rules out decompression bombs. Tiles, thumbnails, settings, report PDFs,
//! `file_path` and the children's `project_id` are left out (the last two are rebuilt from the ids).
//!
//! [`Rows::check`] and the limits below apply to an export as well as to an import, so the app never
//! makes an archive it cannot read.
use std::collections::{BTreeMap, HashMap, HashSet};

use rusqlite::{Connection, Row, ToSql};
use serde::{Deserialize, Serialize};

use crate::annotation::Annotation;
use crate::error::ArchiveProblem;
use crate::migrations::LATEST_VERSION;
use crate::refs::{self, Scope, Template};
use crate::repo::observations::{check_pos, MAX_PHOTOS};
use crate::repo::visits::{check_attendees, check_date};
use crate::reports::{self, ReportMeta, ReportVisit};
use crate::{clock, ids, CoreError, Result};

pub const FORMAT: u32 = 1;
pub const SCHEMA: u32 = LATEST_VERSION as u32;

pub const MANIFEST: &str = "manifest.json";
pub const PROJECT: &str = "project.json";

pub const MAX_ARCHIVE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
pub const MAX_ENTRIES: usize = 20_000;
/// `project.json` (and `manifest.json`).
pub const MAX_JSON_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_PLAN_BYTES: u64 = 200 * 1024 * 1024;
pub const MAX_PHOTO_BYTES: u64 = 10 * 1024 * 1024;
/// Highest number or counter accepted: far above any project, far below where `+ 1` overflows.
const MAX_NUMBER: i64 = 1_000_000_000;

pub fn plan_entry(id: &str) -> String {
    format!("plans/{id}.pdf")
}

pub fn photo_entry(id: &str) -> String {
    format!("photos/{id}.jpg")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manifest {
    pub format: u32,
    pub schema: u32,
    pub app_version: String,
    /// UTC RFC 3339.
    pub exported_at: String,
    pub counts: Counts,
    /// Ids of the photos whose file was missing or unreadable on the exporting device.
    pub missing_photos: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Counts {
    pub plans: usize,
    pub visits: usize,
    pub observations: usize,
    pub photos: usize,
}

/// The two versions alone, read first: a newer format may have any other fields.
#[derive(Deserialize)]
struct Versions {
    format: u32,
    schema: u32,
}

impl Manifest {
    pub fn parse(json: &[u8]) -> Result<Manifest> {
        let unreadable = |e: serde_json::Error| ArchiveProblem::Unreadable(format!("{MANIFEST}: {e}"));
        let v: Versions = serde_json::from_slice(json).map_err(unreadable)?;
        if v.format > FORMAT || v.schema > SCHEMA {
            return Err(ArchiveProblem::TooNew.into());
        }
        // Format 1 began with schema 4, so there is no older one to convert.
        if v.format != FORMAT || v.schema != SCHEMA {
            return Err(ArchiveProblem::UnknownVersion.into());
        }
        let m: Manifest = serde_json::from_slice(json).map_err(unreadable)?;
        check_time("manifest exportedAt", &m.exported_at)?;
        Ok(m)
    }
}

/// A table's row as it travels: the struct, its column list, its reader and its insert come from one
/// list of fields, so a column cannot be read and then forgotten in the insert. `extra` is what the
/// archive leaves out and the importer supplies.
macro_rules! row {
    ($(#[$meta:meta])* $name:ident, $table:literal, { $($field:ident : $ty:ty),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        #[serde(deny_unknown_fields)]
        pub struct $name { $(pub $field: $ty),* }

        impl $name {
            pub const TABLE: &'static str = $table;
            pub const COLUMNS: &'static [&'static str] = &[$(stringify!($field)),*];

            fn read(r: &Row<'_>) -> rusqlite::Result<Self> {
                Ok($name { $($field: r.get(stringify!($field))?),* })
            }

            fn insert(&self, conn: &Connection, extra: &[(&str, &dyn ToSql)]) -> Result<()> {
                let mut columns: Vec<&str> = Self::COLUMNS.to_vec();
                let mut values: Vec<&dyn ToSql> = vec![$(&self.$field),*];
                for (c, v) in extra {
                    columns.push(*c);
                    values.push(*v);
                }
                let marks: Vec<String> = (1..=columns.len()).map(|i| format!("?{i}")).collect();
                let sql = format!("INSERT INTO {}({}) VALUES ({})", $table, columns.join(", "), marks.join(", "));
                conn.prepare_cached(&sql)?.execute(values.as_slice())?;
                Ok(())
            }
        }
    };
}

row!(ProjectRow, "project", {
    id: String,
    name: String,
    address: String,
    code: String,
    ref_template: String,
    seq_scope: String,
    next_seq: i64,
    created_at: String,
    updated_at: String,
});
row!(FractionRow, "fraction", { id: String, code: String, next_seq: i64, created_at: String });
row!(PlanRow, "plan", { id: String, title: String, width_pt: f64, height_pt: f64, created_at: String });
row!(VisitRow, "visit", {
    id: String,
    date: String,
    attendees: String,
    notes: String,
    report_lang: String,
    created_at: String,
    number: i64,
    closed_at: Option<String>,
});
row!(
    /// `resolved_at` alone says open or closed; `resolved_visit_id` with no `resolved_at` is a reopened
    /// observation (D-033). Both travel exactly as they are.
    ObservationRow, "observation", {
    id: String,
    plan_id: String,
    fraction: String,
    seq: i64,
    seq_key: String,
    x_norm: f64,
    y_norm: f64,
    description: String,
    created_visit_id: Option<String>,
    resolved_visit_id: Option<String>,
    resolved_at: Option<String>,
    created_at: String,
    updated_at: String,
});
row!(PhotoRow, "photo", {
    id: String,
    observation_id: String,
    visit_id: Option<String>,
    taken_at: String,
    annotation_json: Option<String>,
    created_at: String,
});
row!(FreezeRow, "sequence_freeze", { seq_key: String, frozen_at: String, source: String });

/// A report of the project as its history shows it. The PDF does not travel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReportRow {
    pub id: String,
    pub name: String,
    pub lang: String,
    pub fractions: Option<Vec<String>>,
    pub visit: Option<ReportVisit>,
    pub pages: usize,
    pub bytes: u64,
    pub created_at: String,
}

impl From<ReportMeta> for ReportRow {
    fn from(m: ReportMeta) -> Self {
        ReportRow { id: m.id, name: m.name, lang: m.lang, fractions: m.fractions, visit: m.visit, pages: m.pages, bytes: m.bytes, created_at: m.created_at }
    }
}

/// `project.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rows {
    pub project: ProjectRow,
    pub fractions: Vec<FractionRow>,
    pub plans: Vec<PlanRow>,
    pub visits: Vec<VisitRow>,
    pub observations: Vec<ObservationRow>,
    pub photos: Vec<PhotoRow>,
    pub sequence_freezes: Vec<FreezeRow>,
    pub reports: Vec<ReportRow>,
}

fn rows_err(what: impl std::fmt::Display) -> CoreError {
    ArchiveProblem::Rows(what.to_string()).into()
}

fn links_err(what: impl std::fmt::Display) -> CoreError {
    ArchiveProblem::Links(what.to_string()).into()
}

/// A UTC time as the app writes them. Only the shape matters for sorting, so older spellings of the
/// fraction pass, but not another zone.
fn check_time(what: &str, s: &str) -> Result<()> {
    if s.len() <= 32 && s.ends_with('Z') && clock::parse_iso(s).is_some() {
        Ok(())
    } else {
        Err(rows_err(format!("{what}: not a UTC time")))
    }
}

fn check_number(what: &str, n: i64) -> Result<()> {
    if (1..=MAX_NUMBER).contains(&n) {
        Ok(())
    } else {
        Err(rows_err(format!("{what}: {n} is out of range")))
    }
}

fn check_lang(what: &str, lang: &str) -> Result<()> {
    if matches!(lang, "en" | "pt") { Ok(()) } else { Err(rows_err(format!("{what}: language {lang:?}"))) }
}

/// A fraction code must be exactly what [`refs::validate_code`] makes of it: a space at either end is
/// refused, not trimmed (D-034).
fn check_code(code: &str) -> Result<()> {
    if refs::validate_code(code).is_ok_and(|c| c == code) {
        Ok(())
    } else {
        Err(ArchiveProblem::Code(code.to_string()).into())
    }
}

/// Every id canonical and used once in its table; returns the set, for the references.
fn id_set<'a>(what: &str, all: impl Iterator<Item = &'a String>) -> Result<HashSet<&'a str>> {
    let mut set = HashSet::new();
    for id in all {
        if !ids::is_id(id) {
            return Err(links_err(format!("{what} id {id:?} is not an id")));
        }
        if !set.insert(id.as_str()) {
            return Err(links_err(format!("{what} id {id} twice")));
        }
    }
    Ok(set)
}

impl Rows {
    /// The project's rows and its report history as they are now (`NotFound` for no such project).
    pub fn read(conn: &Connection, project_id: &str, history: Vec<ReportMeta>) -> Result<Rows> {
        fn all<T>(conn: &Connection, sql: &str, project_id: &str, read: fn(&Row<'_>) -> rusqlite::Result<T>) -> Result<Vec<T>> {
            let mut stmt = conn.prepare(sql)?;
            let rows = stmt.query_map([project_id], read)?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        }
        let project = all(conn, "SELECT * FROM project WHERE id = ?1", project_id, ProjectRow::read)?.pop().ok_or(CoreError::NotFound)?;
        Ok(Rows {
            project,
            fractions: all(conn, "SELECT * FROM fraction WHERE project_id = ?1 ORDER BY id", project_id, FractionRow::read)?,
            plans: all(conn, "SELECT * FROM plan WHERE project_id = ?1 ORDER BY id", project_id, PlanRow::read)?,
            visits: all(conn, "SELECT * FROM visit WHERE project_id = ?1 ORDER BY number", project_id, VisitRow::read)?,
            observations: all(conn, "SELECT * FROM observation WHERE project_id = ?1 ORDER BY id", project_id, ObservationRow::read)?,
            photos: all(
                conn,
                "SELECT p.* FROM photo p JOIN observation o ON o.id = p.observation_id WHERE o.project_id = ?1 ORDER BY p.id",
                project_id,
                PhotoRow::read,
            )?,
            sequence_freezes: all(conn, "SELECT * FROM sequence_freeze WHERE project_id = ?1 ORDER BY seq_key", project_id, FreezeRow::read)?,
            reports: history.into_iter().map(ReportRow::from).collect(),
        })
    }

    /// Inserts every row (not the reports, which are files). Run it inside a transaction.
    pub fn insert(&self, conn: &Connection) -> Result<()> {
        let pid = &self.project.id;
        let owner: (&str, &dyn ToSql) = ("project_id", pid);
        self.project.insert(conn, &[])?;
        for f in &self.fractions {
            f.insert(conn, &[owner])?;
        }
        for p in &self.plans {
            let path = crate::paths::plan_file(pid, &p.id);
            p.insert(conn, &[owner, ("file_path", &path.as_str())])?;
        }
        for v in &self.visits {
            v.insert(conn, &[owner])?;
        }
        for o in &self.observations {
            o.insert(conn, &[owner])?;
        }
        for p in &self.photos {
            let path = crate::paths::photo_file(pid, &p.id);
            p.insert(conn, &[("file_path", &path.as_str())])?;
        }
        for f in &self.sequence_freezes {
            f.insert(conn, &[owner])?;
        }
        Ok(())
    }

    pub fn counts(&self) -> Counts {
        Counts { plans: self.plans.len(), visits: self.visits.len(), observations: self.observations.len(), photos: self.photos.len() }
    }

    pub fn scope(&self) -> Result<Scope> {
        Scope::parse(&self.project.seq_scope).map_err(rows_err)
    }

    /// The app's own rules on every row, and that the rows belong together. Changes nothing.
    pub fn check(&self) -> Result<()> {
        let scope = self.check_project()?;
        let plans = id_set("plan", self.plans.iter().map(|p| &p.id))?;
        let visits = id_set("visit", self.visits.iter().map(|v| &v.id))?;
        let observations = id_set("observation", self.observations.iter().map(|o| &o.id))?;
        id_set("photo", self.photos.iter().map(|p| &p.id))?;
        for p in &self.plans {
            if p.title.trim().is_empty() {
                return Err(rows_err("plan without a title"));
            }
            if ![p.width_pt, p.height_pt].iter().all(|v| v.is_finite() && *v > 0.0) {
                return Err(rows_err("plan size"));
            }
            check_time("plan created_at", &p.created_at)?;
        }
        self.check_fractions(scope)?;
        self.check_visits()?;
        self.check_observations(scope, &plans, &visits)?;
        self.check_photos(&observations, &visits)?;
        self.reports.iter().try_for_each(ReportRow::check)?;
        let mut stamps = HashSet::new();
        if !self.reports.iter().all(|r| stamps.insert(&r.id)) {
            return Err(rows_err("a report id twice"));
        }
        Ok(())
    }

    fn check_project(&self) -> Result<Scope> {
        let p = &self.project;
        if !ids::is_id(&p.id) {
            return Err(links_err("project id"));
        }
        if p.name.trim().is_empty() {
            return Err(rows_err("project without a name"));
        }
        if !refs::validate_code(&p.code).is_ok_and(|c| c == p.code) {
            return Err(rows_err("project code"));
        }
        let scope = self.scope()?;
        Template::parse(&p.ref_template).and_then(|t| t.validate_for(scope)).map_err(rows_err)?;
        check_number("project next_seq", p.next_seq)?;
        check_time("project created_at", &p.created_at)?;
        check_time("project updated_at", &p.updated_at)?;
        Ok(scope)
    }

    fn check_fractions(&self, scope: Scope) -> Result<()> {
        id_set("fraction", self.fractions.iter().map(|f| &f.id))?;
        let mut codes = HashSet::new();
        for f in &self.fractions {
            check_code(&f.code)?;
            if f.code.is_empty() || !codes.insert(f.code.to_lowercase()) {
                return Err(rows_err(format!("fraction {:?} empty or listed twice", f.code)));
            }
            check_number("fraction next_seq", f.next_seq)?;
            check_time("fraction created_at", &f.created_at)?;
        }
        for z in &self.sequence_freezes {
            check_code(&z.seq_key)?;
            if scope == Scope::Project && !z.seq_key.is_empty() {
                return Err(rows_err("a frozen fraction in a project numbered as a whole"));
            }
            if !matches!(z.source.as_str(), "report" | "migration") {
                return Err(rows_err("freeze source"));
            }
            check_time("frozen_at", &z.frozen_at)?;
        }
        Ok(())
    }

    fn check_visits(&self) -> Result<()> {
        let mut numbers = HashSet::new();
        for v in &self.visits {
            check_number("visit number", v.number)?;
            if !numbers.insert(v.number) {
                return Err(rows_err(format!("visit number {} twice", v.number)));
            }
            if check_date(&v.date).map_err(rows_err)? != v.date {
                return Err(rows_err("visit date"));
            }
            check_attendees(&v.attendees).map_err(rows_err)?;
            check_lang("visit", &v.report_lang)?;
            check_time("visit created_at", &v.created_at)?;
            if let Some(t) = &v.closed_at {
                check_time("visit closed_at", t)?;
            }
        }
        if self.visits.iter().filter(|v| v.closed_at.is_none()).count() > 1 {
            return Err(rows_err("more than one open visit"));
        }
        Ok(())
    }

    fn check_observations(&self, scope: Scope, plans: &HashSet<&str>, visits: &HashSet<&str>) -> Result<()> {
        let mut numbers = HashSet::new();
        for o in &self.observations {
            check_code(&o.fraction)?;
            check_code(&o.seq_key)?;
            if o.seq_key.to_lowercase() != scope.seq_key(&o.fraction).to_lowercase() {
                return Err(rows_err("an observation's sequence is not its fraction's"));
            }
            check_number("observation seq", o.seq)?;
            // Compared as the app compares codes (Unicode case), which SQLite's NOCASE does not: two
            // spellings of one code are one sequence, and the archive is refused, never renumbered.
            if !numbers.insert((o.seq_key.to_lowercase(), o.seq)) {
                return Err(ArchiveProblem::Numbers(o.seq_key.clone()).into());
            }
            check_pos(o.x_norm, o.y_norm).map_err(rows_err)?;
            check_time("observation created_at", &o.created_at)?;
            check_time("observation updated_at", &o.updated_at)?;
            if let Some(t) = &o.resolved_at {
                check_time("observation resolved_at", t)?;
            }
            if !plans.contains(o.plan_id.as_str()) {
                return Err(links_err("an observation's plan"));
            }
            if [&o.created_visit_id, &o.resolved_visit_id].into_iter().flatten().any(|v| !visits.contains(v.as_str())) {
                return Err(links_err("an observation's visit"));
            }
        }
        Ok(())
    }

    fn check_photos(&self, observations: &HashSet<&str>, visits: &HashSet<&str>) -> Result<()> {
        let mut per_observation: HashMap<&str, usize> = HashMap::new();
        for p in &self.photos {
            if !observations.contains(p.observation_id.as_str()) {
                return Err(links_err("a photo's observation"));
            }
            if p.visit_id.as_ref().is_some_and(|v| !visits.contains(v.as_str())) {
                return Err(links_err("a photo's visit"));
            }
            // None at all is allowed: observations of Sprint 3a.
            let n = per_observation.entry(&p.observation_id).or_default();
            *n += 1;
            if *n > MAX_PHOTOS {
                return Err(rows_err(format!("more than {MAX_PHOTOS} photos in an observation")));
            }
            if let Some(json) = &p.annotation_json {
                Annotation::parse(json).map_err(rows_err)?;
            }
            check_time("photo taken_at", &p.taken_at)?;
            check_time("photo created_at", &p.created_at)?;
        }
        Ok(())
    }

    /// One spelling per code, and a fraction row for every code in use, whose counter covers its
    /// numbers (D-034: the core relies on both). The listed spelling wins; with none, the first in
    /// the order of the text. Call it after [`Rows::check`], which has refused what would collide.
    pub fn canonicalize(&mut self) -> Result<()> {
        let scope = self.scope()?;
        let mut spelling: BTreeMap<String, String> = self.fractions.iter().map(|f| (f.code.to_lowercase(), f.code.clone())).collect();
        let mut used: Vec<&String> =
            self.observations.iter().map(|o| &o.fraction).chain(self.sequence_freezes.iter().map(|z| &z.seq_key)).filter(|c| !c.is_empty()).collect();
        used.sort();
        let mut unlisted: Vec<String> = Vec::new();
        for code in used {
            if let std::collections::btree_map::Entry::Vacant(e) = spelling.entry(code.to_lowercase()) {
                e.insert(code.clone());
                unlisted.push(code.clone());
            }
        }
        for code in unlisted {
            self.fractions.push(FractionRow { id: ids::new_id(), code, next_seq: 1, created_at: clock::now_iso() });
        }
        let canonical = |code: &str| spelling.get(&code.to_lowercase()).cloned().unwrap_or_default(); // "" stays ""
        for o in &mut self.observations {
            o.fraction = canonical(&o.fraction);
            o.seq_key = scope.seq_key(&o.fraction).to_string();
        }
        for z in &mut self.sequence_freezes {
            z.seq_key = canonical(&z.seq_key);
        }
        // Two spellings of one frozen sequence become one row: the first freeze.
        self.sequence_freezes.sort_by(|a, b| (&a.seq_key, &a.frozen_at).cmp(&(&b.seq_key, &b.frozen_at)));
        self.sequence_freezes.dedup_by(|b, a| a.seq_key == b.seq_key);
        self.cover_numbers();
        Ok(())
    }

    /// Every counter at least its sequence's highest number + 1.
    fn cover_numbers(&mut self) {
        let mut next: HashMap<&str, i64> = HashMap::new();
        for o in &self.observations {
            let n = next.entry(&o.seq_key).or_insert(1);
            *n = (*n).max(o.seq + 1);
        }
        for (key, n) in next {
            if key.is_empty() {
                self.project.next_seq = self.project.next_seq.max(n);
            } else if let Some(f) = self.fractions.iter_mut().find(|f| f.code == key) {
                f.next_seq = f.next_seq.max(n);
            }
        }
    }
}

impl ReportRow {
    pub(super) fn check(&self) -> Result<()> {
        if !reports::is_stamp(&self.id) || !reports::is_safe_name(&self.name) {
            return Err(rows_err("a report's id or name"));
        }
        check_lang("report", &self.lang)?;
        for code in self.fractions.iter().flatten() {
            check_code(code)?;
        }
        if let Some(v) = &self.visit {
            // The visit is not looked up: what the report printed stays true whatever became of it.
            if !ids::is_id(&v.id) {
                return Err(links_err("a report's visit"));
            }
            check_number("report visit", v.number)?;
            check_date(&v.date).map_err(rows_err)?;
        }
        check_time("report created_at", &self.created_at)
    }
}

/// A stored photo: a JPEG within the app's own size limit. Reads the header only.
pub fn check_photo(bytes: &[u8]) -> Result<()> {
    let bad = |why: String| CoreError::from(ArchiveProblem::BadFile(format!("photo: {why}")));
    if bytes.len() as u64 > MAX_PHOTO_BYTES {
        return Err(ArchiveProblem::TooLarge("photo".into()).into());
    }
    let (w, h) = image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Jpeg).into_dimensions().map_err(|e| bad(e.to_string()))?;
    if w == 0 || h == 0 || w.max(h) > crate::photos::MAX_LONG_SIDE {
        return Err(bad(format!("{w} × {h} px")));
    }
    Ok(())
}

/// A plan: one readable page. Returns its size, which the file decides (as in the plan import).
pub fn check_plan(bytes: &[u8]) -> Result<crate::pdf::PdfInfo> {
    if bytes.len() as u64 > MAX_PLAN_BYTES {
        return Err(ArchiveProblem::TooLarge("plan".into()).into());
    }
    let info = crate::pdf::inspect_bytes(bytes).map_err(|e| ArchiveProblem::BadFile(format!("plan: {e}")))?;
    if info.page_count != 1 {
        return Err(ArchiveProblem::BadFile(format!("plan: {} pages", info.page_count)).into());
    }
    Ok(info)
}
