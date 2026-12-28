//! Per-project fraction list (D-020). Codes are unique per project case-insensitively; the row's
//! `code` is the canonical spelling every observation stores. A fraction that has issued a number
//! (`next_seq > 1`) or is used by an observation can never be deleted, so numbers are not reused.
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::Serialize;

use crate::models::Fraction;
use crate::refs;
use crate::{clock, ids, CoreError, Result};

fn row_to_fraction(r: &Row<'_>) -> rusqlite::Result<Fraction> {
    Ok(Fraction {
        id: r.get("id")?,
        project_id: r.get("project_id")?,
        code: r.get("code")?,
        next_seq: r.get("next_seq")?,
        created_at: r.get("created_at")?,
    })
}

/// The project's fractions in natural order (`2E` before `10A`, [`refs::fraction_cmp`]).
pub fn list(conn: &Connection, project_id: &str) -> Result<Vec<Fraction>> {
    let mut stmt = conn.prepare("SELECT * FROM fraction WHERE project_id = ?1")?;
    let rows = stmt.query_map([project_id], row_to_fraction)?;
    let mut all: Vec<Fraction> = rows.collect::<rusqlite::Result<_>>()?;
    all.sort_by(|a, b| refs::fraction_cmp(&a.code, &b.code));
    Ok(all)
}

/// One line of the project screen's Fractions section: a fraction (`""` = no fraction), how many
/// open observations it has and how many closed ones (D-032).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FractionCount {
    pub code: String,
    pub count: i64,
    pub closed: i64,
}

/// The Fractions section (D-030): the blank fraction first, only when it has observations (open or,
/// since D-032, closed: a fraction with only closed ones can still be put in a report), then every
/// listed fraction (also with none) and any code that observations carry but the list lacks (a
/// fraction deleted from the list cannot happen while it is used, but an imported row could), all in
/// natural order. `count` is open observations: what the list and the report's open section show.
pub fn summary(conn: &Connection, project_id: &str) -> Result<Vec<FractionCount>> {
    let mut stmt = conn.prepare(
        "SELECT fraction, sum(resolved_at IS NULL), sum(resolved_at IS NOT NULL) FROM observation WHERE project_id = ?1 GROUP BY fraction COLLATE NOCASE",
    )?;
    let used: Vec<(String, i64, i64)> = stmt.query_map([project_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
    let counts_of = |code: &str| used.iter().find(|(c, _, _)| c.to_lowercase() == code.to_lowercase()).map_or((0, 0), |(_, open, closed)| (*open, *closed));
    let mut out: Vec<FractionCount> = list(conn, project_id)?
        .into_iter()
        .map(|f| {
            let (count, closed) = counts_of(&f.code);
            FractionCount { count, closed, code: f.code }
        })
        .collect();
    for (code, open, closed) in &used {
        if !code.is_empty() && !out.iter().any(|f| f.code.to_lowercase() == code.to_lowercase()) {
            out.push(FractionCount { code: code.clone(), count: *open, closed: *closed });
        }
    }
    out.sort_by(|a, b| refs::fraction_cmp(&a.code, &b.code));
    let (open, closed) = counts_of("");
    if open + closed > 0 {
        out.insert(0, FractionCount { code: String::new(), count: open, closed });
    }
    Ok(out)
}

pub fn get(conn: &Connection, id: &str) -> Result<Fraction> {
    conn.query_row("SELECT * FROM fraction WHERE id = ?1", [id], row_to_fraction)
        .optional()?
        .ok_or(CoreError::NotFound)
}

/// The project's fraction with this code, compared case-insensitively in Rust (full Unicode:
/// `Ático` = `ático`; SQLite's NOCASE only folds ASCII, so the DB constraint alone is not enough).
/// The list is per project and short, so it is scanned rather than queried.
pub fn find(conn: &Connection, project_id: &str, code: &str) -> Result<Option<Fraction>> {
    let wanted = code.to_lowercase();
    Ok(list(conn, project_id)?.into_iter().find(|f| f.code.to_lowercase() == wanted))
}

/// The canonical spelling of a code the project knows: a listed fraction, or a code its observations
/// carry although the list lacks it (an imported row, D-030 finding 4, D-034). `None` for any other
/// code. Compared as in [`find`].
pub fn known(conn: &Connection, project_id: &str, code: &str) -> Result<Option<String>> {
    if let Some(f) = find(conn, project_id, code)? {
        return Ok(Some(f.code));
    }
    let wanted = code.to_lowercase();
    let mut stmt = conn.prepare("SELECT DISTINCT fraction FROM observation WHERE project_id = ?1 AND fraction <> '' ORDER BY fraction")?;
    let carried: Vec<String> = stmt.query_map([project_id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(carried.into_iter().find(|c| c.to_lowercase() == wanted))
}

/// Insert-or-get: typing a new fraction adds it. Returns the stored row, so callers use its
/// canonical `code`. Runs inside the caller's transaction when part of an observation save.
///
/// A code that observations already carry (an import) keeps their spelling, and its counter starts
/// after their highest number, so a number deleted later is not given out again (D-031 finding 8).
pub fn ensure(conn: &Connection, project_id: &str, code: &str) -> Result<Fraction> {
    let code = refs::validate_code(code)?;
    if code.is_empty() {
        return Err(CoreError::Validation("fraction code is empty".into()));
    }
    if let Some(f) = find(conn, project_id, &code)? {
        return Ok(f);
    }
    let code = known(conn, project_id, &code)?.unwrap_or(code);
    let id = ids::new_id();
    // Under per-project numbering no `seq_key` is a fraction code, so the counter starts at 1.
    conn.execute(
        "INSERT INTO fraction(id, project_id, code, next_seq, created_at)
         VALUES (?1, ?2, ?3, (SELECT COALESCE(max(seq) + 1, 1) FROM observation WHERE project_id = ?2 AND seq_key = ?3), ?4)",
        params![id, project_id, code, clock::now_iso()],
    )?;
    get(conn, &id)
}

/// Add from the settings screen (same as [`ensure`]; an existing code returns that row).
pub fn add(conn: &Connection, project_id: &str, code: &str) -> Result<Fraction> {
    let tx = conn.unchecked_transaction()?;
    if !tx.query_row("SELECT 1 FROM project WHERE id = ?1", [project_id], |_| Ok(())).optional()?.is_some() {
        return Err(CoreError::NotFound);
    }
    let f = ensure(&tx, project_id, code)?;
    tx.commit()?;
    Ok(f)
}

/// Deletes a fraction that never issued a number and no observation uses; otherwise
/// `FractionInUse` (D-017: numbers are never reused, so neither is the fraction's counter).
pub fn delete(conn: &Connection, id: &str) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    let f = get(&tx, id)?;
    let used: i64 = tx.query_row(
        "SELECT count(*) FROM observation WHERE project_id = ?1 AND fraction = ?2",
        params![f.project_id, f.code],
        |r| r.get(0),
    )?;
    if used > 0 || f.next_seq > 1 {
        return Err(CoreError::FractionInUse { count: used });
    }
    tx.execute("DELETE FROM fraction WHERE id = ?1", [id])?;
    tx.commit()?;
    Ok(())
}
