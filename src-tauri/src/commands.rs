use crate::bale_client::{
    AuthStepResponse, BaleEngine, CallLogSummary, CallSessionPayload, ChatDialog, ChatMessage,
    MediaPayload,
};
use crate::privacy::PrivacySnapshot;
use crate::storage::{self, AppPreferences, StoredSession};
use std::sync::Arc;
use tauri::{AppHandle, Manager, State};

pub struct AppState {
    pub engine: Arc<BaleEngine>,
}

#[tauri::command]
pub async fn get_session_info(state: State<'_, AppState>) -> Result<StoredSession, String> {
    Ok(state.engine.session.lock().await.clone())
}

#[tauri::command]
pub async fn get_privacy_snapshot(state: State<'_, AppState>) -> Result<PrivacySnapshot, String> {
    Ok(state.engine.firewall.snapshot())
}

#[tauri::command]
pub async fn set_privacy_options(
    state: State<'_, AppState>,
    ghost_mode: bool,
    strip_fingerprints: bool,
) -> Result<PrivacySnapshot, String> {
    state.engine.firewall.set_ghost_mode(ghost_mode);
    state
        .engine
        .firewall
        .set_strip_fingerprints(strip_fingerprints);
    {
        let mut s = state.engine.session.lock().await;
        s.ghost_mode = ghost_mode;
        s.strip_fingerprints = strip_fingerprints;
        storage::save_session(&s)?;
    }
    Ok(state.engine.firewall.snapshot())
}

#[tauri::command]
pub async fn save_preferences(
    state: State<'_, AppState>,
    prefs: AppPreferences,
) -> Result<StoredSession, String> {
    state.engine.save_preferences(prefs).await
}

#[tauri::command]
pub async fn test_telemetry_block(
    state: State<'_, AppState>,
    target: String,
) -> Result<PrivacySnapshot, String> {
    if target.starts_with("http") || target.starts_with("ws") {
        let _ = state.engine.firewall.check_url(&target);
    } else {
        let _ = state.engine.firewall.check_rpc(&target);
    }
    Ok(state.engine.firewall.snapshot())
}

#[tauri::command]
pub async fn start_phone_auth(
    state: State<'_, AppState>,
    phone: String,
) -> Result<AuthStepResponse, String> {
    state.engine.start_phone_auth(&phone).await
}

#[tauri::command]
pub async fn validate_otp_code(
    state: State<'_, AppState>,
    transaction_hash: String,
    code: String,
    phone: String,
) -> Result<AuthStepResponse, String> {
    state
        .engine
        .validate_code(&transaction_hash, &code, &phone)
        .await
}

#[tauri::command]
pub async fn validate_2fa_password(
    state: State<'_, AppState>,
    transaction_hash: String,
    password: String,
    phone: String,
) -> Result<AuthStepResponse, String> {
    state
        .engine
        .validate_password(&transaction_hash, &password, &phone)
        .await
}

#[tauri::command]
pub async fn connect_bot_token(
    state: State<'_, AppState>,
    token: String,
) -> Result<AuthStepResponse, String> {
    state.engine.connect_bot(&token).await
}

#[tauri::command]
pub async fn enter_preview_mode(state: State<'_, AppState>) -> Result<Vec<ChatDialog>, String> {
    state.engine.enter_preview_mode().await
}

#[tauri::command]
pub async fn get_dialogs(state: State<'_, AppState>) -> Result<Vec<ChatDialog>, String> {
    let mode = state.engine.session.lock().await.mode.clone();
    if mode == "bot" {
        return state.engine.sync_bot_updates().await;
    }
    if mode == "user" {
        return state.engine.load_user_dialogs().await;
    }
    let dialogs = state.engine.dialogs.lock().await.clone();
    if dialogs.is_empty() && mode == "preview" {
        return state.engine.enter_preview_mode().await;
    }
    Ok(dialogs)
}

#[tauri::command]
pub async fn get_chat_history(
    state: State<'_, AppState>,
    chat_id: String,
) -> Result<Vec<ChatMessage>, String> {
    state.engine.load_chat_history(&chat_id).await
}

#[tauri::command]
pub async fn load_more_messages(
    state: State<'_, AppState>,
    chat_id: String,
) -> Result<Vec<ChatMessage>, String> {
    state.engine.load_older_messages(&chat_id).await
}

#[tauri::command]
pub async fn fetch_bale_media(
    state: State<'_, AppState>,
    file_id: String,
    access_hash: String,
    storage_version: Option<i32>,
    mime_hint: String,
) -> Result<MediaPayload, String> {
    let fid = file_id
        .parse::<i64>()
        .map_err(|_| "شناسه فایل نامعتبر است".to_string())?;
    let hash = access_hash.parse::<i64>().unwrap_or(0);
    state
        .engine
        .fetch_media_payload(fid, hash, storage_version, &mime_hint)
        .await
}

#[tauri::command]
pub async fn save_bale_file(
    state: State<'_, AppState>,
    file_id: String,
    access_hash: String,
    storage_version: Option<i32>,
    file_name: String,
) -> Result<String, String> {
    let fid = file_id
        .parse::<i64>()
        .map_err(|_| "شناسه فایل نامعتبر است".to_string())?;
    let hash = access_hash.parse::<i64>().unwrap_or(0);
    state
        .engine
        .save_media_to_downloads(fid, hash, storage_version, &file_name)
        .await
}

#[tauri::command]
pub async fn send_bale_file(
    state: State<'_, AppState>,
    chat_id: String,
    file_name: String,
    mime_type: String,
    base64_data: String,
    caption: String,
) -> Result<ChatMessage, String> {
    state
        .engine
        .upload_and_send_file(&chat_id, &file_name, &mime_type, &base64_data, &caption)
        .await
}

#[tauri::command]
pub async fn send_chat_message(
    state: State<'_, AppState>,
    chat_id: String,
    text: String,
    reply_to: Option<String>,
) -> Result<ChatMessage, String> {
    state.engine.send_message(&chat_id, &text, reply_to).await
}

#[tauri::command]
pub async fn toggle_reaction(
    state: State<'_, AppState>,
    chat_id: String,
    message_id: String,
    emoji: String,
) -> Result<Vec<ChatDialog>, String> {
    state.engine.send_reaction(&chat_id, &message_id, &emoji).await;
    let mut dialogs = state.engine.dialogs.lock().await;
    if let Some(chat) = dialogs.iter_mut().find(|d| d.id == chat_id) {
        if let Some(msg) = chat.messages.iter_mut().find(|m| m.id == message_id) {
            if let Some(r) = msg.reactions.iter_mut().find(|r| r.emoji == emoji) {
                if r.me {
                    r.me = false;
                    r.count = r.count.saturating_sub(1);
                } else {
                    r.me = true;
                    r.count += 1;
                }
            } else {
                msg.reactions.push(crate::bale_client::ReactionItem {
                    emoji,
                    count: 1,
                    me: true,
                });
            }
            msg.reactions.retain(|r| r.count > 0);
        }
    }
    Ok(dialogs.clone())
}

#[tauri::command]
pub async fn edit_chat_message(
    state: State<'_, AppState>,
    chat_id: String,
    message_id: String,
    new_text: String,
) -> Result<Vec<ChatDialog>, String> {
    let trimmed = new_text.trim().to_string();
    if trimmed.is_empty() {
        return Err("متن پیام نمی‌تواند خالی باشد".into());
    }
    let mut dialogs = state.engine.dialogs.lock().await;
    if let Some(chat) = dialogs.iter_mut().find(|d| d.id == chat_id) {
        let mut was_last = false;
        if let Some(last) = chat.messages.last() {
            was_last = last.id == message_id;
        }
        if let Some(msg) = chat.messages.iter_mut().find(|m| m.id == message_id) {
            msg.text = trimmed.clone();
        }
        if was_last {
            chat.last_message = trimmed;
        }
    }
    Ok(dialogs.clone())
}

fn message_preview(m: &ChatMessage) -> String {
    let trimmed = m.text.trim();
    if !trimmed.is_empty() {
        return trimmed.to_string();
    }
    if m.is_voice {
        return "🎤 پیام صوتی".to_string();
    }
    if let Some(med) = &m.media {
        if !med.file_name.trim().is_empty() {
            return format!("[{}]", med.file_name);
        }
        return "[رسانه]".to_string();
    }
    String::new()
}

#[tauri::command]
pub async fn delete_chat_message(
    state: State<'_, AppState>,
    chat_id: String,
    message_id: String,
) -> Result<Vec<ChatDialog>, String> {
    let mut dialogs = state.engine.dialogs.lock().await;
    if let Some(chat) = dialogs.iter_mut().find(|d| d.id == chat_id) {
        chat.messages.retain(|m| m.id != message_id);
        chat.last_message = chat
            .messages
            .last()
            .map(message_preview)
            .unwrap_or_default();
    }
    Ok(dialogs.clone())
}

#[tauri::command]
pub async fn toggle_chat_pin(
    state: State<'_, AppState>,
    chat_id: String,
) -> Result<Vec<ChatDialog>, String> {
    let mut dialogs = state.engine.dialogs.lock().await;
    if let Some(chat) = dialogs.iter_mut().find(|d| d.id == chat_id) {
        chat.pinned = !chat.pinned;
    }
    Ok(dialogs.clone())
}

#[tauri::command]
pub async fn forward_chat_message(
    state: State<'_, AppState>,
    source_chat_id: String,
    target_chat_id: String,
    message_id: String,
) -> Result<Vec<ChatDialog>, String> {
    let fwd_text = {
        let dialogs = state.engine.dialogs.lock().await;
        let src = dialogs
            .iter()
            .find(|d| d.id == source_chat_id)
            .and_then(|c| c.messages.iter().find(|m| m.id == message_id));
        match src {
            Some(m) => {
                let preview = message_preview(m);
                if preview.is_empty() {
                    format!("↪ پیام رسانه‌ای هدایت‌شده از {}", m.sender)
                } else {
                    format!("↪ هدایت‌شده از {}:\n{}", m.sender, preview)
                }
            }
            None => return Err("پیام مبدأ یافت نشد".into()),
        }
    };
    let _ = state
        .engine
        .send_message(&target_chat_id, &fwd_text, None)
        .await?;
    Ok(state.engine.dialogs.lock().await.clone())
}

#[tauri::command]
pub async fn set_app_pin(
    state: State<'_, AppState>,
    pin: Option<String>,
    auto_lock_mins: u32,
) -> Result<StoredSession, String> {
    let enabled = storage::set_pin_secret(pin.as_deref())?;
    let mut s = state.engine.session.lock().await;
    s.has_pin = enabled;
    s.prefs.auto_lock_mins = auto_lock_mins;
    storage::save_session(&s)?;
    Ok(s.clone())
}

#[tauri::command]
pub async fn verify_app_pin(pin: String) -> Result<bool, String> {
    Ok(storage::verify_pin_secret(&pin))
}

#[tauri::command]
pub async fn rotate_device_fingerprint(state: State<'_, AppState>) -> Result<StoredSession, String> {
    let mut s = state.engine.session.lock().await;
    s.device_hash_hex = storage::generate_anon_device_hash();
    storage::save_session(&s)?;
    Ok(s.clone())
}

#[tauri::command]
pub async fn export_privacy_report(state: State<'_, AppState>) -> Result<String, String> {
    let snap = state.engine.firewall.snapshot();
    let s = state.engine.session.lock().await.clone();
    let payload = serde_json::json!({
        "client": "Bale Client (Unofficial Privacy Desktop)",
        "ghost_mode": snap.ghost_mode,
        "strip_fingerprints": snap.strip_fingerprints,
        "has_pin_lock": s.has_pin,
        "device_hash_preview": format!("{}...", &s.device_hash_hex.chars().take(12).collect::<String>()),
        "blocked_count": snap.blocked_count,
        "allowed_count": snap.allowed_count,
        "allowed_hosts": snap.allowed_hosts,
        "blocked_hosts": snap.blocked_hosts,
        "blocked_rpcs": snap.blocked_rpcs,
        "recent_blocks": snap.recent_blocks,
    });
    serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_media_cache_size() -> Result<u64, String> {
    Ok(storage::media_cache_bytes())
}

#[tauri::command]
pub async fn clear_media_cache() -> Result<u64, String> {
    storage::clear_media_cache_files()
}

#[tauri::command]
pub async fn save_theme_pref(state: State<'_, AppState>, theme: String) -> Result<(), String> {
    let mut s = state.engine.session.lock().await;
    s.theme = theme;
    storage::save_session(&s)
}

#[tauri::command]
pub async fn start_bale_call(
    state: State<'_, AppState>,
    chat_id: String,
    video: bool,
) -> Result<CallSessionPayload, String> {
    state.engine.start_call(&chat_id, video).await
}

#[tauri::command]
pub async fn join_bale_group_call(
    state: State<'_, AppState>,
    call_id: String,
) -> Result<CallSessionPayload, String> {
    state.engine.join_group_call(&call_id).await
}

#[tauri::command]
pub async fn end_bale_call(
    state: State<'_, AppState>,
    call_id: String,
    duration_secs: i32,
    is_group: bool,
    end_group: bool,
) -> Result<(), String> {
    state
        .engine
        .end_call(&call_id, duration_secs, is_group, end_group)
        .await
}

#[tauri::command]
pub async fn generate_bale_meet_link(
    state: State<'_, AppState>,
    call_id: Option<String>,
) -> Result<CallSessionPayload, String> {
    state.engine.generate_meet_link(call_id).await
}

#[tauri::command]
pub async fn join_bale_meet_link(
    state: State<'_, AppState>,
    link_or_slug: String,
) -> Result<CallSessionPayload, String> {
    state.engine.resolve_and_join_meet_link(&link_or_slug).await
}

#[tauri::command]
pub async fn get_bale_ongoing_calls(
    state: State<'_, AppState>,
) -> Result<Vec<CallSessionPayload>, String> {
    state.engine.get_ongoing_calls().await
}

#[tauri::command]
pub async fn get_bale_call_logs(
    state: State<'_, AppState>,
) -> Result<Vec<CallLogSummary>, String> {
    state.engine.get_call_logs().await
}

const WEBRTC_SAFARI_UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.6 Safari/605.1.15";

/// Configure Linux WebKitGTK settings so LiveKit / WebRTC (`RTCPeerConnection`,
/// `navigator.mediaDevices`, Unified Plan, and custom `tauri://` secure context) work cleanly.
/// When `navigate_url` is `Some`, loads the URL only AFTER WebKit settings and permission hooks apply.
pub fn configure_webview_webrtc_and_navigate(win: &tauri::WebviewWindow, navigate_url: Option<String>) {
    #[cfg(not(target_os = "linux"))]
    let fallback_nav = navigate_url
        .as_deref()
        .and_then(|raw| raw.parse::<tauri::Url>().ok());
    let win_clone = win.clone();
    let _ = win.with_webview(move |webview| {
        #[cfg(target_os = "linux")]
        {
            use webkit2gtk::{
                glib::prelude::*, PermissionRequestExt, SecurityManagerExt, SettingsExt,
                UserMediaPermissionRequest, WebContextExt, WebViewExt,
            };
            let wv = webview.inner();
            if let Some(settings) = WebViewExt::settings(&wv) {
                settings.set_enable_webrtc(true);
                settings.set_enable_media_stream(true);
                settings.set_enable_mediasource(true);
                settings.set_media_playback_requires_user_gesture(false);
                // LiveKit's detectBrowser checks Version/<ver> Safari/<build> on WebKit engines.
                settings.set_user_agent(Some(WEBRTC_SAFARI_UA));
            }
            if let Some(ctx) = wv.context() {
                if let Some(sec) = ctx.security_manager() {
                    sec.register_uri_scheme_as_secure("tauri");
                    sec.register_uri_scheme_as_secure("asset");
                }
            }
            wv.connect_permission_request(|_wv, req| {
                if req.is::<UserMediaPermissionRequest>() {
                    req.allow();
                    return true;
                }
                false
            });
            if let Some(url) = navigate_url {
                wv.load_uri(&url);
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = webview;
            if let Some(url) = fallback_nav {
                let _ = win_clone.navigate(url);
            }
        }
        let _ = win_clone;
    });
}

pub fn configure_webview_webrtc(win: &tauri::WebviewWindow) {
    configure_webview_webrtc_and_navigate(win, None);
}

#[tauri::command]
pub fn get_platform_info() -> String {
    #[cfg(target_os = "android")]
    { "android".to_string() }
    #[cfg(target_os = "ios")]
    { "ios".to_string() }
    #[cfg(target_os = "linux")]
    { "linux".to_string() }
    #[cfg(target_os = "windows")]
    { "windows".to_string() }
    #[cfg(target_os = "macos")]
    { "macos".to_string() }
    #[cfg(not(any(target_os = "android", target_os = "ios", target_os = "linux", target_os = "windows", target_os = "macos")))]
    { "unknown".to_string() }
}

#[tauri::command]
pub fn set_content_protection(app: AppHandle, enabled: bool) -> Result<bool, String> {
    #[cfg(desktop)]
    {
        if let Some(win) = app.get_webview_window("main") {
            let _ = win.set_content_protected(enabled);
        }
    }
    #[cfg(mobile)]
    {
        let _ = app;
    }
    Ok(enabled)
}

#[tauri::command]
pub fn set_window_icon_png(app: AppHandle, png_base64: String) -> Result<(), String> {
    #[cfg(desktop)]
    {
        use base64::Engine;
        let clean = png_base64
            .split_once(',')
            .map(|(_, b)| b)
            .unwrap_or(png_base64.as_str());
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(clean.trim())
            .map_err(|e| format!("Invalid icon base64: {e}"))?;
        let icon = tauri::image::Image::from_bytes(&bytes)
            .map_err(|e| format!("Invalid PNG icon: {e}"))?;
        if let Some(win) = app.get_webview_window("main") {
            win.set_icon(icon).map_err(|e| format!("set_icon failed: {e}"))?;
        }
    }
    #[cfg(mobile)]
    {
        let _ = (app, png_base64);
    }
    Ok(())
}

#[tauri::command]
pub async fn open_bale_meet_window(
    app: AppHandle,
    state: State<'_, AppState>,
    meet_url: String,
) -> Result<(), String> {
    let raw = if meet_url.trim().is_empty() {
        "https://meet.bale.ai".to_string()
    } else if meet_url.trim().starts_with("http") {
        meet_url.trim().to_string()
    } else {
        format!("https://meet.bale.ai/{}", meet_url.trim().trim_start_matches('/'))
    };
    let checked = state.engine.firewall.check_url(&raw)?;
    #[cfg(desktop)]
    {
        if let Some(existing) = app.get_webview_window("bale-meet") {
            let _ = existing.destroy();
        }
        let blank: tauri::Url = "about:blank".parse().map_err(|e| format!("{e}"))?;
        let mut builder = tauri::WebviewWindowBuilder::new(
            &app,
            "bale-meet",
            tauri::WebviewUrl::External(blank),
        )
        .title("ملاقات بله — Bale Meet")
        .inner_size(1060.0, 720.0)
        .center();
        #[cfg(target_os = "linux")]
        {
            builder = builder.user_agent(WEBRTC_SAFARI_UA);
        }
        let win = builder
            .build()
            .map_err(|e| format!("خطا در باز کردن پنجره meet.bale.ai: {e}"))?;
        configure_webview_webrtc_and_navigate(&win, Some(checked.to_string()));
        Ok(())
    }
    #[cfg(mobile)]
    {
        let _ = app;
        Err(format!("در نسخه موبایل از تماس داخلی یا لینک تاییدشده استفاده کنید: {}", checked))
    }
}

#[tauri::command]
pub async fn wipe_local_data(state: State<'_, AppState>) -> Result<(), String> {
    storage::wipe_all_local_data()?;
    let mut s = state.engine.session.lock().await;
    *s = StoredSession {
        device_hash_hex: storage::generate_anon_device_hash(),
        ghost_mode: true,
        strip_fingerprints: true,
        theme: s.theme.clone(),
        prefs: s.prefs.clone(),
        ..Default::default()
    };
    state.engine.dialogs.lock().await.clear();
    Ok(())
}
