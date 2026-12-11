use crate::bale_proto::{
    decode_auth_response, decode_get_call_logs_response, decode_get_nasim_file_url,
    decode_get_ongoing_calls_response, decode_get_upload_url, decode_group_call_response,
    decode_load_dialogs_response, decode_load_groups_response, decode_load_history_response,
    decode_load_users_response, decode_start_call_response, decode_start_phone_auth,
    decode_ws_frame, encode_discard_call_req, encode_generate_call_link_req,
    encode_get_call_link_details_req, encode_get_call_logs_req, encode_get_nasim_file_url,
    encode_get_ongoing_calls_req, encode_get_upload_url,
    encode_join_group_call_req, encode_leave_group_call_req, encode_load_dialogs,
    encode_load_groups, encode_load_history, encode_load_history_at, encode_load_users,
    encode_reaction, encode_send_document_message, encode_send_text_message,
    encode_start_call_req, encode_start_group_call_req, encode_start_phone_auth,
    encode_validate_code, encode_validate_password, encode_ws_rpc_envelope, frame_grpc_web,
    unframe_grpc_web, DecodedCallInfo, DecodedEntity, WsFrameKind, BALE_CLIENT_HELLO,
    BALE_SERVER_HELLO,
};
use crate::privacy::PrivacyFirewall;
use crate::storage::{self, AppPreferences, StoredSession};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Emitter};
use tokio::sync::{oneshot, Mutex};
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, Message as WsMessage};

const BALE_GRPC_BASE: &str = "https://next-ws.bale.ai";
const BALE_WS_URL: &str = "wss://next-ws.bale.ai/ws/";
const BALE_BOT_API_BASE: &str = "https://tapi.bale.ai";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaAttachment {
    pub kind: String, // "photo" | "video" | "voice" | "audio" | "gif" | "sticker" | "document"
    pub file_id: String,
    pub access_hash: String,
    pub storage_version: Option<i32>,
    pub file_size: i32,
    pub file_name: String,
    pub mime_type: String,
    pub thumb_data_url: Option<String>,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub duration_secs: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaPayload {
    pub data_url: String,
    pub mime_type: String,
    pub byte_len: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: String,
    pub sender: String,
    pub text: String,
    pub time: String,
    pub outgoing: bool,
    pub status: String,
    pub reply_to: Option<String>,
    pub reactions: Vec<ReactionItem>,
    pub is_voice: bool,
    pub voice_duration: Option<String>,
    pub media: Option<MediaAttachment>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReactionItem {
    pub emoji: String,
    pub count: u32,
    pub me: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatDialog {
    pub id: String,
    pub title: String,
    pub category: String,
    pub avatar_initials: String,
    pub avatar_color: String,
    #[serde(default)]
    pub avatar_file_id: Option<String>,
    #[serde(default)]
    pub avatar_access_hash: Option<String>,
    #[serde(default)]
    pub avatar_storage_version: Option<i32>,
    #[serde(default)]
    pub handle: Option<String>,
    #[serde(default)]
    pub is_official: bool,
    #[serde(default)]
    pub is_bot: bool,
    pub last_message: String,
    pub last_time: String,
    pub unread: u32,
    pub pinned: bool,
    pub verified: bool,
    pub online: bool,
    pub subtitle: String,
    pub messages: Vec<ChatMessage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthStepResponse {
    pub status: String,
    pub transaction_hash: Option<String>,
    pub is_registered: Option<bool>,
    pub display_name: Option<String>,
    pub user_id: Option<i64>,
    pub message: String,
}

struct WsConnection {
    tx: tokio::sync::mpsc::UnboundedSender<Vec<u8>>,
    pending: Arc<Mutex<HashMap<u32, oneshot::Sender<Vec<u8>>>>>,
    seq: AtomicU32,
}

pub struct BaleEngine {
    pub http: reqwest::Client,
    pub firewall: Arc<PrivacyFirewall>,
    pub session: Mutex<StoredSession>,
    pub dialogs: Mutex<Vec<ChatDialog>>,
    pub peer_names: Mutex<HashMap<(i32, i32), String>>,
    pub peer_hashes: Mutex<HashMap<(i32, i32), i64>>,
    pub oldest_dates: Mutex<HashMap<String, i64>>,
    ws_conn: Arc<Mutex<Option<Arc<WsConnection>>>>,
    app_handle: Mutex<Option<AppHandle>>,
    pub bot_offset: Mutex<i64>,
}

impl BaleEngine {
    pub fn new(firewall: Arc<PrivacyFirewall>, session: StoredSession) -> Self {
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .user_agent("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/135.0.0.0 Safari/537.36")
            .build()
            .expect("Failed building HTTP client");

        firewall.set_ghost_mode(session.ghost_mode);
        firewall.set_strip_fingerprints(session.strip_fingerprints);

        Self {
            http,
            firewall,
            session: Mutex::new(session),
            dialogs: Mutex::new(Vec::new()),
            peer_names: Mutex::new(HashMap::new()),
            peer_hashes: Mutex::new(HashMap::new()),
            oldest_dates: Mutex::new(HashMap::new()),
            ws_conn: Arc::new(Mutex::new(None)),
            app_handle: Mutex::new(None),
            bot_offset: Mutex::new(0),
        }
    }

    pub async fn set_app_handle(&self, handle: AppHandle) {
        *self.app_handle.lock().await = Some(handle);
    }

    async fn grpc_web_unary(&self, service: &str, method: &str, payload: Vec<u8>) -> Result<Vec<u8>, String> {
        let rpc_path = format!("{service}/{method}");
        self.firewall.check_rpc(&rpc_path)?;
        let url_str = format!("{BALE_GRPC_BASE}/{rpc_path}");
        let url = self.firewall.check_url(&url_str)?;

        let sid = chrono::Utc::now().timestamp_millis().to_string();
        let framed = frame_grpc_web(&payload);
        let resp = self
            .http
            .post(url)
            .header("Content-Type", "application/grpc-web+proto")
            .header("Accept", "application/grpc-web+proto")
            .header("X-Grpc-Web", "1")
            .header("Origin", "https://web.bale.ai")
            .header("Referer", "https://web.bale.ai/")
            .header("app_version", "193962")
            .header("browser_type", "1")
            .header("browser_version", "135.0.0.0")
            .header("os_type", "4")
            .header("session_id", &sid)
            .header("mt_app_version", "193962")
            .header("mt_browser_type", "1")
            .header("mt_browser_version", "135.0.0.0")
            .header("mt_os_type", "4")
            .header("mt_session_id", &sid)
            .body(framed)
            .send()
            .await
            .map_err(|e| format!("Network error contacting Bale gRPC-Web: {e}"))?;

        let status = resp.status();
        let grpc_header_status = resp
            .headers()
            .get("grpc-status")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string());
        let grpc_header_msg = resp
            .headers()
            .get("grpc-message")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string());

        let bytes = resp
            .bytes()
            .await
            .map_err(|e| format!("Failed reading Bale response: {e}"))?;

        if !status.is_success() {
            return Err(format!("HTTP {status} from Bale server"));
        }

        if let Some(st) = grpc_header_status {
            if st != "0" {
                return Err(format!(
                    "Bale RPC error ({st}): {}",
                    grpc_header_msg.unwrap_or_else(|| "Request rejected".to_string())
                ));
            }
        }

        let (data, _) = unframe_grpc_web(&bytes)?;
        Ok(data)
    }

    async fn ensure_ws(&self) -> Result<Arc<WsConnection>, String> {
        {
            let guard = self.ws_conn.lock().await;
            if let Some(conn) = guard.as_ref() {
                if !conn.tx.is_closed() {
                    return Ok(conn.clone());
                }
            }
        }

        let jwt = {
            let s = self.session.lock().await;
            s.jwt_token
                .clone()
                .ok_or_else(|| "توکن نشست کاربری موجود نیست".to_string())?
        };

        let url = self.firewall.check_url(BALE_WS_URL)?;
        let mut req = url
            .as_str()
            .into_client_request()
            .map_err(|e| format!("WS request error: {e}"))?;
        let headers = req.headers_mut();
        headers.insert(
            "Cookie",
            format!("access_token={jwt}")
                .parse()
                .map_err(|_| "Invalid cookie header".to_string())?,
        );
        headers.insert(
            "Origin",
            "https://web.bale.ai"
                .parse()
                .map_err(|_| "Invalid origin header".to_string())?,
        );

        let (ws_stream, _) = tokio_tungstenite::connect_async(req)
            .await
            .map_err(|e| format!("خطا در اتصال WebSocket بله: {e}"))?;

        let (mut write, mut read) = ws_stream.split();
        write
            .send(WsMessage::Binary(BALE_CLIENT_HELLO.to_vec().into()))
            .await
            .map_err(|e| format!("WS hello send failed: {e}"))?;

        if let Some(Ok(WsMessage::Binary(ack))) = read.next().await {
            if ack.as_ref() != BALE_SERVER_HELLO {
                // Keep socket open even if server hello differs
            }
        }

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
        let pending: Arc<Mutex<HashMap<u32, oneshot::Sender<Vec<u8>>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let conn = Arc::new(WsConnection {
            tx,
            pending: pending.clone(),
            seq: AtomicU32::new(1),
        });
        let conn_weak = Arc::downgrade(&conn);
        let ws_slot = self.ws_conn.clone();
        let pending_reader = pending;
        let handle_opt = self.app_handle.lock().await.clone();

        tokio::spawn(async move {
            while let Some(frame) = rx.recv().await {
                if write.send(WsMessage::Binary(frame.into())).await.is_err() {
                    break;
                }
            }
        });

        tokio::spawn(async move {
            while let Some(msg) = read.next().await {
                if let Ok(WsMessage::Binary(bytes)) = msg {
                    match decode_ws_frame(&bytes) {
                        Some(WsFrameKind::RpcReply { seq, payload }) => {
                            let mut map = pending_reader.lock().await;
                            if let Some(waiter) = map.remove(&seq) {
                                let _ = waiter.send(payload);
                            }
                        }
                        Some(WsFrameKind::ServerPush { .. }) => {
                            if let Some(ref app) = handle_opt {
                                let _ = app.emit("bale:ws-push", true);
                            }
                        }
                        None => {}
                    }
                }
            }
            // Immediately invalidate stale connection and fail any inflight waiters.
            {
                let mut slot = ws_slot.lock().await;
                if let (Some(cur), Some(this_conn)) = (slot.as_ref(), conn_weak.upgrade()) {
                    if Arc::ptr_eq(cur, &this_conn) {
                        *slot = None;
                    }
                } else {
                    *slot = None;
                }
            }
            pending_reader.lock().await.clear();
            if let Some(ref app) = handle_opt {
                let _ = app.emit("bale:ws-disconnected", true);
            }
        });

        *self.ws_conn.lock().await = Some(conn.clone());
        Ok(conn)
    }

    async fn ws_call_once(&self, service: &str, method: &str, request: Vec<u8>) -> Result<Vec<u8>, String> {
        let conn = self.ensure_ws().await?;
        let seq = conn.seq.fetch_add(1, Ordering::Relaxed);
        let frame = encode_ws_rpc_envelope(service, method, &request, seq);
        let (tx, rx) = oneshot::channel();
        conn.pending.lock().await.insert(seq, tx);
        if conn.tx.send(frame).is_err() {
            conn.pending.lock().await.remove(&seq);
            *self.ws_conn.lock().await = None;
            return Err("کانال WebSocket بسته شد".to_string());
        }
        match tokio::time::timeout(std::time::Duration::from_secs(15), rx).await {
            Ok(Ok(bytes)) => Ok(bytes),
            Ok(Err(_)) => {
                *self.ws_conn.lock().await = None;
                Err("اتصال WebSocket بله قطع شد".to_string())
            }
            Err(_) => {
                conn.pending.lock().await.remove(&seq);
                Err(format!("پاسخ {method} از بله با تاخیر مواجه شد"))
            }
        }
    }

    async fn ws_call(&self, service: &str, method: &str, request: Vec<u8>) -> Result<Vec<u8>, String> {
        self.firewall.check_rpc(&format!("{service}/{method}"))?;
        match self.ws_call_once(service, method, request.clone()).await {
            Ok(bytes) => Ok(bytes),
            Err(_) => {
                *self.ws_conn.lock().await = None;
                self.ws_call_once(service, method, request).await
            }
        }
    }

    pub async fn start_phone_auth(&self, phone_raw: &str) -> Result<AuthStepResponse, String> {
        let normalized = normalize_ir_phone(phone_raw)?;
        let phone_i64: i64 = normalized
            .parse()
            .map_err(|_| "شماره موبایل نامعتبر است".to_string())?;

        let (device_hash_hex, strip_fp) = {
            let s = self.session.lock().await;
            (s.device_hash_hex.clone(), s.strip_fingerprints)
        };
        let device_hash = hex::decode(&device_hash_hex).unwrap_or_else(|_| vec![0x42; 32]);
        let device_title = if strip_fp {
            "Bale Privacy Client"
        } else {
            "Bale Linux Desktop"
        };

        let payload = encode_start_phone_auth(phone_i64, &device_hash, device_title);
        let resp_bytes = self
            .grpc_web_unary("bale.auth.v1.Auth", "StartPhoneAuth", payload)
            .await?;

        let parsed = decode_start_phone_auth(&resp_bytes)?;
        if parsed.transaction_hash.is_empty() {
            return Err("پاسخ کد تایید از سرور بله دریافت نشد".to_string());
        }

        Ok(AuthStepResponse {
            status: "otp_sent".to_string(),
            transaction_hash: Some(parsed.transaction_hash),
            is_registered: Some(parsed.is_registered),
            display_name: None,
            user_id: None,
            message: "کد تایید به حساب بله یا پیامک شما ارسال شد.".to_string(),
        })
    }

    pub async fn validate_code(
        &self,
        transaction_hash: &str,
        code: &str,
        phone: &str,
    ) -> Result<AuthStepResponse, String> {
        let payload = encode_validate_code(transaction_hash.trim(), code.trim());
        match self
            .grpc_web_unary("bale.auth.v1.Auth", "ValidateCode", payload)
            .await
        {
            Ok(resp_bytes) => {
                let auth = decode_auth_response(&resp_bytes)?;
                self.finalize_user_login(phone, auth.user_id, auth.display_name, auth.jwt)
                    .await
            }
            Err(err) if err.contains("PASSWORD_NEEDED") || err.contains("password") => {
                Ok(AuthStepResponse {
                    status: "needs_password".to_string(),
                    transaction_hash: Some(transaction_hash.to_string()),
                    is_registered: Some(true),
                    display_name: None,
                    user_id: None,
                    message: "تایید دو مرحله‌ای فعال است؛ لطفاً گذرواژه را وارد کنید.".to_string(),
                })
            }
            Err(err) => Err(err),
        }
    }

    pub async fn validate_password(
        &self,
        transaction_hash: &str,
        password: &str,
        phone: &str,
    ) -> Result<AuthStepResponse, String> {
        let payload = encode_validate_password(transaction_hash.trim(), password);
        let resp_bytes = self
            .grpc_web_unary("bale.auth.v1.Auth", "ValidatePassword", payload)
            .await?;
        let auth = decode_auth_response(&resp_bytes)?;
        self.finalize_user_login(phone, auth.user_id, auth.display_name, auth.jwt)
            .await
    }

    async fn finalize_user_login(
        &self,
        phone: &str,
        user_id: i64,
        display_name: String,
        jwt: String,
    ) -> Result<AuthStepResponse, String> {
        let name = if display_name.is_empty() {
            format!("کاربر بله ({})", normalize_ir_phone(phone).unwrap_or_default())
        } else {
            display_name
        };

        {
            let mut s = self.session.lock().await;
            s.mode = "user".to_string();
            s.phone = phone.to_string();
            s.user_id = Some(user_id);
            s.display_name = Some(name.clone());
            s.jwt_token = if jwt.is_empty() { None } else { Some(jwt) };
            storage::save_session(&s)?;
        }

        let _ = self.load_user_dialogs().await;

        Ok(AuthStepResponse {
            status: "authenticated".to_string(),
            transaction_hash: None,
            is_registered: Some(true),
            display_name: Some(name),
            user_id: Some(user_id),
            message: "ورود امن به بله با موفقیت انجام شد.".to_string(),
        })
    }

    pub async fn load_user_dialogs(&self) -> Result<Vec<ChatDialog>, String> {
        let now_ms = chrono::Utc::now().timestamp_millis();
        let req = encode_load_dialogs(now_ms, 80);
        let resp = self
            .ws_call("bale.messaging.v2.Messaging", "LoadDialogs", req)
            .await?;
        let decoded = decode_load_dialogs_response(&resp);

        let mut user_map: HashMap<i32, DecodedEntity> = HashMap::new();
        let mut group_map: HashMap<i32, DecodedEntity> = HashMap::new();

        {
            let mut names = self.peer_names.lock().await;
            let mut hashes = self.peer_hashes.lock().await;
            for u in decoded.users {
                if let Some(name) = u.best_display_name() {
                    names.insert((1, u.id), name);
                }
                if u.access_hash != 0 {
                    hashes.insert((1, u.id), u.access_hash);
                }
                user_map.insert(u.id, u);
            }
            for g in decoded.groups {
                if let Some(name) = g.best_display_name() {
                    names.insert((2, g.id), name);
                }
                if g.access_hash != 0 {
                    hashes.insert((2, g.id), g.access_hash);
                }
                group_map.insert(g.id, g);
            }
        }

        // Gather ALL user peers needed for dialogs & message senders that lack full entity/name data
        let missing_users: Vec<(i32, i64)> = {
            let names = self.peer_names.lock().await;
            let hashes = self.peer_hashes.lock().await;
            let mut seen: HashMap<i32, i64> = HashMap::new();

            for d in &decoded.dialogs {
                if d.peer_type == 1 && d.peer_id != 0 {
                    let known = user_map
                        .get(&d.peer_id)
                        .and_then(|u| u.best_display_name())
                        .is_some();
                    if !known || !names.contains_key(&(1, d.peer_id)) {
                        let h = if d.access_hash != 0 {
                            d.access_hash
                        } else {
                            *hashes.get(&(1, d.peer_id)).unwrap_or(&0)
                        };
                        seen.entry(d.peer_id)
                            .and_modify(|prev| {
                                if *prev == 0 && h != 0 {
                                    *prev = h;
                                }
                            })
                            .or_insert(h);
                    }
                }
                if d.sender_uid != 0 {
                    let known = user_map
                        .get(&d.sender_uid)
                        .and_then(|u| u.best_display_name())
                        .is_some();
                    if !known {
                        let h = *hashes.get(&(1, d.sender_uid)).unwrap_or(&0);
                        seen.entry(d.sender_uid).or_insert(h);
                    }
                }
            }
            for &(id, h) in &decoded.user_peers {
                if id != 0 {
                    let known = user_map
                        .get(&id)
                        .and_then(|u| u.best_display_name())
                        .is_some();
                    if !known || !names.contains_key(&(1, id)) {
                        seen.entry(id)
                            .and_modify(|prev| {
                                if *prev == 0 && h != 0 {
                                    *prev = h;
                                }
                            })
                            .or_insert(h);
                    }
                }
            }

            seen.into_iter().take(200).collect()
        };

        for chunk in missing_users.chunks(40) {
            if let Ok(ur) = self
                .ws_call("bale.users.v1.Users", "LoadUsers", encode_load_users(chunk))
                .await
            {
                let loaded = decode_load_users_response(&ur);
                let mut names = self.peer_names.lock().await;
                let mut hashes = self.peer_hashes.lock().await;
                for u in loaded {
                    if let Some(name) = u.best_display_name() {
                        names.insert((1, u.id), name);
                    }
                    if u.access_hash != 0 {
                        hashes.insert((1, u.id), u.access_hash);
                    }
                    user_map.insert(u.id, u);
                }
            }
        }

        let missing_groups: Vec<(i32, i64)> = {
            let names = self.peer_names.lock().await;
            let hashes = self.peer_hashes.lock().await;
            let mut seen: HashMap<i32, i64> = HashMap::new();

            for d in &decoded.dialogs {
                if d.peer_type == 2 && d.peer_id != 0 {
                    let known = group_map
                        .get(&d.peer_id)
                        .and_then(|g| g.best_display_name())
                        .is_some();
                    if !known || !names.contains_key(&(2, d.peer_id)) {
                        let h = if d.access_hash != 0 {
                            d.access_hash
                        } else {
                            *hashes.get(&(2, d.peer_id)).unwrap_or(&0)
                        };
                        seen.entry(d.peer_id).or_insert(h);
                    }
                }
            }
            for &(id, h) in &decoded.group_peers {
                if id != 0 {
                    let known = group_map
                        .get(&id)
                        .and_then(|g| g.best_display_name())
                        .is_some();
                    if !known || !names.contains_key(&(2, id)) {
                        seen.entry(id)
                            .and_modify(|prev| {
                                if *prev == 0 && h != 0 {
                                    *prev = h;
                                }
                            })
                            .or_insert(h);
                    }
                }
            }

            seen.into_iter().take(200).collect()
        };

        for chunk in missing_groups.chunks(40) {
            if let Ok(gr) = self
                .ws_call("bale.groups.v1.Groups", "LoadGroups", encode_load_groups(chunk))
                .await
            {
                let loaded = decode_load_groups_response(&gr);
                let mut names = self.peer_names.lock().await;
                let mut hashes = self.peer_hashes.lock().await;
                for g in loaded {
                    if let Some(name) = g.best_display_name() {
                        names.insert((2, g.id), name);
                    }
                    if g.access_hash != 0 {
                        hashes.insert((2, g.id), g.access_hash);
                    }
                    group_map.insert(g.id, g);
                }
            }
        }

        let names = self.peer_names.lock().await;
        let hashes = self.peer_hashes.lock().await;
        let (existing_msgs, existing_pinned): (HashMap<String, Vec<ChatMessage>>, HashMap<String, bool>) = {
            let prev = self.dialogs.lock().await;
            (
                prev.iter().map(|d| (d.id.clone(), d.messages.clone())).collect(),
                prev.iter().map(|d| (d.id.clone(), d.pinned)).collect(),
            )
        };

        let dialogs: Vec<ChatDialog> = decoded
            .dialogs
            .into_iter()
            .map(|d| {
                let entity = if d.peer_type == 1 {
                    user_map.get(&d.peer_id)
                } else {
                    group_map.get(&d.peer_id)
                };

                let title = entity
                    .and_then(|e| e.best_display_name())
                    .or_else(|| names.get(&(d.peer_type, d.peer_id)).cloned())
                    .or_else(|| {
                        if entity.map(|e| e.is_deleted).unwrap_or(false) {
                            Some("حساب حذف‌شده".to_string())
                        } else {
                            None
                        }
                    })
                    .unwrap_or_else(|| {
                        if d.peer_type == 1 {
                            format!("کاربر {}", d.peer_id)
                        } else {
                            format!("گروه {}", d.peer_id)
                        }
                    });

                let hash = if d.access_hash != 0 {
                    d.access_hash
                } else if let Some(eh) = entity.map(|e| e.access_hash).filter(|&h| h != 0) {
                    eh
                } else {
                    *hashes.get(&(d.peer_type, d.peer_id)).unwrap_or(&1)
                };

                let ex_peer_type = entity
                    .map(|e| e.ex_info.ex_peer_type)
                    .filter(|&t| t != 0)
                    .unwrap_or(d.ex_info.ex_peer_type);
                let peer_identity = entity
                    .map(|e| e.ex_info.peer_identity)
                    .filter(|&t| t != 0)
                    .unwrap_or(d.ex_info.peer_identity);

                let handle = entity
                    .map(|e| e.normalized_handle())
                    .filter(|h| !h.is_empty());
                let handle_lower = handle
                    .as_deref()
                    .unwrap_or("")
                    .trim_start_matches('@')
                    .to_ascii_lowercase();
                let title_lower = title.to_ascii_lowercase();

                let raw_is_bot = d.peer_type == 1
                    && (entity.map(|e| e.is_effectively_bot()).unwrap_or(false)
                        || ex_peer_type == 4);
                let is_official_bale = matches!(
                    handle_lower.as_str(),
                    "bale"
                        | "bale_news"
                        | "balenews"
                        | "balesupport"
                        | "balepay"
                        | "wallet"
                        | "security"
                        | "support"
                ) || (d.peer_type == 1
                    && (d.peer_id == 1
                        || d.peer_id == 10
                        || (peer_identity >= 1
                            && (title.contains("بله") || title_lower.contains("bale")))));
                let is_official = is_official_bale || peer_identity == 2;
                let verified = peer_identity >= 1 || is_official_bale;

                let is_channel = d.peer_type != 1
                    && (entity.map(|e| e.group_type).unwrap_or(0) == 1 || ex_peer_type == 3);
                let is_bot = raw_is_bot && !is_official_bale;

                let category = if d.peer_type == 1 {
                    if is_bot {
                        "bot"
                    } else {
                        "private"
                    }
                } else if is_channel {
                    "channel"
                } else {
                    "group"
                }
                .to_string();

                let members_label = entity
                    .and_then(|e| e.members_count)
                    .filter(|&c| c > 0)
                    .map(|c| format!("{c} عضو"));

                let subtitle = if is_official_bale {
                    match handle.as_deref() {
                        Some(h) => format!("{h} • سرویس رسمی بله"),
                        None => "حساب رسمی و اطلاع‌رسانی بله".to_string(),
                    }
                } else if is_bot {
                    match (verified, handle.as_deref()) {
                        (true, Some(h)) => format!("{h} • ربات تاییدشده"),
                        (true, None) => "ربات تاییدشده بله".to_string(),
                        (false, Some(h)) => format!("{h} • ربات بله"),
                        (false, None) => "ربات هوشمند بله".to_string(),
                    }
                } else if is_channel {
                    match (members_label.as_deref(), handle.as_deref()) {
                        (Some(m), Some(h)) => format!("{m} • {h}"),
                        (Some(m), None) => m.to_string(),
                        (None, Some(h)) => format!("{h} • کانال عمومی"),
                        (None, None) => "کانال بله".to_string(),
                    }
                } else if d.peer_type != 1 {
                    match members_label.as_deref() {
                        Some(m) => format!("{m} • گروه گفتگو"),
                        None => "گروه گفتگو".to_string(),
                    }
                } else if let Some(h) = handle.as_deref() {
                    h.to_string()
                } else {
                    "گفتگوی خصوصی".to_string()
                };

                let (avatar_file_id, avatar_access_hash, avatar_storage_version) = entity
                    .and_then(|e| e.avatar.as_ref())
                    .map(|a| {
                        (
                            Some(a.file_id.to_string()),
                            Some(a.access_hash.to_string()),
                            a.storage_version,
                        )
                    })
                    .unwrap_or((None, None, None));

                let id = format!("{}:{}:{}", d.peer_type, d.peer_id, hash);
                let cached_msgs = existing_msgs.get(&id).cloned().unwrap_or_default();
                let is_pinned = *existing_pinned.get(&id).unwrap_or(&false);

                ChatDialog {
                    id,
                    title: title.clone(),
                    category,
                    avatar_initials: dialog_initials(&title),
                    avatar_color: pick_avatar_color(d.peer_id),
                    avatar_file_id,
                    avatar_access_hash,
                    avatar_storage_version,
                    handle,
                    is_official,
                    is_bot,
                    last_message: if d.last_text.is_empty() {
                        "پیام".to_string()
                    } else {
                        d.last_text
                    },
                    last_time: format_bale_time(d.date),
                    unread: d.unread_count.max(0) as u32,
                    pinned: is_pinned,
                    verified,
                    online: false,
                    subtitle,
                    messages: cached_msgs,
                }
            })
            .collect();

        *self.dialogs.lock().await = dialogs.clone();
        Ok(dialogs)
    }

    pub async fn load_chat_history(&self, chat_id: &str) -> Result<Vec<ChatMessage>, String> {
        let mode = self.session.lock().await.mode.clone();
        if mode != "user" {
            let d = self.dialogs.lock().await;
            return Ok(d
                .iter()
                .find(|x| x.id == chat_id)
                .map(|x| x.messages.clone())
                .unwrap_or_default());
        }

        let (peer_type, peer_id, access_hash) = parse_peer_id(chat_id)?;
        let req = encode_load_history(peer_type, peer_id, access_hash, 50);
        let resp = self
            .ws_call("bale.messaging.v2.Messaging", "LoadHistory", req)
            .await?;
        let (history, users) = decode_load_history_response(&resp);

        {
            let mut names = self.peer_names.lock().await;
            let mut hashes = self.peer_hashes.lock().await;
            for u in &users {
                if let Some(name) = u.best_display_name() {
                    names.insert((1, u.id), name);
                }
                if u.access_hash != 0 {
                    hashes.insert((1, u.id), u.access_hash);
                }
            }
        }

        let my_id = self.session.lock().await.user_id.unwrap_or(0) as i32;
        let names = self.peer_names.lock().await;

        let mut ordered = history;
        if ordered.iter().any(|h| h.date > 0) {
            ordered.sort_by_key(|h| h.date);
        } else {
            ordered.reverse();
        }
        if let Some(min_dt) = ordered.iter().map(|h| h.date).filter(|&d| d > 0).min() {
            let mut od = self.oldest_dates.lock().await;
            let entry = od.entry(chat_id.to_string()).or_insert(min_dt);
            if min_dt < *entry {
                *entry = min_dt;
            }
        }

        let messages: Vec<ChatMessage> = ordered
            .into_iter()
            .map(|h| {
                let outgoing = my_id != 0 && h.sender_uid == my_id;
                let sender = if outgoing {
                    "شما".to_string()
                } else {
                    names
                        .get(&(1, h.sender_uid))
                        .cloned()
                        .unwrap_or_else(|| format!("کاربر {}", h.sender_uid))
                };

                let (is_voice, voice_duration, media) = match h.media {
                    Some(m) => {
                        let is_v = m.kind == "voice";
                        let dur = m.duration_secs.map(|s| format!("{}:{:02}", s / 60, s % 60));
                        let att = MediaAttachment {
                            kind: m.kind,
                            file_id: m.file_id.to_string(),
                            access_hash: m.access_hash.to_string(),
                            storage_version: m.storage_version,
                            file_size: m.file_size,
                            file_name: if m.file_name.is_empty() {
                                "file".to_string()
                            } else {
                                m.file_name
                            },
                            mime_type: if m.mime_type.is_empty() {
                                "application/octet-stream".to_string()
                            } else {
                                m.mime_type
                            },
                            thumb_data_url: m.thumb_data_url,
                            width: m.width,
                            height: m.height,
                            duration_secs: m.duration_secs,
                        };
                        (is_v, dur, Some(att))
                    }
                    None => (false, None, None),
                };

                ChatMessage {
                    id: h.rid.to_string(),
                    sender,
                    text: h.text,
                    time: format_bale_time(h.date),
                    outgoing,
                    status: "read".to_string(),
                    reply_to: h.reply_to,
                    reactions: h
                        .reactions
                        .into_iter()
                        .map(|r| ReactionItem {
                            emoji: r.code,
                            count: r.count,
                            me: false,
                        })
                        .collect(),
                    is_voice,
                    voice_duration,
                    media,
                }
            })
            .collect();

        let mut dialogs = self.dialogs.lock().await;
        let mut final_messages = messages.clone();
        if let Some(chat) = dialogs.iter_mut().find(|d| d.id == chat_id) {
            if !chat.messages.is_empty() {
                let newer_ids: std::collections::HashSet<String> =
                    messages.iter().map(|m| m.id.clone()).collect();
                let mut merged: Vec<ChatMessage> = chat
                    .messages
                    .iter()
                    .filter(|m| !newer_ids.contains(&m.id))
                    .cloned()
                    .collect();
                merged.extend(messages);
                final_messages = merged;
            }
            chat.messages = final_messages.clone();
            if peer_type == 1 {
                if let Some(u) = users.iter().find(|u| u.id == peer_id) {
                    if let Some(name) = u.best_display_name() {
                        chat.title = name;
                        chat.avatar_initials = dialog_initials(&chat.title);
                    }
                    if chat.avatar_file_id.is_none() {
                        if let Some(av) = &u.avatar {
                            chat.avatar_file_id = Some(av.file_id.to_string());
                            chat.avatar_access_hash = Some(av.access_hash.to_string());
                            chat.avatar_storage_version = av.storage_version;
                        }
                    }
                    if chat.handle.is_none() {
                        let h = u.normalized_handle();
                        if !h.is_empty() {
                            chat.handle = Some(h);
                        }
                    }
                    if u.is_verified_or_official() {
                        chat.verified = true;
                    }
                }
            }
        }
        Ok(final_messages)
    }

    pub async fn load_older_messages(&self, chat_id: &str) -> Result<Vec<ChatMessage>, String> {
        let mode = self.session.lock().await.mode.clone();
        if mode != "user" {
            let d = self.dialogs.lock().await;
            return Ok(d
                .iter()
                .find(|x| x.id == chat_id)
                .map(|x| x.messages.clone())
                .unwrap_or_default());
        }

        let before_date = {
            let od = self.oldest_dates.lock().await;
            od.get(chat_id).copied().unwrap_or(-1)
        };
        let query_date = if before_date > 1 { before_date - 1 } else { -1 };

        let (peer_type, peer_id, access_hash) = parse_peer_id(chat_id)?;
        let req = encode_load_history_at(peer_type, peer_id, access_hash, query_date, 50);
        let resp = self
            .ws_call("bale.messaging.v2.Messaging", "LoadHistory", req)
            .await?;
        let (history, users) = decode_load_history_response(&resp);

        {
            let mut names = self.peer_names.lock().await;
            let mut hashes = self.peer_hashes.lock().await;
            for u in &users {
                if let Some(name) = u.best_display_name() {
                    names.insert((1, u.id), name);
                }
                if u.access_hash != 0 {
                    hashes.insert((1, u.id), u.access_hash);
                }
            }
        }

        let mut ordered = history;
        if ordered.iter().any(|h| h.date > 0) {
            ordered.sort_by_key(|h| h.date);
        } else {
            ordered.reverse();
        }
        if let Some(min_dt) = ordered.iter().map(|h| h.date).filter(|&d| d > 0).min() {
            let mut od = self.oldest_dates.lock().await;
            let entry = od.entry(chat_id.to_string()).or_insert(min_dt);
            if min_dt < *entry {
                *entry = min_dt;
            }
        }

        let my_id = self.session.lock().await.user_id.unwrap_or(0) as i32;
        let names = self.peer_names.lock().await;

        let older_batch: Vec<ChatMessage> = ordered
            .into_iter()
            .map(|h| {
                let outgoing = my_id != 0 && h.sender_uid == my_id;
                let sender = if outgoing {
                    "شما".to_string()
                } else {
                    names
                        .get(&(1, h.sender_uid))
                        .cloned()
                        .unwrap_or_else(|| format!("کاربر {}", h.sender_uid))
                };
                let (is_voice, voice_duration, media) = match h.media {
                    Some(m) => {
                        let is_v = m.kind == "voice";
                        let dur = m.duration_secs.map(|s| format!("{}:{:02}", s / 60, s % 60));
                        let att = MediaAttachment {
                            kind: m.kind,
                            file_id: m.file_id.to_string(),
                            access_hash: m.access_hash.to_string(),
                            storage_version: m.storage_version,
                            file_size: m.file_size,
                            file_name: if m.file_name.is_empty() {
                                "file".to_string()
                            } else {
                                m.file_name
                            },
                            mime_type: if m.mime_type.is_empty() {
                                "application/octet-stream".to_string()
                            } else {
                                m.mime_type
                            },
                            thumb_data_url: m.thumb_data_url,
                            width: m.width,
                            height: m.height,
                            duration_secs: m.duration_secs,
                        };
                        (is_v, dur, Some(att))
                    }
                    None => (false, None, None),
                };
                ChatMessage {
                    id: h.rid.to_string(),
                    sender,
                    text: h.text,
                    time: format_bale_time(h.date),
                    outgoing,
                    status: "read".to_string(),
                    reply_to: h.reply_to,
                    reactions: h
                        .reactions
                        .into_iter()
                        .map(|r| ReactionItem {
                            emoji: r.code,
                            count: r.count,
                            me: false,
                        })
                        .collect(),
                    is_voice,
                    voice_duration,
                    media,
                }
            })
            .collect();

        let mut dialogs = self.dialogs.lock().await;
        if let Some(chat) = dialogs.iter_mut().find(|d| d.id == chat_id) {
            let older_ids: std::collections::HashSet<String> =
                older_batch.iter().map(|m| m.id.clone()).collect();
            let mut combined = older_batch;
            for m in &chat.messages {
                if !older_ids.contains(&m.id) {
                    combined.push(m.clone());
                }
            }
            chat.messages = combined.clone();
            return Ok(combined);
        }
        Ok(older_batch)
    }

    async fn download_bale_file_bytes(
        &self,
        file_id: i64,
        access_hash: i64,
        storage_version: Option<i32>,
    ) -> Result<(Vec<u8>, String), String> {
        let cache_dir = storage::media_cache_dir()?;
        let cache_path = cache_dir.join(format!("{file_id}_{access_hash}.bin"));
        if cache_path.exists() {
            if let Ok(bytes) = std::fs::read(&cache_path) {
                if !bytes.is_empty() {
                    let mime = detect_mime(&bytes);
                    return Ok((bytes, mime));
                }
            }
        }

        let req = encode_get_nasim_file_url(file_id, access_hash, storage_version);
        let resp = self
            .ws_call("ai.bale.server.Files", "GetNasimFileUrl", req)
            .await?;
        let furl = decode_get_nasim_file_url(&resp);

        let target_url = if !furl.url.is_empty() {
            furl.url.clone()
        } else if !furl.unsigned_url.is_empty() {
            furl.unsigned_url.clone()
        } else {
            return Err("نشانی دانلود فایل از سرور بله دریافت نشد".to_string());
        };

        let checked = self.firewall.check_url(&target_url)?;
        let mut req_builder = self
            .http
            .get(checked)
            .header("Origin", "https://web.bale.ai")
            .header("Referer", "https://web.bale.ai/");

        if furl.url.is_empty() {
            for (k, v) in &furl.headers {
                req_builder = req_builder.header(k.as_str(), v.as_str());
            }
        }

        let res = req_builder
            .send()
            .await
            .map_err(|e| format!("خطا در دانلود فایل از سرور بله: {e}"))?;

        if !res.status().is_success() {
            return Err(format!("خطای CDN بله: HTTP {}", res.status()));
        }

        let content_type = res
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();

        let bytes = res
            .bytes()
            .await
            .map_err(|e| format!("خطا در دریافت بایت‌های فایل: {e}"))?
            .to_vec();

        let _ = std::fs::write(&cache_path, &bytes);
        let mime = if !content_type.is_empty() && content_type != "application/octet-stream" {
            content_type
        } else {
            detect_mime(&bytes)
        };
        Ok((bytes, mime))
    }

    pub async fn fetch_media_payload(
        &self,
        file_id: i64,
        access_hash: i64,
        storage_version: Option<i32>,
        mime_hint: &str,
    ) -> Result<MediaPayload, String> {
        let (bytes, detected_mime) = self
            .download_bale_file_bytes(file_id, access_hash, storage_version)
            .await?;

        let final_mime = resolve_playable_mime(&detected_mime, mime_hint);

        let data_url = format!("data:{final_mime};base64,{}", B64.encode(&bytes));
        Ok(MediaPayload {
            data_url,
            mime_type: final_mime,
            byte_len: bytes.len(),
        })
    }

    pub async fn save_media_to_downloads(
        &self,
        file_id: i64,
        access_hash: i64,
        storage_version: Option<i32>,
        file_name: &str,
    ) -> Result<String, String> {
        let (bytes, _) = self
            .download_bale_file_bytes(file_id, access_hash, storage_version)
            .await?;
        let dl_dir = crate::storage::downloads_dir();
        std::fs::create_dir_all(&dl_dir).map_err(|e| e.to_string())?;
        let safe_name: String = file_name
            .chars()
            .map(|c| if c == '/' || c == '\\' || c == '\0' { '_' } else { c })
            .collect();
        let target_name = if safe_name.is_empty() {
            format!("bale_{file_id}.bin")
        } else {
            safe_name
        };
        let path = dl_dir.join(target_name);
        std::fs::write(&path, &bytes).map_err(|e| format!("خطا در ذخیره فایل: {e}"))?;
        Ok(path.to_string_lossy().to_string())
    }

    pub async fn upload_and_send_file(
        &self,
        chat_id: &str,
        file_name: &str,
        mime_type: &str,
        base64_data: &str,
        caption: &str,
    ) -> Result<ChatMessage, String> {
        let bytes = B64
            .decode(base64_data.trim())
            .map_err(|e| format!("داده فایل نامعتبر است: {e}"))?;
        let mode = self.session.lock().await.mode.clone();
        let rid: i64 = (rand::random::<u64>() & 0x7fff_ffff_ffff_ffff) as i64;
        let my_uid = self.session.lock().await.user_id.unwrap_or(0);

        let mut uploaded_file_id = rid;
        if mode == "user" {
            let (pt, pid, hash) = parse_peer_id(chat_id)?;
            let crc = simple_crc32(&bytes) as i64;
            let req = encode_get_upload_url(
                bytes.len() as i32,
                crc,
                my_uid,
                file_name,
                mime_type,
                pt,
                pid,
                hash,
            );
            let resp = self
                .ws_call("ai.bale.server.Files", "GetNasimFileUploadUrl", req)
                .await?;
            let up = decode_get_upload_url(&resp);
            uploaded_file_id = up.file_id;
            if !up.duplicate && !up.url.is_empty() {
                let checked = self.firewall.check_url(&up.url)?;
                let put_res = self
                    .http
                    .put(checked)
                    .header("Content-Type", mime_type)
                    .header("Origin", "https://web.bale.ai")
                    .body(bytes.clone())
                    .send()
                    .await
                    .map_err(|e| format!("خطا در آپلود فایل: {e}"))?;
                if !put_res.status().is_success() {
                    return Err(format!("آپلود ناموفق: HTTP {}", put_res.status()));
                }
            }

            let send_req = encode_send_document_message(
                pt,
                pid,
                hash,
                rid,
                uploaded_file_id,
                bytes.len() as i32,
                file_name,
                mime_type,
                caption,
            );
            self.ws_call("bale.messaging.v2.Messaging", "SendMessage", send_req)
                .await?;
        }

        let is_img = mime_type.starts_with("image/");
        let thumb = if is_img {
            Some(format!("data:{mime_type};base64,{base64_data}"))
        } else {
            None
        };

        let msg = ChatMessage {
            id: rid.to_string(),
            sender: "شما".to_string(),
            text: caption.to_string(),
            time: chrono::Local::now().format("%H:%M").to_string(),
            outgoing: true,
            status: "delivered".to_string(),
            reply_to: None,
            reactions: vec![],
            is_voice: false,
            voice_duration: None,
            media: Some(MediaAttachment {
                kind: if is_img { "photo".to_string() } else { "document".to_string() },
                file_id: uploaded_file_id.to_string(),
                access_hash: "0".to_string(),
                storage_version: None,
                file_size: bytes.len() as i32,
                file_name: file_name.to_string(),
                mime_type: mime_type.to_string(),
                thumb_data_url: thumb,
                width: None,
                height: None,
                duration_secs: None,
            }),
        };

        let mut dialogs = self.dialogs.lock().await;
        if let Some(chat) = dialogs.iter_mut().find(|d| d.id == chat_id) {
            chat.messages.push(msg.clone());
            chat.last_message = if caption.is_empty() {
                format!("📎 {file_name}")
            } else {
                caption.to_string()
            };
            chat.last_time = msg.time.clone();
        }
        Ok(msg)
    }

    pub async fn connect_bot(&self, token: &str) -> Result<AuthStepResponse, String> {
        let clean = token.trim();
        if clean.is_empty() {
            return Err("توکن ربات نمی‌تواند خالی باشد".to_string());
        }
        let url = self
            .firewall
            .check_url(&format!("{BALE_BOT_API_BASE}/bot{clean}/getMe"))?;
        let resp = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|e| format!("خطا در اتصال به API ربات بله: {e}"))?;
        let json: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| format!("پاسخ نامعتبر از سرور بله: {e}"))?;

        if !json.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
            return Err(json
                .get("description")
                .and_then(|d| d.as_str())
                .unwrap_or("توکن ربات نامعتبر است")
                .to_string());
        }

        let bot_name = json["result"]["first_name"]
            .as_str()
            .unwrap_or("Bale Bot")
            .to_string();
        let bot_id = json["result"]["id"].as_i64().unwrap_or(0);

        {
            let mut s = self.session.lock().await;
            s.mode = "bot".to_string();
            s.bot_token = Some(clean.to_string());
            s.user_id = Some(bot_id);
            s.display_name = Some(bot_name.clone());
            storage::save_session(&s)?;
        }

        self.sync_bot_updates().await?;

        Ok(AuthStepResponse {
            status: "authenticated".to_string(),
            transaction_hash: None,
            is_registered: Some(true),
            display_name: Some(bot_name),
            user_id: Some(bot_id),
            message: "ربات بله با موفقیت متصل شد.".to_string(),
        })
    }

    pub async fn sync_bot_updates(&self) -> Result<Vec<ChatDialog>, String> {
        let token = {
            let s = self.session.lock().await;
            s.bot_token.clone()
        };
        let Some(token) = token else {
            return Ok(self.dialogs.lock().await.clone());
        };

        let offset = *self.bot_offset.lock().await;
        let url = self.firewall.check_url(&format!(
            "{BALE_BOT_API_BASE}/bot{token}/getUpdates?offset={offset}&limit=50"
        ))?;

        let resp = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|e| format!("خطا در دریافت پیام‌ها: {e}"))?;
        let json: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;

        if let Some(updates) = json.get("result").and_then(|r| r.as_array()) {
            let mut dialogs = self.dialogs.lock().await;
            let mut max_update_id = offset;
            for upd in updates {
                if let Some(uid) = upd.get("update_id").and_then(|v| v.as_i64()) {
                    if uid >= max_update_id {
                        max_update_id = uid + 1;
                    }
                }
                if let Some(msg) = upd.get("message") {
                    let chat_id = msg["chat"]["id"].as_i64().unwrap_or(0).to_string();
                    let title = msg["chat"]["title"]
                        .as_str()
                        .or_else(|| msg["chat"]["first_name"].as_str())
                        .unwrap_or("گفتگوی بله")
                        .to_string();
                    let text = msg["text"]
                        .as_str()
                        .unwrap_or("[پیام رسانه‌ای]")
                        .to_string();
                    let sender = msg["from"]["first_name"]
                        .as_str()
                        .unwrap_or(&title)
                        .to_string();
                    let msg_id = msg["message_id"].as_i64().unwrap_or(0).to_string();

                    let chat_msg = ChatMessage {
                        id: msg_id,
                        sender,
                        text: text.clone(),
                        time: chrono::Local::now().format("%H:%M").to_string(),
                        outgoing: false,
                        status: "read".to_string(),
                        reply_to: None,
                        reactions: vec![],
                        is_voice: false,
                        voice_duration: None,
                        media: None,
                    };

                    if let Some(existing) = dialogs.iter_mut().find(|d| d.id == chat_id) {
                        if !existing.messages.iter().any(|m| m.id == chat_msg.id) {
                            existing.messages.push(chat_msg);
                            existing.last_message = text;
                            existing.unread += 1;
                        }
                    } else {
                        dialogs.insert(
                            0,
                            ChatDialog {
                                id: chat_id,
                                title: title.clone(),
                                category: "private".to_string(),
                                avatar_initials: dialog_initials(&title),
                                avatar_color: "#00A884".to_string(),
                                avatar_file_id: None,
                                avatar_access_hash: None,
                                avatar_storage_version: None,
                                handle: None,
                                is_official: false,
                                is_bot: false,
                                last_message: text,
                                last_time: chrono::Local::now().format("%H:%M").to_string(),
                                unread: 1,
                                pinned: false,
                                verified: false,
                                online: true,
                                subtitle: "کاربر بله".to_string(),
                                messages: vec![chat_msg],
                            },
                        );
                    }
                }
            }
            *self.bot_offset.lock().await = max_update_id;
        }

        Ok(self.dialogs.lock().await.clone())
    }

    pub async fn enter_preview_mode(&self) -> Result<Vec<ChatDialog>, String> {
        {
            let mut s = self.session.lock().await;
            s.mode = "preview".to_string();
            s.display_name = Some("پیش‌نمایش امن بله".to_string());
            storage::save_session(&s)?;
        }
        let sample = build_bale_preview_dialogs();
        let mut d = self.dialogs.lock().await;
        *d = sample.clone();
        Ok(sample)
    }

    pub async fn send_message(
        &self,
        chat_id: &str,
        text: &str,
        reply_to: Option<String>,
    ) -> Result<ChatMessage, String> {
        let mode = self.session.lock().await.mode.clone();
        let bot_token = self.session.lock().await.bot_token.clone();
        let rid: i64 = (rand::random::<u64>() & 0x7fff_ffff_ffff_ffff) as i64;

        if mode == "user" {
            let (peer_type, peer_id, access_hash) = parse_peer_id(chat_id)?;
            let req = encode_send_text_message(peer_type, peer_id, access_hash, rid, text);
            self.ws_call("bale.messaging.v2.Messaging", "SendMessage", req)
                .await?;
        } else if mode == "bot" {
            if let Some(token) = bot_token {
                let url = self
                    .firewall
                    .check_url(&format!("{BALE_BOT_API_BASE}/bot{token}/sendMessage"))?;
                let body = serde_json::json!({
                    "chat_id": chat_id,
                    "text": text,
                });
                let resp = self
                    .http
                    .post(url)
                    .json(&body)
                    .send()
                    .await
                    .map_err(|e| format!("خطا در ارسال پیام: {e}"))?;
                let j: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
                if !j.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
                    return Err(j["description"]
                        .as_str()
                        .unwrap_or("ارسال ناموفق بود")
                        .to_string());
                }
            }
        }

        let msg = ChatMessage {
            id: rid.to_string(),
            sender: "شما".to_string(),
            text: text.to_string(),
            time: chrono::Local::now().format("%H:%M").to_string(),
            outgoing: true,
            status: "delivered".to_string(),
            reply_to,
            reactions: vec![],
            is_voice: false,
            voice_duration: None,
            media: None,
        };

        let mut dialogs = self.dialogs.lock().await;
        if let Some(chat) = dialogs.iter_mut().find(|d| d.id == chat_id) {
            chat.messages.push(msg.clone());
            chat.last_message = text.to_string();
            chat.last_time = msg.time.clone();
        }
        Ok(msg)
    }

    pub async fn send_reaction(&self, chat_id: &str, message_id: &str, emoji: &str) {
        let mode = self.session.lock().await.mode.clone();
        if mode == "user" {
            if let (Ok((pt, pid, hash)), Ok(rid)) = (parse_peer_id(chat_id), message_id.parse::<i64>()) {
                let now = chrono::Utc::now().timestamp_millis();
                let req = encode_reaction(pt, pid, hash, rid, emoji, now);
                let _ = self
                    .ws_call("bale.abacus.v1.Abacus", "MessageSetReaction", req)
                    .await;
            }
        }
    }

    pub async fn save_preferences(&self, prefs: AppPreferences) -> Result<StoredSession, String> {
        let mut s = self.session.lock().await;
        s.prefs = prefs;
        storage::save_session(&s)?;
        Ok(s.clone())
    }

    fn call_payload_from_decoded(
        info: DecodedCallInfo,
        is_group: bool,
        fallback_title: String,
        peer_chat_id: String,
    ) -> CallSessionPayload {
        let link = if !info.link.trim().is_empty() {
            info.link
        } else if !info.room.trim().is_empty() {
            format!("https://meet.bale.ai/{}", info.room)
        } else {
            "https://meet.bale.ai".to_string()
        };
        let title = if !info.title.trim().is_empty() {
            info.title
        } else {
            fallback_title
        };
        CallSessionPayload {
            call_id: info.id.to_string(),
            room: info.room,
            token: info.token,
            url: info.url,
            link,
            video: info.video,
            is_group,
            title,
            peer_chat_id,
        }
    }

    pub async fn start_call(&self, chat_id: &str, video: bool) -> Result<CallSessionPayload, String> {
        let mode = self.session.lock().await.mode.clone();
        if mode != "user" {
            return Err("تماس مستقیم نیازمند ورود با حساب کاربری بله است؛ از پنجره meet.bale.ai یا ورود کاربر استفاده کنید".to_string());
        }
        let (peer_type, peer_id, access_hash) = parse_peer_id(chat_id)?;
        let title = self
            .peer_names
            .lock()
            .await
            .get(&(peer_type, peer_id))
            .cloned()
            .or_else(|| None)
            .unwrap_or_else(|| "تماس بله".to_string());
        let rid = (chrono::Utc::now().timestamp_millis() * 1000) + (rand::random::<u16>() as i64);

        if peer_type == 1 {
            let req = encode_start_call_req(peer_type, peer_id, access_hash, rid, video);
            let resp = self
                .ws_call("bale.meet.v1.Meet", "StartCall", req)
                .await?;
            let info = decode_start_call_response(&resp);
            Ok(Self::call_payload_from_decoded(info, false, title, chat_id.to_string()))
        } else {
            let req = encode_start_group_call_req(peer_type, peer_id, rid, video, 2);
            let resp = self
                .ws_call("bale.meet.v1.Meet", "StartGroupCall", req)
                .await?;
            let info = decode_group_call_response(&resp);
            Ok(Self::call_payload_from_decoded(info, true, title, chat_id.to_string()))
        }
    }

    pub async fn join_group_call(&self, call_id_str: &str) -> Result<CallSessionPayload, String> {
        let mode = self.session.lock().await.mode.clone();
        if mode != "user" {
            return Err("برای پیوستن به تماس گروهی درون‌برنامه‌ای با حساب کاربری وارد شوید".to_string());
        }
        let cid: i64 = call_id_str
            .trim()
            .parse()
            .map_err(|_| "شناسه تماس نامعتبر است".to_string())?;
        let display = self
            .session
            .lock()
            .await
            .display_name
            .clone()
            .unwrap_or_else(|| "کاربر بله".to_string());
        let req = encode_join_group_call_req(cid, &display);
        let resp = self
            .ws_call("bale.meet.v1.Meet", "JoinGroupCall", req)
            .await?;
        let info = decode_group_call_response(&resp);
        Ok(Self::call_payload_from_decoded(
            info,
            true,
            "تماس گروهی بله".to_string(),
            String::new(),
        ))
    }

    pub async fn end_call(
        &self,
        call_id_str: &str,
        duration_secs: i32,
        is_group: bool,
        end_group: bool,
    ) -> Result<(), String> {
        let mode = self.session.lock().await.mode.clone();
        if mode != "user" {
            return Ok(());
        }
        let Ok(cid) = call_id_str.trim().parse::<i64>() else {
            return Ok(());
        };
        if cid == 0 {
            return Ok(());
        }
        if is_group {
            let req = encode_leave_group_call_req(cid, end_group);
            self.ws_call("bale.meet.v1.Meet", "LeaveGroupCall", req)
                .await?;
        } else {
            let req = encode_discard_call_req(cid, duration_secs.max(0), 3);
            self.ws_call("bale.meet.v1.Meet", "DiscardCall", req)
                .await?;
        }
        Ok(())
    }

    pub async fn generate_meet_link(&self, call_id_opt: Option<String>) -> Result<CallSessionPayload, String> {
        let mode = self.session.lock().await.mode.clone();
        if mode != "user" {
            return Err("ساخت لینک اختصاصی meet.bale.ai نیازمند ورود با شماره موبایل است؛ با دکمه «باز کردن meet.bale.ai» می‌توانید مهمان شوید".to_string());
        }
        let cid = call_id_opt.and_then(|s| s.trim().parse::<i64>().ok());
        let req = encode_generate_call_link_req(true, cid);
        let resp = self
            .ws_call("bale.meet.v1.Meet", "GenerateCallLink", req)
            .await?;
        let info = decode_group_call_response(&resp);
        Ok(Self::call_payload_from_decoded(
            info,
            true,
            "جلسه ویدیویی بله (Meet)".to_string(),
            String::new(),
        ))
    }

    pub async fn resolve_and_join_meet_link(&self, link_or_slug: &str) -> Result<CallSessionPayload, String> {
        let mode = self.session.lock().await.mode.clone();
        if mode != "user" {
            return Err("ورود مستقیم درون‌برنامه‌ای نیازمند نشست کاربری است؛ لینک را در پنجره meet.bale.ai باز کنید".to_string());
        }
        let slug = link_or_slug
            .trim()
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("")
            .trim();
        if slug.is_empty() {
            return Err("لینک یا شناسه جلسه meet.bale.ai وارد نشده است".to_string());
        }
        let req = encode_get_call_link_details_req(slug);
        let resp = self
            .ws_call("bale.meet.v1.Meet", "GetCallLinkDetails", req)
            .await?;
        let details = decode_group_call_response(&resp);
        if details.id != 0 && details.token.is_empty() {
            let joined = self.join_group_call(&details.id.to_string()).await?;
            return Ok(joined);
        }
        Ok(Self::call_payload_from_decoded(
            details,
            true,
            "جلسه meet.bale.ai".to_string(),
            String::new(),
        ))
    }

    pub async fn get_ongoing_calls(&self) -> Result<Vec<CallSessionPayload>, String> {
        let mode = self.session.lock().await.mode.clone();
        if mode != "user" {
            return Ok(vec![]);
        }
        let req = encode_get_ongoing_calls_req();
        let resp = self
            .ws_call("bale.meet.v1.Meet", "GetOngoingCalls", req)
            .await?;
        let names = self.peer_names.lock().await;
        let list = decode_get_ongoing_calls_response(&resp)
            .into_iter()
            .map(|c| {
                let fallback = names
                    .get(&(c.peer_type, c.peer_id))
                    .cloned()
                    .unwrap_or_else(|| "تماس فعال".to_string());
                let chat_id = if c.peer_id != 0 {
                    format!("{}:{}", c.peer_type.max(1), c.peer_id)
                } else {
                    String::new()
                };
                Self::call_payload_from_decoded(c, true, fallback, chat_id)
            })
            .collect();
        Ok(list)
    }

    pub async fn get_call_logs(&self) -> Result<Vec<CallLogSummary>, String> {
        let mode = self.session.lock().await.mode.clone();
        if mode != "user" {
            return Ok(vec![]);
        }
        let req = encode_get_call_logs_req(1, 30);
        let resp = self
            .ws_call("bale.meet.v1.Meet", "GetCallLogs", req)
            .await?;
        let names = self.peer_names.lock().await;
        let hashes = self.peer_hashes.lock().await;
        let logs = decode_get_call_logs_response(&resp)
            .into_iter()
            .map(|l| {
                let pt = if l.peer_type == 0 { 1 } else { l.peer_type };
                let pid = if l.peer_id != 0 { l.peer_id } else { l.initiator_id };
                let title = if !l.title.trim().is_empty() {
                    l.title
                } else {
                    names
                        .get(&(pt, pid))
                        .or_else(|| names.get(&(1, pid)))
                        .cloned()
                        .unwrap_or_else(|| format!("کاربر {pid}"))
                };
                let hash = hashes.get(&(pt, pid)).copied().unwrap_or(1);
                let peer_chat_id = if pid != 0 {
                    format!("{pt}:{pid}:{hash}")
                } else {
                    String::new()
                };
                CallLogSummary {
                    call_id: l.call_id.to_string(),
                    peer_chat_id,
                    title,
                    duration: l.duration,
                    time: format_bale_time(if l.start_date > 0 { l.start_date } else { l.creation_date }),
                    is_group: l.is_group,
                    link: l.link,
                }
            })
            .collect();
        Ok(logs)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallSessionPayload {
    pub call_id: String,
    pub room: String,
    pub token: String,
    pub url: String,
    pub link: String,
    pub video: bool,
    pub is_group: bool,
    pub title: String,
    pub peer_chat_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallLogSummary {
    pub call_id: String,
    pub peer_chat_id: String,
    pub title: String,
    pub duration: i64,
    pub time: String,
    pub is_group: bool,
    pub link: String,
}

fn pick_avatar_color(id: i32) -> String {
    const COLORS: &[&str] = &[
        "#00A884", "#0284C7", "#7C3AED", "#DB2777", "#D97706", "#059669", "#4F46E5",
    ];
    COLORS[(id.unsigned_abs() as usize) % COLORS.len()].to_string()
}

fn resolve_playable_mime(detected: &str, hint: &str) -> String {
    let hint_l = hint.trim().to_ascii_lowercase();
    if detected != "application/octet-stream" {
        if detected == "video/mp4" && hint_l.starts_with("audio/") {
            return "audio/mp4".to_string();
        }
        if detected == "video/webm" && (hint_l.starts_with("audio/") || hint_l.contains("opus") || hint_l.contains("voice")) {
            return "audio/webm".to_string();
        }
        return detected.to_string();
    }
    match hint_l.as_str() {
        "audio/opus" | "opus" | "voice" | "application/ogg" => "audio/ogg".to_string(),
        "" => "application/octet-stream".to_string(),
        _ => hint.trim().to_string(),
    }
}

fn detect_mime(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        "image/jpeg".to_string()
    } else if bytes.starts_with(&[0x89, 0x50, 0x4e, 0x47]) {
        "image/png".to_string()
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        "image/webp".to_string()
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WAVE") {
        "audio/wav".to_string()
    } else if bytes.starts_with(b"GIF8") {
        "image/gif".to_string()
    } else if bytes.starts_with(b"OggS") {
        "audio/ogg".to_string()
    } else if bytes.starts_with(b"fLaC") {
        "audio/flac".to_string()
    } else if bytes.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
        "video/webm".to_string()
    } else if bytes.starts_with(b"ID3")
        || (bytes.len() >= 2 && bytes[0] == 0xff && (bytes[1] & 0xe0) == 0xe0)
    {
        "audio/mpeg".to_string()
    } else if bytes.get(4..8) == Some(b"ftyp") {
        "video/mp4".to_string()
    } else if bytes.starts_with(b"%PDF") {
        "application/pdf".to_string()
    } else {
        "application/octet-stream".to_string()
    }
}

fn simple_crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xffff_ffff;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn parse_peer_id(chat_id: &str) -> Result<(i32, i32, i64), String> {
    let mut parts = chat_id.split(':');
    let pt = parts
        .next()
        .and_then(|s| s.parse::<i32>().ok())
        .ok_or_else(|| "شناسه گفتگو نامعتبر است".to_string())?;
    let pid = parts
        .next()
        .and_then(|s| s.parse::<i32>().ok())
        .ok_or_else(|| "شناسه گفتگو نامعتبر است".to_string())?;
    let hash = parts.next().and_then(|s| s.parse::<i64>().ok()).unwrap_or(1);
    Ok((pt, pid, hash))
}

fn format_bale_time(ms: i64) -> String {
    if ms <= 0 {
        return "اکنون".to_string();
    }
    let secs = if ms > 10_000_000_000 { ms / 1000 } else { ms };
    chrono::DateTime::from_timestamp(secs, 0)
        .map(|dt| dt.with_timezone(&chrono::Local).format("%H:%M").to_string())
        .unwrap_or_else(|| "اکنون".to_string())
}

pub fn normalize_ir_phone(input: &str) -> Result<String, String> {
    let digits: String = input.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.starts_with("98") && digits.len() == 12 {
        Ok(digits)
    } else if digits.starts_with("09") && digits.len() == 11 {
        Ok(format!("98{}", &digits[1..]))
    } else if digits.starts_with('9') && digits.len() == 10 {
        Ok(format!("98{digits}"))
    } else {
        Err("شماره موبایل را به شکل 09123456789 یا 989123456789 وارد کنید".to_string())
    }
}

fn dialog_initials(title: &str) -> String {
    let words: Vec<&str> = title.split_whitespace().filter(|w| !w.is_empty()).collect();
    if words.len() >= 2 {
        let a = words[0].chars().next().unwrap_or('ب');
        let b = words[1].chars().next().unwrap_or(' ');
        format!("{a} {b}").trim().to_string()
    } else {
        title
            .chars()
            .next()
            .map(|c| c.to_string())
            .unwrap_or_else(|| "ب".to_string())
    }
}

fn build_bale_preview_dialogs() -> Vec<ChatDialog> {
    vec![
        ChatDialog {
            id: "saved".to_string(),
            title: "پیام‌های ذخیره‌شده".to_string(),
            category: "private".to_string(),
            avatar_initials: "ذ".to_string(),
            avatar_color: "#00A884".to_string(),
            avatar_file_id: None,
            avatar_access_hash: None,
            avatar_storage_version: None,
            handle: None,
            is_official: false,
            is_bot: false,
            last_message: "یادداشت امن و فایل‌های شخصی".to_string(),
            last_time: "۱۴:۲۰".to_string(),
            unread: 0,
            pinned: true,
            verified: true,
            online: true,
            subtitle: "فضای ابری شخصی".to_string(),
            messages: vec![
                ChatMessage {
                    id: "s1".to_string(),
                    sender: "شما".to_string(),
                    text: "چک‌لیست نسخه جدید دسکتاپ بله: بارگذاری مستقیم فایل‌ها و تصاویر از سرور بله، بخش تنظیمات کامل و بدون هیچ‌گونه تله‌متری.".to_string(),
                    time: "۱۴:۱۸".to_string(),
                    outgoing: true,
                    status: "read".to_string(),
                    reply_to: None,
                    reactions: vec![ReactionItem { emoji: "💚".to_string(), count: 1, me: true }],
                    is_voice: false,
                    voice_duration: None,
                    media: None,
                },
                ChatMessage {
                    id: "s2".to_string(),
                    sender: "شما".to_string(),
                    text: "گزارش معماری حریم خصوصی کلاینت".to_string(),
                    time: "۱۴:۲۰".to_string(),
                    outgoing: true,
                    status: "read".to_string(),
                    reply_to: None,
                    reactions: vec![],
                    is_voice: false,
                    voice_duration: None,
                    media: Some(MediaAttachment {
                        kind: "document".to_string(),
                        file_id: "0".to_string(),
                        access_hash: "0".to_string(),
                        storage_version: None,
                        file_size: 428_500,
                        file_name: "bale-privacy-audit.pdf".to_string(),
                        mime_type: "application/pdf".to_string(),
                        thumb_data_url: None,
                        width: None,
                        height: None,
                        duration_secs: None,
                    }),
                },
            ],
        },
        ChatDialog {
            id: "ch-bale".to_string(),
            title: "کانال رسمی بله".to_string(),
            category: "channel".to_string(),
            avatar_initials: "ب".to_string(),
            avatar_color: "#0284C7".to_string(),
            avatar_file_id: None,
            avatar_access_hash: None,
            avatar_storage_version: None,
            handle: Some("@bale_news".to_string()),
            is_official: true,
            is_bot: false,
            last_message: "به‌روزرسانی خدمات بانکی و کارت به کارت سریع".to_string(),
            last_time: "۱۳:۴۵".to_string(),
            unread: 3,
            pinned: true,
            verified: true,
            online: false,
            subtitle: "۴۲۵ هزار عضو • سرویس رسمی بله".to_string(),
            messages: vec![ChatMessage {
                id: "c1".to_string(),
                sender: "کانال رسمی بله".to_string(),
                text: "از منوی ⚙️ تنظیمات می‌توانید رنگ اصلی برنامه، پس‌زمینه گفتگو، اندازه فونت و بارگذاری خودکار رسانه‌ها را شخصی‌سازی کنید.".to_string(),
                time: "۱۳:۴۵".to_string(),
                outgoing: false,
                status: "read".to_string(),
                reply_to: None,
                reactions: vec![
                    ReactionItem { emoji: "🔥".to_string(), count: 142, me: false },
                    ReactionItem { emoji: "👏".to_string(), count: 64, me: true },
                ],
                is_voice: false,
                voice_duration: None,
                media: None,
            }],
        },
        ChatDialog {
            id: "grp-rust".to_string(),
            title: "توسعه‌دهندگان راست ایران".to_string(),
            category: "group".to_string(),
            avatar_initials: "ت ر".to_string(),
            avatar_color: "#7C3AED".to_string(),
            avatar_file_id: None,
            avatar_access_hash: None,
            avatar_storage_version: None,
            handle: None,
            is_official: false,
            is_bot: false,
            last_message: "آرش: باینری جدید با WebSocket روی لینوکس عالی اجرا شد!".to_string(),
            last_time: "۱۲:۱۰".to_string(),
            unread: 7,
            pinned: false,
            verified: false,
            online: true,
            subtitle: "۱,۲۸۰ عضو • ۴۳ آنلاین".to_string(),
            messages: vec![
                ChatMessage {
                    id: "g1".to_string(),
                    sender: "سارا".to_string(),
                    text: "تست فایروال حریم خصوصی رو زدید؟ Sentry و Firebase کاملاً بلاک میشن.".to_string(),
                    time: "۱۲:۰۴".to_string(),
                    outgoing: false,
                    status: "read".to_string(),
                    reply_to: None,
                    reactions: vec![ReactionItem { emoji: "🛡️".to_string(), count: 9, me: false }],
                    is_voice: false,
                    voice_duration: None,
                    media: None,
                },
                ChatMessage {
                    id: "g2".to_string(),
                    sender: "آرش".to_string(),
                    text: "بله! تصاویر، استیکرها و فایل‌ها مستقیم از GetNasimFileUrl کش و لود میشن.".to_string(),
                    time: "۱۲:۱۰".to_string(),
                    outgoing: false,
                    status: "read".to_string(),
                    reply_to: Some("تست فایروال حریم خصوصی رو زدید؟".to_string()),
                    reactions: vec![],
                    is_voice: true,
                    voice_duration: Some("0:24".to_string()),
                    media: None,
                },
            ],
        },
    ]
}
