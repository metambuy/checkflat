use tauri::{command, AppHandle, Runtime};

use crate::models::*;
use crate::CameraCaptureExt;
use crate::Result;

/// Async so the blocking mobile call runs off the main thread.
#[command]
pub(crate) async fn capture<R: Runtime>(app: AppHandle<R>, form: String) -> Result<CaptureResponse> {
    app.camera_capture().capture(form)
}

#[command]
pub(crate) async fn display_name<R: Runtime>(app: AppHandle<R>, uri: String) -> Result<DisplayNameResponse> {
    Ok(DisplayNameResponse { name: app.camera_capture().display_name(uri)? })
}

#[command]
pub(crate) async fn pick_image<R: Runtime>(app: AppHandle<R>) -> Result<PickResponse> {
    app.camera_capture().pick_image()
}

#[command]
pub(crate) async fn pending_captures<R: Runtime>(app: AppHandle<R>) -> Result<PendingCaptures> {
    app.camera_capture().pending_captures()
}

#[command]
pub(crate) async fn forget_capture<R: Runtime>(app: AppHandle<R>, path: String) -> Result<()> {
    app.camera_capture().forget_capture(path)
}
