//! Project archives (Sprint 8b, D-035; `checkflat_core::archive`): export with Guardar and Partilhar
//! on Android, import on desktop. The WebView passes ids, tokens and names, never a path: the save
//! dialog and the file picker are opened from here.
use checkflat_core::archive::export::{self, Exported};
use checkflat_core::archive::import::{self, Choice, Preview};
use tauri::AppHandle;
use tauri_plugin_camera_capture::CameraCaptureExt;

use crate::commands::report::{plugin_error, refuse_while_any_generating, share_root};
use crate::error::{AppError, AppResult};
use crate::state::{run_db, run_db_with, run_fs};

/// Exports the project into the share cache; `date` is the device's local date (`yyyy-mm-dd`), for the
/// file name. Fixes the project's numbers. Holds the database lock to the end.
#[tauri::command]
pub async fn export_project(app: AppHandle, project_id: String, date: String) -> AppResult<Exported> {
    let root = share_root(&app)?;
    let version = app.package_info().version.to_string();
    run_db(app, move |c, dir| {
        let started = std::time::Instant::now();
        let e = export::export(c, dir, &project_id, &root, &date, &version)?;
        log::info!("export: {} bytes, {} photos, {} missing, {} ms", e.bytes, e.photos, e.missing_photos, started.elapsed().as_millis());
        Ok(e)
    })
    .await
}

/// Partilhar: the exported file through the system share sheet (Android).
#[tauri::command]
pub async fn share_export(app: AppHandle, project_id: String, export_id: String, title: String) -> AppResult<()> {
    let root = share_root(&app)?;
    let path = run_fs(app.clone(), move |_| export::exported(&root, &project_id, &export_id)).await?;
    tauri::async_runtime::spawn_blocking(move || app.camera_capture().share_pdf(path.to_string_lossy().into_owned(), title))
        .await
        .map_err(AppError::internal)?
        .map_err(|e| plugin_error(e, "no_share_app"))
}

/// Guardar: the system's save dialog, then a copy to where the user chose. `false` when cancelled.
/// Android only: the laptop does not export.
#[tauri::command]
pub async fn save_export(app: AppHandle, project_id: String, export_id: String) -> AppResult<bool> {
    #[cfg(mobile)]
    return save_export_mobile(app, project_id, export_id).await;
    #[cfg(desktop)]
    {
        let _ = (app, project_id, export_id);
        Err(AppError::new("internal", "projects are exported on Android"))
    }
}

#[cfg(mobile)]
async fn save_export_mobile(app: AppHandle, project_id: String, export_id: String) -> AppResult<bool> {
    use tauri_plugin_dialog::DialogExt;
    use tauri_plugin_fs::{FsExt, OpenOptions};
    let root = share_root(&app)?;
    let source = run_fs(app.clone(), move |_| export::exported(&root, &project_id, &export_id)).await?;
    tauri::async_runtime::spawn_blocking(move || {
        let name = source.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let Some(dest) = app.dialog().file().set_file_name(name).add_filter("ZIP", &["zip"]).blocking_save_file() else { return Ok(false) };
        let failed = |e: std::io::Error| {
            if e.kind() == std::io::ErrorKind::StorageFull { AppError::new("no_space", e.to_string()) } else { AppError::new("save_failed", e.to_string()) }
        };
        // `wt` for a content:// address: an existing file is emptied first.
        let mut opts = OpenOptions::new();
        opts.write(true).truncate(true).create(true);
        let mut from = std::fs::File::open(&source)?;
        let mut to = app.fs().open(dest, opts).map_err(failed)?;
        std::io::copy(&mut from, &mut to).map_err(failed)?;
        // Some document providers hand out a pipe, which cannot be synced; the bytes are written.
        if let Err(e) = to.sync_all() {
            if e.kind() == std::io::ErrorKind::StorageFull {
                return Err(failed(e));
            }
            log::warn!("saved export not synced: {e}");
        }
        Ok(true)
    })
    .await
    .map_err(AppError::internal)?
}

/// "Importar projeto" (desktop): the file picker, then a private copy of the file, checked whole.
/// `None` when cancelled. A refused file leaves nothing behind.
#[tauri::command]
pub async fn pick_project_archive(app: AppHandle, window: tauri::Window, title: String) -> AppResult<Option<Preview>> {
    #[cfg(desktop)]
    return pick_project_archive_desktop(app, window, title).await;
    #[cfg(mobile)]
    {
        let _ = (app, window, title);
        Err(AppError::new("internal", "projects are imported on the computer"))
    }
}

#[cfg(desktop)]
async fn pick_project_archive_desktop(app: AppHandle, window: tauri::Window, title: String) -> AppResult<Option<Preview>> {
    use tauri_plugin_dialog::DialogExt;
    let dialog = app.clone();
    let picked = tauri::async_runtime::spawn_blocking(move || {
        dialog.dialog().file().set_parent(&window).set_title(title).add_filter("Checkflat", &["zip"]).blocking_pick_file()
    })
    .await
    .map_err(AppError::internal)?;
    let Some(picked) = picked else { return Ok(None) };
    let path = picked.into_path().map_err(|e| AppError::new("source_unreadable", e.to_string()))?;
    let token = run_fs_source(app.clone(), path).await?;
    let staged = token.clone();
    let preview = run_db(app.clone(), move |c, dir| import::preview(c, dir, &staged)).await;
    if preview.is_err() {
        discard(app, token).await;
    }
    preview.map(Some)
}

/// Copies the picked file to staging; one that cannot be opened is `source_unreadable`.
#[cfg(desktop)]
async fn run_fs_source(app: AppHandle, path: std::path::PathBuf) -> AppResult<String> {
    crate::state::run_fs_with(app, move |dir| {
        let source = std::fs::File::open(&path).map_err(|e| AppError::new("source_unreadable", e.to_string()))?;
        import::stage(dir, source).map_err(AppError::from)
    })
    .await
}

/// Removes the staged copy; a failure is only logged (the startup sweep takes it after a day).
async fn discard(app: AppHandle, token: String) {
    if let Err(e) = run_fs(app, move |dir| import::discard(dir, &token)).await {
        log::warn!("import: the staged copy could not be removed: {}", e.message);
    }
}

/// Imports the file the preview named; returns the project's id. `choice`: `new`, `replace` or `copy`
/// (with the copy's name). Replacing is refused (`report_busy`) while a report is being generated, and
/// the check runs under the database lock: a report that starts later reads the new project.
#[tauri::command]
pub async fn import_project(app: AppHandle, token: String, choice: String, name: Option<String>) -> AppResult<String> {
    let choice = match (choice.as_str(), name) {
        ("new", _) => Choice::New,
        ("replace", _) => Choice::Replace,
        ("copy", Some(name)) => Choice::Copy { name },
        _ => return Err(AppError::new("validation", format!("unknown import choice {choice:?}"))),
    };
    run_db_with(app, move |c, dir| {
        if choice == Choice::Replace {
            refuse_while_any_generating()?;
        }
        import::import(c, dir, &token, &choice).map_err(AppError::from)
    })
    .await
}

/// The import was cancelled: its staged copy goes.
#[tauri::command]
pub async fn discard_project_archive(app: AppHandle, token: String) -> AppResult<()> {
    discard(app, token).await;
    Ok(())
}
