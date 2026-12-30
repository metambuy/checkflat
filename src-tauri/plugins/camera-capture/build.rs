// Only what the page calls. `viewPdf`, `sharePdf`, `appVersion` and `moveTaskToBack` have no permission on
// purpose: they are called from Rust only, and without one the WebView cannot reach them (D-028).
const COMMANDS: &[&str] = &["capture", "pending_captures", "forget_capture", "pick_image", "display_name"];

fn main() {
    tauri_plugin::Builder::new(COMMANDS)
        .android_path("android")
        .build();
}
