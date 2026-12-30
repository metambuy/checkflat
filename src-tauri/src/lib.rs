//! Checkflat Tauri shell: thin commands over `checkflat-core` and `checkflat-report`.

mod commands;
#[cfg(test)]
mod asset_scope;
mod devlog;
mod error;
mod startup;
mod state;

use serde::Serialize;
use tauri::Manager;

use state::AppState;

#[derive(Serialize)]
struct PlatformInfo {
    os: &'static str,
    arch: &'static str,
    debug: bool,
}

#[tauri::command]
fn platform_info() -> PlatformInfo {
    PlatformInfo { os: std::env::consts::OS, arch: std::env::consts::ARCH, debug: cfg!(debug_assertions) }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AppVersionInfo {
    version: String,
    /// Android's versionCode, the CI run number (D-021); `None` on desktop.
    build: Option<String>,
}

/// The installed version for the About line (D-028): on Android the versionName and versionCode
/// from PackageManager (what is installed, not what was compiled); on desktop the package version.
#[tauri::command]
async fn app_version(app: tauri::AppHandle) -> error::AppResult<AppVersionInfo> {
    use tauri_plugin_camera_capture::CameraCaptureExt;
    let v = tauri::async_runtime::spawn_blocking(move || app.camera_capture().app_version())
        .await
        .map_err(error::AppError::internal)?
        .map_err(error::AppError::internal)?;
    Ok(AppVersionInfo { version: v.version_name, build: v.version_code.map(|c| c.to_string()) })
}

/// Back on the Projects screen while a report is being generated (Android, D-029): the app goes to
/// the background as with Home, instead of closing, which would end the process and the run.
#[tauri::command]
async fn app_to_background(app: tauri::AppHandle) -> error::AppResult<()> {
    use tauri_plugin_camera_capture::CameraCaptureExt;
    tauri::async_runtime::spawn_blocking(move || app.camera_capture().move_task_to_back())
        .await
        .map_err(error::AppError::internal)?
        .map_err(error::AppError::internal)
}

/// The command list, plus any extra commands that exist only in some builds (the Dev screen's
/// seed command is compiled out of release builds without the `dev-seed` feature, so it cannot be
/// named there).
macro_rules! handler {
    ($($extra:path),* $(,)?) => {
        tauri::generate_handler![
            platform_info,
            app_version,
            app_to_background,
            devlog::dev_log,
            commands::projects::list_projects,
            commands::projects::get_project,
            commands::projects::create_project,
            commands::projects::rename_project,
            commands::projects::update_project_address,
            commands::projects::delete_project,
            commands::projects::update_ref_settings,
            commands::projects::preview_ref_settings,
            commands::fractions::list_fractions,
            commands::fractions::add_fraction,
            commands::fractions::delete_fraction,
            commands::fractions::fraction_summary,
            commands::photos::stage_photo,
            commands::photos::discard_staged_photo,
            commands::photos::existing_staged_photos,
            commands::photos::list_photos,
            commands::photos::ensure_thumbnails,
            commands::plans::stage_plan_source,
            commands::plans::import_plan,
            commands::plans::discard_staged_plan,
            commands::plans::list_plans,
            commands::plans::rename_plan,
            commands::plans::delete_plan,
            commands::plans::get_plan,
            commands::observations::list_pins,
            commands::observations::list_observations,
            commands::observations::create_observation,
            commands::observations::update_observation,
            commands::observations::preview_ref,
            commands::observations::move_pin,
            commands::observations::delete_pin,
            commands::observations::pin_delete_effect,
            commands::observations::resolve_observation,
            commands::observations::reopen_observation,
            commands::visits::get_visit_status,
            commands::visits::start_visit,
            commands::visits::update_visit,
            commands::visits::close_visit,
            commands::visits::discard_visit,
            commands::tiles::plan_tiles_info,
            commands::tiles::write_plan_tile,
            commands::tiles::write_plan_tile_manifest,
            commands::tiles::clear_plan_tiles,
            commands::settings::get_setting,
            commands::settings::set_setting,
            commands::report::generate_report,
            commands::report::list_reports,
            commands::report::delete_report,
            commands::report::open_report,
            commands::report::share_report,
            commands::report::save_report_copy,
            commands::report::report_running,
            commands::report::report_estimate,
            commands::archive::export_project,
            commands::archive::share_export,
            commands::archive::save_export,
            commands::archive::pick_project_archive,
            commands::archive::import_project,
            commands::archive::discard_project_archive,
            $($extra),*
        ]
    };
}

/// The running window comes to the front (a second launch asked for it).
#[cfg(desktop)]
fn show_main_window(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Opens the data folder and the database (migrating it), sweeps, and manages the state.
fn start(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let data_dir = app.path().app_data_dir()?;
    std::fs::create_dir_all(&data_dir)?;
    let opened = checkflat_core::db::open(&data_dir.join("checkflat.db"))?;
    // Startup maintenance (quarantine, never delete; skipped for a fresh database).
    match checkflat_core::paths::sweep_orphans(&opened.conn, &data_dir, opened.freshly_created) {
        Ok(report) => log::info!("sweep: {report:?}"),
        Err(e) => log::warn!("sweep failed: {e}"),
    }
    app.manage(AppState::new(opened.conn, data_dir));
    purge_cache(app.handle());
    Ok(())
}

/// Startup cleaning of the app cache (D-036): share copies (reports and exported projects), and on
/// Android the photo originals, older than a day. The originals wait for the plugin's answer about the
/// captures still to be recovered, off the main thread, which the plugin needs; without an answer
/// they all stay.
fn purge_cache(app: &tauri::AppHandle) {
    let Ok(cache) = app.path().app_cache_dir() else { return };
    let now = std::time::SystemTime::now();
    checkflat_core::reports::purge_share_copies(&cache.join(checkflat_core::paths::REPORTS_DIR), now);
    #[cfg(mobile)]
    {
        use tauri_plugin_camera_capture::CameraCaptureExt;
        let app = app.clone();
        tauri::async_runtime::spawn_blocking(move || match app.camera_capture().pending_captures() {
            Ok(p) => {
                let waiting: Vec<_> = p.captures.into_iter().map(|c| c.path.into()).collect();
                let removed = checkflat_core::cache::purge_originals(&cache, &waiting, now);
                log::info!("cache: {removed} photo originals removed, {} waiting", waiting.len());
            }
            Err(e) => log::warn!("photo originals left in the cache: {e}"),
        });
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    // Desktop only, and first: a second launch (a double click while WebView2 is still starting) hands
    // over to the running window and exits before it opens the database, sweeps the files of a first
    // instance that may be saving, or starts a second report (D-029, v0.1 review).
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main_window(app)));
    let builder = builder
        .plugin(tauri_plugin_camera_capture::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .setup(|app| {
            let data_dir = app.path().app_data_dir().ok();
            // A start that cannot finish says why (and where the data is) before the app closes (D-029).
            if let Err(e) = start(app) {
                startup::fail(app, data_dir.as_deref(), e.as_ref());
            }
            Ok(())
        });
    #[cfg(any(debug_assertions, feature = "dev-seed"))]
    let builder = builder.invoke_handler(handler![commands::dev::dev_seed_observations]);
    #[cfg(not(any(debug_assertions, feature = "dev-seed")))]
    let builder = builder.invoke_handler(handler![]);
    builder.run(tauri::generate_context!()).expect("error while running tauri application");
}
