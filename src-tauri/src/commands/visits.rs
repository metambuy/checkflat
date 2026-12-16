//! Visits (Sprint 7c, D-032): start, edit, end and discard a visit, and the follow-up status of
//! the project screen's card. Resolving and reopening observations are in `observations`.
use checkflat_core::models::Visit;
use checkflat_core::repo::visits::{self, VisitStatus};
use tauri::AppHandle;

use crate::error::AppResult;
use crate::state::run_db;

/// The visit card: the open visit (else the latest) with what the follow-up looks like in it.
#[tauri::command]
pub async fn get_visit_status(app: AppHandle, project_id: String) -> AppResult<VisitStatus> {
    run_db(app, move |c, _| visits::status(c, &project_id)).await
}

/// Starts a visit dated `date` (`yyyy-mm-dd`, the page sends its local today) with optional
/// attendees. Refused (`visit_open`) while another is open, unless `replacing` names it: that visit
/// is ended in the same transaction (the gate's "end it and start new").
#[tauri::command]
pub async fn start_visit(app: AppHandle, project_id: String, date: String, attendees: String, replacing: Option<String>) -> AppResult<Visit> {
    run_db(app, move |c, _| visits::start_replacing(c, &project_id, replacing.as_deref(), &date, &attendees)).await
}

#[tauri::command]
pub async fn update_visit(app: AppHandle, id: String, date: String, attendees: String) -> AppResult<Visit> {
    run_db(app, move |c, _| visits::update(c, &id, &date, &attendees)).await
}

/// Ends the visit; what is still open carries over to the next one with no further action.
#[tauri::command]
pub async fn close_visit(app: AppHandle, id: String) -> AppResult<Visit> {
    run_db(app, move |c, _| visits::close(c, &id)).await
}

/// Cancels an open visit nothing was done in and no report names (`visit_in_use` otherwise): a visit
/// started by mistake.
#[tauri::command]
pub async fn discard_visit(app: AppHandle, id: String) -> AppResult<()> {
    run_db(app, move |c, dir| visits::discard_unreported(c, dir, &id)).await
}
