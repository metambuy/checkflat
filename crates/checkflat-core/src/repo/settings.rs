use rusqlite::{params, Connection, OptionalExtension};

use crate::Result;

pub const LANGUAGE: &str = "language";
/// The unsaved input of the open observation sheet (`DRAFT_KEY` in src/lib/sheet/draft.ts).
pub const SHEET_DRAFT: &str = "sheet_draft";

pub fn get(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row("SELECT value FROM setting WHERE key = ?1", [key], |r| r.get(0))
        .optional()?)
}

pub fn set(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO setting(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

/// Forgets the sheet's draft inside the transaction that saves the sheet, so the two cannot come
/// apart: an app closed just after the save must not offer the same observation again (D-036).
pub(crate) fn clear_sheet_draft(tx: &Connection) -> Result<()> {
    tx.execute("DELETE FROM setting WHERE key = ?1", [SHEET_DRAFT])?;
    Ok(())
}
