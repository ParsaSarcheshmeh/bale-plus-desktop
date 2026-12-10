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
    // Seed telemetry shield metrics with the static script strips blocked at boot
    firewall.record_telemetry_probe("www.googletagmanager.com", "Stripped from desktop shell");
    firewall.record_telemetry_probe("sentry.hamravesh.com", "Crash reporter disabled");
    firewall.record_telemetry_probe("bale.fanoos.v1.fanoos", "Internal telemetry RPC blocked");

    let session = storage::load_session();
    let engine = Arc::new(BaleEngine::new(firewall, session));

    tauri::Builder::default()
        .manage(AppState { engine })
        .invoke_handler(tauri::generate_handler![
            commands::get_session_info,
            commands::get_privacy_snapshot,
            commands::set_privacy_options,
            commands::test_telemetry_block,
            commands::start_phone_auth,
            commands::validate_otp_code,
            commands::validate_2fa_password,
            commands::connect_bot_token,
            commands::enter_preview_mode,
            commands::get_dialogs,
            commands::get_chat_history,
            commands::send_chat_message,
            commands::toggle_reaction,
            commands::save_theme_pref,
            commands::wipe_local_data,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Bale Client");
}
