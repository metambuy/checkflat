//! Observations as pins. A draft pin exists only in the UI; [`create_observation`] is the save of
//! the observation sheet and the only place a sequence number is taken, so a cancelled draft never
//! leaves a gap. Saving needs an open visit (D-032), recorded on the observation and its photos;
//! [`resolve`] and [`reopen`] close and reopen an observation within a visit. How the number is chosen lives in [`assign_ref`] alone (D-020): per project or
//! per fraction. Until a report includes a sequence, [`delete_pin`] renumbers the rest of it with
//! no gaps and its counter follows; once frozen ([`sequences`], D-031) the counter only grows and
//! a deleted number is never reused (D-017).
use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::Serialize;

use crate::models::{Observation, Project};
use crate::paths::RelPath;
use crate::photos::{PhotoAnnotation, PhotoInput};
use crate::refs::{self, Scope, Template};
use crate::repo::sequences::Counter;
use crate::repo::{fractions, photos, plans, projects, sequences, settings, visits};
use crate::{clock, ids, CoreError, Result};

/// Photos per observation (client 2026-10-13, D-025); checked on create and edit, before anything
/// is touched. The observation sheet stops offering the camera/picker at this count.
pub const MAX_PHOTOS: usize = 3;

fn check_photo_count(count: usize) -> Result<()> {
    match count {
        0 => Err(CoreError::PhotoRequired),
        n if n > MAX_PHOTOS => Err(CoreError::PhotoLimit { max: MAX_PHOTOS }),
        _ => Ok(()),
    }
}

pub(crate) fn check_pos(x: f64, y: f64) -> Result<()> {
    let ok = |v: f64| v.is_finite() && (0.0..=1.0).contains(&v);
    if ok(x) && ok(y) {
        Ok(())
    } else {
        Err(CoreError::Validation(format!("pin position out of range: ({x}, {y})")))
    }
}

/// Observation columns joined with the project's ref settings, so every row renders its ref,
/// whether its sequence is frozen (`provisional` = not yet, D-031), and the number and date of the
/// visit that resolved it.
const SELECT: &str = "SELECT o.*, p.code AS p_code, p.ref_template AS p_template, p.seq_scope AS p_scope,
    rv.number AS rv_number, rv.date AS rv_date,
    NOT EXISTS (SELECT 1 FROM sequence_freeze f WHERE f.project_id = o.project_id AND f.seq_key = o.seq_key) AS provisional
    FROM observation o JOIN project p ON p.id = o.project_id LEFT JOIN visit rv ON rv.id = o.resolved_visit_id";

/// A project's stored template. Templates are validated on save; a bad one must still never break
/// a read.
fn stored_template(code: &str, template: &str) -> Template {
    Template::parse(template).unwrap_or_else(|e| {
        log::warn!("project {code}: stored ref template rejected ({e}); using the default");
        Template::parse(refs::DEFAULT_TEMPLATE).expect("default template parses")
    })
}

fn row_to_observation(r: &Row<'_>) -> rusqlite::Result<Observation> {
    let code: String = r.get("p_code")?;
    let template: String = r.get("p_template")?;
    let scope: String = r.get("p_scope")?;
    let fraction: String = r.get("fraction")?;
    let seq: i64 = r.get("seq")?;
    let template = stored_template(&code, &template);
    let scope = Scope::parse(&scope).unwrap_or(Scope::Project);
    Ok(Observation {
        id: r.get("id")?,
        project_id: r.get("project_id")?,
        plan_id: r.get("plan_id")?,
        display_ref: template.render(&code, &fraction, seq),
        marker: refs::marker(scope, &template, &fraction, seq),
        fraction,
        seq,
        seq_key: r.get("seq_key")?,
        provisional: r.get("provisional")?,
        x_norm: r.get("x_norm")?,
        y_norm: r.get("y_norm")?,
        description: r.get("description")?,
        created_visit_id: r.get("created_visit_id")?,
        resolved_visit_id: r.get("resolved_visit_id")?,
        resolved_visit_number: r.get("rv_number")?,
        resolved_visit_date: r.get("rv_date")?,
        resolved_at: r.get("resolved_at")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}

pub fn get(conn: &Connection, id: &str) -> Result<Observation> {
    conn.query_row(&format!("{SELECT} WHERE o.id = ?1"), [id], row_to_observation)
        .optional()?
        .ok_or(CoreError::NotFound)
}

/// Pins of a plan in display order: by fraction (when numbers run per fraction), then sequence.
pub fn list_for_plan(conn: &Connection, plan_id: &str) -> Result<Vec<Observation>> {
    let mut stmt = conn.prepare(&format!("{SELECT} WHERE o.plan_id = ?1 ORDER BY o.seq_key, o.seq"))?;
    let rows = stmt.query_map([plan_id], row_to_observation)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Every observation of a project, open and closed, newest first (the in-app list's order; the
/// report sorts by reference instead, D-030). `id` is a UUID v7, so it breaks ties in the same
/// millisecond chronologically.
pub fn list_for_project(conn: &Connection, project_id: &str) -> Result<Vec<Observation>> {
    let mut stmt = conn.prepare(&format!("{SELECT} WHERE o.project_id = ?1 ORDER BY o.created_at DESC, o.id DESC"))?;
    let rows = stmt.query_map([project_id], row_to_observation)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Open observations of a project (not resolved), newest first. The report's open section.
pub fn list_open_for_project(conn: &Connection, project_id: &str) -> Result<Vec<Observation>> {
    let mut stmt =
        conn.prepare(&format!("{SELECT} WHERE o.project_id = ?1 AND o.resolved_at IS NULL ORDER BY o.created_at DESC, o.id DESC"))?;
    let rows = stmt.query_map([project_id], row_to_observation)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Closed (resolved) observations of a project, newest first: the report's closed section.
pub fn list_closed_for_project(conn: &Connection, project_id: &str) -> Result<Vec<Observation>> {
    let mut stmt =
        conn.prepare(&format!("{SELECT} WHERE o.project_id = ?1 AND o.resolved_at IS NOT NULL ORDER BY o.created_at DESC, o.id DESC"))?;
    let rows = stmt.query_map([project_id], row_to_observation)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The number [`assign_ref`] would give next for `fraction` under `scope` (read-only; the
/// fraction need not exist yet). The number is never below an existing seq + 1 in the same scope,
/// so a seq edited upwards or an imported row cannot collide.
pub fn peek_seq(conn: &Connection, project: &Project, scope: Scope, fraction: &str) -> Result<i64> {
    let seq_key = scope.seq_key(fraction);
    // A blank fraction has its own sequence in either scope (`seq_key = ''`, counter
    // `project.next_seq`); only a named fraction under per-fraction numbering uses its own counter.
    let counter = Counter::of(scope, fraction).read(conn, project)?;
    let highest: i64 = conn.query_row(
        "SELECT COALESCE(max(seq) + 1, 1) FROM observation WHERE project_id = ?1 AND seq_key = ?2",
        params![project.id, seq_key],
        |r| r.get(0),
    )?;
    Ok(counter.max(highest))
}

/// Takes the next sequence number for `fraction` under the project's scope and advances that
/// scope's counter ([`Counter`]: `project.next_seq`, or `fraction.next_seq` for a named fraction
/// under per-fraction numbering; a blank fraction always uses the project's, D-030). The only
/// place a number is issued; [`delete_pin`]'s renumbering is the only other writer of `seq` and
/// the counters. Must run inside the transaction that inserts the observation. Issuing a number
/// touches `project.updated_at` in both scopes (the projects list is ordered by it). Returns
/// `(seq, seq_key)`.
fn assign_ref(tx: &Connection, project: &Project, fraction: &str, now: &str) -> Result<(i64, String)> {
    let scope = project.seq_scope;
    let seq = peek_seq(tx, project, scope, fraction)?;
    let counter = Counter::of(scope, fraction);
    if counter.write(tx, &project.id, seq + 1, now)? != 1 {
        return Err(CoreError::Validation(format!("fraction {fraction} does not exist")));
    }
    Ok((seq, scope.seq_key(fraction).to_string()))
}

/// Save of the observation sheet: in one transaction add the fraction if it is new
/// ([`fractions::ensure`], whose canonical code is what gets stored), assign the ref
/// ([`assign_ref`]), insert the observation and move its staged photos in
/// ([`photos::attach`]); one to [`MAX_PHOTOS`] photos are required. The project must have an open
/// visit (`no_open_visit`), which both the observation and its photos record (D-032). The sheet's
/// stored draft goes in the same transaction (D-036). On any error nothing changes (staged files are back in `tmp/`).
#[allow(clippy::too_many_arguments)]
pub fn create_observation(
    conn: &Connection,
    data_dir: &Path,
    plan_id: &str,
    x: f64,
    y: f64,
    fraction: &str,
    description: &str,
    new_photos: &[PhotoInput],
) -> Result<Observation> {
    check_photo_count(new_photos.len())?;
    check_pos(x, y)?;
    let fraction = refs::validate_code(fraction)?;
    let plan = plans::get(conn, plan_id)?;
    let id = ids::new_id();
    let now = clock::now_iso();
    let tx = conn.unchecked_transaction()?;
    let project = projects::get(&tx, &plan.project_id)?;
    let visit = visits::open_for(&tx, &project.id)?.ok_or(CoreError::NoOpenVisit)?;
    let fraction = if fraction.is_empty() { fraction } else { fractions::ensure(&tx, &project.id, &fraction)?.code };
    let (seq, seq_key) = assign_ref(&tx, &project, &fraction, &now)?;
    tx.execute(
        "INSERT INTO observation(id, project_id, plan_id, fraction, seq, seq_key, x_norm, y_norm, description, created_visit_id, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11)",
        params![id, project.id, plan_id, fraction, seq, seq_key, x, y, description.trim(), visit.id, now],
    )?;
    settings::clear_sheet_draft(&tx)?;
    let moved = photos::attach(&tx, data_dir, &project.id, &id, new_photos, &now, Some(&visit.id))?;
    if let Err(e) = tx.commit() {
        photos::revert(&moved);
        return Err(e.into());
    }
    get(conn, &id)
}

/// Save of the sheet in edit mode: the description and the photos (add the staged ones, remove
/// the listed ids, set the annotations of kept ones). The fraction, and so the ref, never change
/// here. The observation must end up with one to [`MAX_PHOTOS`] photos; an observation migrated
/// from Sprint 3a (none) satisfies the minimum by adding one.
/// One transaction: on any error the rows are unchanged and staged files are back in `tmp/`;
/// the sheet's stored draft goes with the save, as on create; removed files are deleted after the commit (row first, D-010). Photos added here record the
/// project's open visit, or none when no visit is open (an edit at the office stays possible).
pub fn update_observation(
    conn: &Connection,
    data_dir: &Path,
    id: &str,
    description: &str,
    new_photos: &[PhotoInput],
    remove_ids: &[String],
    annotations: &[PhotoAnnotation],
) -> Result<Observation> {
    let obs = get(conn, id)?;
    let existing = photos::list_for_observation(conn, id)?;
    let mut removed: Vec<&crate::models::Photo> = Vec::new();
    for rid in remove_ids {
        let Some(p) = existing.iter().find(|p| &p.id == rid) else {
            return Err(CoreError::Validation(format!("photo {rid} does not belong to this observation")));
        };
        if !removed.iter().any(|r| r.id == p.id) {
            removed.push(p);
        }
    }
    check_photo_count(existing.len() - removed.len() + new_photos.len())?;
    let annotations = photos::prepare_annotations(annotations, &existing, &removed)?;
    let now = clock::now_iso();
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "UPDATE observation SET description = ?2, updated_at = ?3 WHERE id = ?1",
        params![id, description.trim(), now],
    )?;
    for p in &removed {
        tx.execute("DELETE FROM photo WHERE id = ?1", [&p.id])?;
    }
    settings::clear_sheet_draft(&tx)?;
    let visit = visits::open_for(&tx, &obs.project_id)?;
    let moved = photos::attach(&tx, data_dir, &obs.project_id, id, new_photos, &now, visit.as_ref().map(|v| v.id.as_str()))?;
    if let Err(e) = photos::set_annotations(&tx, id, &annotations).and_then(|()| Ok(tx.commit()?)) {
        photos::revert(&moved);
        return Err(e);
    }
    let files: Vec<RelPath> = removed.iter().map(|p| p.file_path.clone()).collect();
    photos::remove_files(data_dir, &files);
    get(conn, id)
}

/// Marks the observation resolved in the project's open visit (`no_open_visit` without one),
/// storing the visit and the time. It may be resolved in the visit that created it. Resolving a
/// resolved observation changes nothing. The observation keeps its number and its place in its
/// sequence (D-031 renumbering treats it like any other). For one that was reopened, this visit
/// replaces the one that had closed it before (D-033: only the last closure is kept).
pub fn resolve(conn: &Connection, id: &str) -> Result<Observation> {
    let tx = conn.unchecked_transaction()?;
    let obs = get(&tx, id)?;
    let visit = visits::open_for(&tx, &obs.project_id)?.ok_or(CoreError::NoOpenVisit)?;
    if obs.resolved_at.is_none() {
        tx.execute(
            "UPDATE observation SET resolved_visit_id = ?2, resolved_at = ?3, updated_at = ?3 WHERE id = ?1",
            params![id, visit.id, clock::now_iso()],
        )?;
    }
    tx.commit()?;
    get(conn, id)
}

/// Opens a resolved observation again, with the same number, in the project's open visit
/// (`no_open_visit` without one). In the visit that resolved it this is an undo: nothing is left of
/// the resolution. In a later visit the problem came back (client 2026-12-17, D-033): only
/// `resolved_at` is cleared, which makes it open everywhere, and `resolved_visit_id` keeps the visit
/// that had closed it until it is resolved again. Reopening an open observation changes nothing.
pub fn reopen(conn: &Connection, id: &str) -> Result<Observation> {
    let tx = conn.unchecked_transaction()?;
    let obs = get(&tx, id)?;
    let visit = visits::open_for(&tx, &obs.project_id)?.ok_or(CoreError::NoOpenVisit)?;
    if obs.resolved_at.is_some() {
        tx.execute(
            "UPDATE observation SET resolved_visit_id = NULLIF(resolved_visit_id, ?2), resolved_at = NULL, updated_at = ?3 WHERE id = ?1",
            params![id, visit.id, clock::now_iso()],
        )?;
    }
    tx.commit()?;
    get(conn, id)
}

pub fn move_pin(conn: &Connection, id: &str, x: f64, y: f64) -> Result<Observation> {
    check_pos(x, y)?;
    let n = conn.execute(
        "UPDATE observation SET x_norm = ?2, y_norm = ?3, updated_at = ?4 WHERE id = ?1",
        params![id, x, y, clock::now_iso()],
    )?;
    if n == 0 {
        return Err(CoreError::NotFound);
    }
    get(conn, id)
}

/// Deletes a confirmed pin: in one transaction the row (its photo rows cascade) and, while its
/// sequence is not frozen, the renumbering of the rest of the sequence ([`renumber`]); then, after
/// the commit, the photo files (row first, D-010). In a frozen sequence the number is not reused
/// and nothing else changes (D-017); its counter is first made to cover the numbers it has
/// ([`cover_numbers`]).
pub fn delete_pin(conn: &Connection, data_dir: &Path, id: &str) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    let obs = get(&tx, id)?;
    let files: Vec<RelPath> = photos::list_for_observation(&tx, id)?.into_iter().map(|p| p.file_path).collect();
    let project = projects::get(&tx, &obs.project_id)?;
    let frozen = sequences::is_frozen(&tx, &obs.project_id, &obs.seq_key)?;
    if frozen {
        cover_numbers(&tx, &project, &obs.seq_key)?; // while the row still counts
    }
    tx.execute("DELETE FROM observation WHERE id = ?1", [id])?;
    if !frozen {
        renumber(&tx, &project, &obs.seq_key, &clock::now_iso())?;
    }
    tx.commit()?;
    photos::remove_files(data_dir, &files);
    Ok(())
}

/// Makes a frozen sequence's counter at least its highest number + 1, adding the fraction row when
/// the list lacks the code. The app keeps both true on its own; an imported row may not (D-031
/// finding 8), and then deleting the highest number would give it out again.
fn cover_numbers(tx: &Connection, project: &Project, seq_key: &str) -> Result<()> {
    let counter = Counter::of(project.seq_scope, seq_key);
    if let Counter::Fraction(code) = &counter {
        fractions::ensure(tx, &project.id, code)?;
    }
    let next = peek_seq(tx, project, project.seq_scope, seq_key)?;
    if counter.read(tx, project)? < next {
        counter.write(tx, &project.id, next, &clock::now_iso())?;
    }
    Ok(())
}

/// Numbers the sequence's observations 1..n in their current order and sets its counter to n + 1
/// (D-031). One row at a time, ascending: SQLite checks `UNIQUE (project_id, seq_key, seq)` per
/// row, and the rank of a row is never above its number, so the slot it moves to is always free
/// (the rows before it hold 1..rank-1, the rows after it hold numbers above its own). Ranking
/// rather than "minus one above the deleted number" also closes any older gap. Only rows that move
/// get a new `updated_at`.
fn renumber(tx: &Connection, project: &Project, seq_key: &str, now: &str) -> Result<()> {
    let rows: Vec<(String, i64)> = {
        let mut stmt = tx.prepare("SELECT id, seq FROM observation WHERE project_id = ?1 AND seq_key = ?2 ORDER BY seq")?;
        let rows = stmt.query_map(params![project.id, seq_key], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut update = tx.prepare("UPDATE observation SET seq = ?2, updated_at = ?3 WHERE id = ?1")?;
    for (rank, (id, seq)) in (1_i64..).zip(&rows) {
        if *seq != rank {
            update.execute(params![id, rank, now])?;
        }
    }
    let next = rows.len() as i64 + 1;
    if Counter::of(project.seq_scope, seq_key).write(tx, &project.id, next, now)? != 1 {
        // A code that observations carry but the list lacks (an import, D-030 finding 4): its
        // counter reads as 1 and `peek_seq` takes max(seq) + 1, so nothing collides.
        log::warn!("project {}: sequence {seq_key:?} has no fraction row; its counter was not reset", project.id);
    }
    Ok(())
}

/// What deleting an observation would do to the numbers, for the confirmation (D-031).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteEffect {
    /// The observation's ref as it is now.
    #[serde(rename = "ref")]
    pub display_ref: String,
    /// Its sequence is not frozen: the numbers after it move down by one.
    pub provisional: bool,
    /// How many observations come after it in its sequence, on every plan (they move only when
    /// `provisional`).
    pub after: i64,
    /// The first of them, by its ref as it is now (`None` when it is the last).
    pub next_ref: Option<String>,
    /// That observation's ref after the delete: its own fraction with the number [`renumber`]
    /// gives it. Under per-project numbering one sequence holds several fractions, so it is not
    /// the deleted ref (LAM-03 deleted: LAM-A-04 becomes LAM-A-03). Equal to `next_ref` in a
    /// frozen sequence, where nothing moves.
    pub next_new_ref: Option<String>,
    /// When it is the last of a provisional sequence: the number the next new observation in that
    /// sequence gets (its own number, or lower if [`renumber`] closes an older gap). Only the
    /// number: the ref depends on that observation's fraction.
    pub reissued_seq: Option<i64>,
}

pub fn delete_effect(conn: &Connection, id: &str) -> Result<DeleteEffect> {
    let obs = get(conn, id)?;
    // A count and the first row only: a long sequence must not be built row by row under the lock.
    let after: i64 = conn.query_row(
        "SELECT count(*) FROM observation WHERE project_id = ?1 AND seq_key = ?2 AND seq > ?3",
        params![obs.project_id, obs.seq_key, obs.seq],
        |r| r.get(0),
    )?;
    let next: Option<Observation> = conn
        .query_row(
            &format!("{SELECT} WHERE o.project_id = ?1 AND o.seq_key = ?2 AND o.seq > ?3 ORDER BY o.seq LIMIT 1"),
            params![obs.project_id, obs.seq_key, obs.seq],
            row_to_observation,
        )
        .optional()?;
    let next = next.as_ref();
    // `renumber` ranks the sequence, so after the delete its place (the next one, or the next
    // number issued) takes the deleted one's rank: how many rows are at or before it now.
    let rank = if obs.provisional {
        Some(conn.query_row(
            "SELECT count(*) FROM observation WHERE project_id = ?1 AND seq_key = ?2 AND seq <= ?3",
            params![obs.project_id, obs.seq_key, obs.seq],
            |r| r.get::<_, i64>(0),
        )?)
    } else {
        None
    };
    let next_new_ref = match (next, rank) {
        (Some(n), Some(rank)) => {
            let project = projects::get(conn, &obs.project_id)?;
            Some(stored_template(&project.code, &project.ref_template).render(&project.code, &n.fraction, rank))
        }
        (Some(n), None) => Some(n.display_ref.clone()),
        (None, _) => None,
    };
    Ok(DeleteEffect {
        provisional: obs.provisional,
        after,
        next_ref: next.map(|o| o.display_ref.clone()),
        next_new_ref,
        reissued_seq: if next.is_none() { rank } else { None },
        display_ref: obs.display_ref,
    })
}
