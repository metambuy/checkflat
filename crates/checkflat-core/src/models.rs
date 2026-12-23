use serde::{Deserialize, Serialize};

use crate::paths::RelPath;
use crate::refs::Scope;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    pub address: String,
    /// Project code shown by `{PROJ}` in the ref template (may be empty).
    pub code: String,
    /// Ref template (`refs::Template`), e.g. `{PROJ}-{FRAC}-{SEQ:2}`.
    pub ref_template: String,
    /// Whether sequence numbers run per project or per fraction (D-020).
    pub seq_scope: Scope,
    /// Next sequence number when `seq_scope` is `project`.
    pub next_seq: i64,
    /// `seq_scope` can no longer change: a number is issued (`next_seq > 1` here or on any
    /// fraction, an observation exists, or a sequence is frozen; the last two also hold for an
    /// imported code with no fraction row, D-034). A frozen sequence's counter never goes back, so
    /// after the first report the lock is permanent; before it, deleting every observation returns the counters to 1 and the
    /// scope can change again (D-031).
    pub scope_locked: bool,
    /// Some sequence of the project is frozen (a report included it, or migration 3 froze numbers
    /// that may be in reports sent before it): a lock is then for good. Without it, deleting
    /// every observation releases the scope (the settings text says which, review of PR 12).
    pub numbers_frozen: bool,
    pub observation_count: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSummary {
    pub id: String,
    pub name: String,
    pub address: String,
    pub plan_count: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub id: String,
    pub project_id: String,
    pub file_path: RelPath,
    pub title: String,
    pub width_pt: f64,
    pub height_pt: f64,
    pub created_at: String,
}

/// A fraction (unit) of a project, e.g. `A`, `1D`, or `PC` for common areas. Observations store
/// its `code`; `next_seq` is the counter used when numbers run per fraction.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fraction {
    pub id: String,
    pub project_id: String,
    pub code: String,
    pub next_seq: i64,
    pub created_at: String,
}

/// A site visit (Sprint 7c, D-032). `number` is the "Visita 2" a printed report names, fixed per
/// project; `date` is `yyyy-mm-dd` (the day of the visit, set by the user); a visit is open until
/// `closed_at` is set, and a project has at most one open visit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Visit {
    pub id: String,
    pub project_id: String,
    pub number: i64,
    pub date: String,
    /// Free text, shown on the report's cover only when it is not empty.
    pub attendees: String,
    pub closed_at: Option<String>,
    pub created_at: String,
}

impl Visit {
    pub fn is_open(&self) -> bool {
        self.closed_at.is_none()
    }
}

/// An observation. The displayed ref is computed from the project's template and never stored
/// (`refs`). Photos are in [`Photo`]; the visit it was created in and the one that resolved it are
/// `created_visit_id` / `resolved_visit_id` (D-032).
///
/// **Open or closed is `resolved_at` alone.** `resolved_visit_id` with no `resolved_at` is an
/// observation that visit closed and a later visit reopened: it is open, and the visit is kept only
/// to say where it had been closed (D-033).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Observation {
    pub id: String,
    pub project_id: String,
    pub plan_id: String,
    /// Fraction code (canonical case from the `fraction` table); empty when none.
    pub fraction: String,
    pub seq: i64,
    /// The sequence the number belongs to (`''` or the fraction code, D-020).
    pub seq_key: String,
    /// The number can still change: no generated report has included its sequence yet, so
    /// deleting an earlier observation in it renumbers this one (D-031).
    pub provisional: bool,
    /// Full displayed ref, e.g. `LAM-A-03`.
    #[serde(rename = "ref")]
    pub display_ref: String,
    /// Short label for the pin marker: `3` (numbers per project) or `A-03` (per fraction).
    pub marker: String,
    pub x_norm: f64,
    pub y_norm: f64,
    pub description: String,
    pub created_visit_id: Option<String>,
    pub resolved_visit_id: Option<String>,
    /// Number and date (`yyyy-mm-dd`) of the visit `resolved_visit_id`, as the app names it.
    pub resolved_visit_number: Option<i64>,
    pub resolved_visit_date: Option<String>,
    pub resolved_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// A stored photo: `projects/<project_id>/photos/<id>.jpg`, long side ≤ 1600 px, orientation applied.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Photo {
    pub id: String,
    pub observation_id: String,
    pub visit_id: Option<String>,
    pub file_path: RelPath,
    /// UTC, RFC 3339 (EXIF capture time, or the import time when the file has none).
    pub taken_at: String,
    /// Annotation shapes (Sprint 4), flattened onto the photo at report time; `None` until drawn.
    pub annotation_json: Option<String>,
    pub created_at: String,
}
