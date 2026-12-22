fn main() {
    let app_manifest = tauri_build::AppManifest::new().commands(&[
        "get_snapshot",
        "update_config",
        "pointer_event",
        "refresh_quota",
        "refresh_logs",
        "pick_easter_egg",
        "update_hit_rects",
        "send_command",
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(app_manifest))
        .expect("failed to run tauri-build");
}
