//! Visits (Sprint 7c, D-032). A project has at most one open visit (a partial unique index backs
//! the rule); every observation records the visit it was created in, every photo the visit it was
//! taken in, and a resolved observation the visit that resolved it (`observations::resolve`).
//! "Carried over" is derived, never copied: an observation that is open and was created in an
//! earlier visit. Open or closed is `resolved_at` alone: a reopened observation keeps the visit that
//! had closed it in `resolved_visit_id` (D-033), so a query on that column also checks `resolved_at`.
//! A closed visit cannot be reopened (a new one is started); only an open visit
//! that nothing refers to can be discarded (one started by mistake).
use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::Serialize;
use time::macros::format_description;
use time::Date;

use crate::models::Visit;
use crate::{clock, ids, reports, CoreError, Result};

/// Longest attendees text, in characters.
pub const ATTENDEES_MAX: usize = 500;

fn row_to_visit(r: &Row<'_>) -> rusqlite::Result<Visit> {
    Ok(Visit {
        id: r.get("id")?,
        project_id: r.get("project_id")?,
        number: r.get("number")?,
        date: r.get("date")?,
        attendees: r.get("attendees")?,
        closed_at: r.get("closed_at")?,
        created_at: r.get("created_at")?,
    })
}

/// `yyyy-mm-dd`, a real calendar date, in exactly that spelling (so the stored text sorts).
pub(crate) fn check_date(date: &str) -> Result<String> {
    let fmt = format_description!("[year]-[month]-[day]");
    let d = date.trim();
    let ok = Date::parse(d, fmt).ok().and_then(|p| p.format(fmt).ok()).is_some_and(|back| back == d);
    if ok {
        Ok(d.to_string())
    } else {
        Err(CoreError::Validation(format!("visit date must be yyyy-mm-dd: {date:?}")))
    }
}

pub(crate) fn check_attendees(attendees: &str) -> Result<String> {
    let a = attendees.trim();
    if a.chars().count() > ATTENDEES_MAX {
        return Err(CoreError::Validation(format!("attendees longer than {ATTENDEES_MAX} characters")));
    }
    Ok(a.to_string())
}

pub fn get(conn: &Connection, id: &str) -> Result<Visit> {
    conn.query_row("SELECT * FROM visit WHERE id = ?1", [id], row_to_visit).optional()?.ok_or(CoreError::NotFound)
}

/// The project's open visit, if any.
pub fn open_for(conn: &Connection, project_id: &str) -> Result<Option<Visit>> {
    Ok(conn
        .query_row("SELECT * FROM visit WHERE project_id = ?1 AND closed_at IS NULL", [project_id], row_to_visit)
        .optional()?)
}

/// The visit the project is in: the open one, else the latest (the report names it, the visit card
/// shows it).
pub fn current(conn: &Connection, project_id: &str) -> Result<Option<Visit>> {
    if let Some(v) = open_for(conn, project_id)? {
        return Ok(Some(v));
    }
    Ok(conn
        .query_row("SELECT * FROM visit WHERE project_id = ?1 ORDER BY number DESC LIMIT 1", [project_id], row_to_visit)
        .optional()?)
}

/// The project's visits, oldest first.
pub fn list(conn: &Connection, project_id: &str) -> Result<Vec<Visit>> {
    let mut stmt = conn.prepare("SELECT * FROM visit WHERE project_id = ?1 ORDER BY number")?;
    let rows = stmt.query_map([project_id], row_to_visit)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Starts a visit: the next number, open, with its date (`yyyy-mm-dd`) and optional attendees.
/// `visit_open` while another is open. Touches `project.updated_at` (the projects list's order).
pub fn start(conn: &Connection, project_id: &str, date: &str, attendees: &str) -> Result<Visit> {
    start_replacing(conn, project_id, None, date, attendees)
}

/// [`start`], ending the project's open visit `replacing` in the same transaction: if the new visit
/// cannot be started (a bad date, a database error) the old one is still open, as it was.
/// `replacing` that is not the project's open visit ends nothing.
pub fn start_replacing(conn: &Connection, project_id: &str, replacing: Option<&str>, date: &str, attendees: &str) -> Result<Visit> {
    let date = check_date(date)?;
    let attendees = check_attendees(attendees)?;
    let tx = conn.unchecked_transaction()?;
    if tx.query_row("SELECT 1 FROM project WHERE id = ?1", [project_id], |_| Ok(())).optional()?.is_none() {
        return Err(CoreError::NotFound);
    }
    if let Some(old) = replacing {
        tx.execute("UPDATE visit SET closed_at = ?3 WHERE id = ?1 AND project_id = ?2 AND closed_at IS NULL", params![old, project_id, clock::now_iso()])?;
    }
    if open_for(&tx, project_id)?.is_some() {
        return Err(CoreError::VisitOpen);
    }
    let number: i64 = tx.query_row("SELECT COALESCE(max(number), 0) + 1 FROM visit WHERE project_id = ?1", [project_id], |r| r.get(0))?;
    let id = ids::new_id();
    let now = clock::now_iso();
    tx.execute(
        "INSERT INTO visit(id, project_id, date, attendees, number, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, project_id, date, attendees, number, now],
    )?;
    tx.execute("UPDATE project SET updated_at = ?2 WHERE id = ?1", params![project_id, now])?;
    tx.commit()?;
    get(conn, &id)
}

/// Changes the date and the attendees, of an open or a closed visit (attendees are often filled in
/// at the office, after the visit).
pub fn update(conn: &Connection, id: &str, date: &str, attendees: &str) -> Result<Visit> {
    let date = check_date(date)?;
    let attendees = check_attendees(attendees)?;
    let n = conn.execute("UPDATE visit SET date = ?2, attendees = ?3 WHERE id = ?1", params![id, date, attendees])?;
    if n == 0 {
        return Err(CoreError::NotFound);
    }
    get(conn, id)
}

/// Ends the visit. Closing a closed visit changes nothing.
pub fn close(conn: &Connection, id: &str) -> Result<Visit> {
    let n = conn.execute("UPDATE visit SET closed_at = ?2 WHERE id = ?1 AND closed_at IS NULL", params![id, clock::now_iso()])?;
    if n == 0 {
        get(conn, id)?; // NotFound for an id that does not exist
    }
    get(conn, id)
}

/// [`discard`] for the app: also `visit_in_use` when a report of the project names the visit (its
/// cover and its history entry say "Visita N", and a new visit would take the number again).
pub fn discard_unreported(conn: &Connection, data_dir: &Path, id: &str) -> Result<()> {
    let visit = get(conn, id)?;
    if reports::list(data_dir, &visit.project_id)?.iter().any(|r| r.visit.as_ref().is_some_and(|v| v.id == id)) {
        return Err(CoreError::VisitInUse);
    }
    discard(conn, id)
}

/// Removes an open visit that nothing refers to (no observation created or resolved in it, no
/// photo taken in it): one started by mistake. `visit_in_use` otherwise, also for a closed visit.
pub fn discard(conn: &Connection, id: &str) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    let visit = get(&tx, id)?;
    let used: i64 = tx.query_row(
        "SELECT (SELECT count(*) FROM observation WHERE created_visit_id = ?1 OR (resolved_visit_id = ?1 AND resolved_at IS NOT NULL))
              + (SELECT count(*) FROM photo WHERE visit_id = ?1)",
        [id],
        |r| r.get(0),
    )?;
    if !visit.is_open() || used > 0 {
        return Err(CoreError::VisitInUse);
    }
    tx.execute("DELETE FROM visit WHERE id = ?1", [id])?;
    tx.commit()?;
    Ok(())
}

/// What the visit card shows: the project's current visit and where the follow-up stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VisitStatus {
    /// The open visit, else the latest; `None` when the project has had none.
    pub visit: Option<Visit>,
    /// Open now and created in an earlier visit: what this visit carries over.
    pub carried_open: i64,
    /// Resolved in this visit, and still resolved.
    pub resolved_here: i64,
    /// Created in this visit.
    pub new_here: i64,
    /// Open now, whatever visit created them.
    pub open_total: i64,
}

pub fn status(conn: &Connection, project_id: &str) -> Result<VisitStatus> {
    let visit = current(conn, project_id)?;
    let id = visit.as_ref().map(|v| v.id.as_str());
    let count = |sql: &str| -> Result<i64> { Ok(conn.query_row(sql, params![project_id, id], |r| r.get(0))?) };
    Ok(VisitStatus {
        carried_open: count(
            "SELECT count(*) FROM observation WHERE project_id = ?1 AND resolved_at IS NULL AND (created_visit_id IS NULL OR created_visit_id IS NOT ?2)",
        )?,
        resolved_here: count("SELECT count(*) FROM observation WHERE project_id = ?1 AND resolved_at IS NOT NULL AND resolved_visit_id IS ?2 AND ?2 IS NOT NULL")?,
        new_here: count("SELECT count(*) FROM observation WHERE project_id = ?1 AND created_visit_id IS ?2 AND ?2 IS NOT NULL")?,
        open_total: conn.query_row("SELECT count(*) FROM observation WHERE project_id = ?1 AND resolved_at IS NULL", [project_id], |r| r.get(0))?,
        visit,
    })
}
