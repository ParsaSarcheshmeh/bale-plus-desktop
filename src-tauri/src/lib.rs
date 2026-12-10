mod bale_client;
mod bale_proto;
mod commands;
mod privacy;
mod storage;

use bale_client::BaleEngine;
use commands::AppState;
use privacy::PrivacyFirewall;
use std::sync::Arc;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let firewall = Arc::new(PrivacyFirewall::new());
    firewall.record_telemetry_probe("www.googletagmanager.com", "Stripped from desktop shell");
    firewall.record_telemetry_probe("sentry.hamravesh.com", "Crash reporter disabled");
    firewall.record_telemetry_probe("bale.fanoos.v1.fanoos", "Internal telemetry RPC blocked");

    let session = storage::load_session();
    let engine = Arc::new(BaleEngine::new(firewall, session));

    tauri::Builder::default()
        .manage(AppState {
            engine: engine.clone(),
        })
        .setup(move |app| {
            use tauri::Manager;
            storage::init_mobile_dirs(
                app.path().app_data_dir().ok(),
                app.path().app_cache_dir().ok(),
            );
            if let Some(win) = app.get_webview_window("main") {
                #[cfg(desktop)]
                if let Ok(icon) = tauri::image::Image::from_bytes(include_bytes!("../icons/128x128.png")) {
                    let _ = win.set_icon(icon);
                }
                commands::configure_webview_webrtc(&win);
            }
            let handle = app.handle().clone();
            let eng = engine.clone();
            tauri::async_runtime::spawn(async move {
                eng.set_app_handle(handle).await;
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_session_info,
            commands::get_privacy_snapshot,
            commands::set_privacy_options,
            commands::save_preferences,
            commands::test_telemetry_block,
            commands::start_phone_auth,
            commands::validate_otp_code,
            commands::validate_2fa_password,
            commands::connect_bot_token,
            commands::enter_preview_mode,
            commands::get_dialogs,
            commands::get_chat_history,
            commands::load_more_messages,
            commands::fetch_bale_media,
            commands::save_bale_file,
            commands::send_bale_file,
            commands::send_chat_message,
            commands::toggle_reaction,
            commands::edit_chat_message,
            commands::delete_chat_message,
            commands::toggle_chat_pin,
            commands::forward_chat_message,
            commands::set_app_pin,
            commands::verify_app_pin,
            commands::rotate_device_fingerprint,
            commands::export_privacy_report,
            commands::get_media_cache_size,
            commands::clear_media_cache,
            commands::save_theme_pref,
            commands::wipe_local_data,
            commands::start_bale_call,
            commands::join_bale_group_call,
            commands::end_bale_call,
            commands::generate_bale_meet_link,
            commands::join_bale_meet_link,
            commands::get_bale_ongoing_calls,
            commands::get_bale_call_logs,
            commands::open_bale_meet_window,
            commands::get_platform_info,
            commands::set_content_protection,
            commands::set_window_icon_png,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Bale Client");
}
