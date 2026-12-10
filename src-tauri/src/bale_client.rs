use crate::bale_proto::{
    decode_auth_response, decode_load_dialogs_response, decode_load_history_response,
    decode_start_phone_auth, decode_ws_server_frame, encode_load_dialogs, encode_load_groups,
    encode_load_history, encode_load_users, encode_reaction, encode_send_text_message,
    encode_start_phone_auth, encode_validate_code, encode_validate_password,
    encode_ws_rpc_envelope, frame_grpc_web, unframe_grpc_web, ProtoField, ProtoReader,
    BALE_CLIENT_HELLO, BALE_SERVER_HELLO,
};
use crate::privacy::PrivacyFirewall;
use crate::storage::StoredSession;
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use tokio::sync::{oneshot, Mutex};
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, Message as WsMessage};

const BALE_GRPC_BASE: &str = "https://next-ws.bale.ai";
const BALE_WS_URL: &str = "wss://next-ws.bale.ai/ws/";
const BALE_BOT_API_BASE: &str = "https://tapi.bale.ai";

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
    ws_conn: Mutex<Option<Arc<WsConnection>>>,
    pub bot_offset: Mutex<i64>,
}

impl BaleEngine {
    pub fn new(firewall: Arc<PrivacyFirewall>, session: StoredSession) -> Self {
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(20))
            .user_agent("BalePrivacyDesktop/0.1")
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
            ws_conn: Mutex::new(None),
            bot_offset: Mutex::new(0),
        }
    }

    async fn grpc_web_unary(&self, service: &str, method: &str, payload: Vec<u8>) -> Result<Vec<u8>, String> {
        let rpc_path = format!("{service}/{method}");
        self.firewall.check_rpc(&rpc_path)?;
        let url_str = format!("{BALE_GRPC_BASE}/{rpc_path}");
        let url = self.firewall.check_url(&url_str)?;

        let framed = frame_grpc_web(&payload);
        let resp = self
            .http
            .post(url)
            .header("Content-Type", "application/grpc-web+proto")
            .header("Accept", "application/grpc-web+proto")
            .header("X-Grpc-Web", "1")
            .header("Origin", "https://web.bale.ai")
            .header("Referer", "https://web.bale.ai/")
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
            s.jwt_token.clone().ok_or_else(|| "توکن نشست کاربری موجود نیست".to_string())?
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
                // Keep socket open even if server hello varies
            }
        }

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
        let pending: Arc<Mutex<HashMap<u32, oneshot::Sender<Vec<u8>>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let pending_reader = pending.clone();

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
                    if let Some((seq, resp)) = decode_ws_server_frame(&bytes) {
                        let mut map = pending_reader.lock().await;
                        if let Some(waiter) = map.remove(&seq) {
                            let _ = waiter.send(resp);
                        }
                    }
                }
            }
        });

        let conn = Arc::new(WsConnection {
            tx,
            pending,
            seq: AtomicU32::new(1),
        });
        *self.ws_conn.lock().await = Some(conn.clone());
        Ok(conn)
    }

    async fn ws_call(&self, service: &str, method: &str, request: Vec<u8>) -> Result<Vec<u8>, String> {
        self.firewall.check_rpc(&format!("{service}/{method}"))?;
        let conn = self.ensure_ws().await?;
        let seq = conn.seq.fetch_add(1, Ordering::Relaxed);
        let frame = encode_ws_rpc_envelope(service, method, &request, seq);
        let (tx, rx) = oneshot::channel();
        conn.pending.lock().await.insert(seq, tx);
        conn.tx
            .send(frame)
            .map_err(|_| "کانال WebSocket بسته شد".to_string())?;
        tokio::time::timeout(std::time::Duration::from_secs(12), rx)
            .await
            .map_err(|_| format!("پاسخ {method} از بله با تاخیر مواجه شد"))?
            .map_err(|_| "پاسخ از بله دریافت نشد".to_string())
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
            crate::storage::save_session(&s)?;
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
        let req = encode_load_dialogs(now_ms, 50);
        let resp = self
            .ws_call("bale.messaging.v2.Messaging", "LoadDialogs", req)
            .await?;
        let decoded = decode_load_dialogs_response(&resp);

        {
            let mut names = self.peer_names.lock().await;
            let mut hashes = self.peer_hashes.lock().await;
            for u in &decoded.users {
                if !u.title.is_empty() {
                    names.insert((1, u.id), u.title.clone());
                }
                hashes.insert((1, u.id), u.access_hash);
            }
            for g in &decoded.groups {
                if !g.title.is_empty() {
                    names.insert((2, g.id), g.title.clone());
                }
                hashes.insert((2, g.id), g.access_hash);
            }
        }

        let missing_users: Vec<(i32, i64)> = {
            let names = self.peer_names.lock().await;
            decoded
                .user_peers
                .iter()
                .copied()
                .filter(|(id, _)| !names.contains_key(&(1, *id)))
                .take(40)
                .collect()
        };
        if !missing_users.is_empty() {
            if let Ok(ur) = self
                .ws_call("bale.users.v1.Users", "LoadUsers", encode_load_users(&missing_users))
                .await
            {
                let mut r = ProtoReader::new(&ur);
                let mut names = self.peer_names.lock().await;
                let mut hashes = self.peer_hashes.lock().await;
                while let Ok(Some((1, ProtoField::Bytes(ub)))) = r.next_field() {
                    let mut u_id = 0i32;
                    let mut u_hash = 0i64;
                    let mut u_name = String::new();
                    let mut ur2 = ProtoReader::new(ub);
                    while let Ok(Some((f, v))) = ur2.next_field() {
                        match (f, v) {
                            (1, ProtoField::Varint(id)) => u_id = id as i32,
                            (2, ProtoField::Varint(h)) => u_hash = h as i64,
                            (3, ProtoField::Bytes(b)) => u_name = String::from_utf8_lossy(b).to_string(),
                            _ => {}
                        }
                    }
                    if u_id != 0 {
                        if !u_name.is_empty() {
                            names.insert((1, u_id), u_name);
                        }
                        hashes.insert((1, u_id), u_hash);
                    }
                }
            }
        }

        let missing_groups: Vec<(i32, i64)> = {
            let names = self.peer_names.lock().await;
            decoded
                .group_peers
                .iter()
                .copied()
                .filter(|(id, _)| !names.contains_key(&(2, *id)))
                .take(40)
                .collect()
        };
        if !missing_groups.is_empty() {
            if let Ok(gr) = self
                .ws_call("bale.groups.v1.Groups", "LoadGroups", encode_load_groups(&missing_groups))
                .await
            {
                let mut r = ProtoReader::new(&gr);
                let mut names = self.peer_names.lock().await;
                let mut hashes = self.peer_hashes.lock().await;
                while let Ok(Some((1, ProtoField::Bytes(gb)))) = r.next_field() {
                    let mut g_id = 0i32;
                    let mut g_hash = 0i64;
                    let mut g_title = String::new();
                    let mut gr2 = ProtoReader::new(gb);
                    while let Ok(Some((f, v))) = gr2.next_field() {
                        match (f, v) {
                            (1, ProtoField::Varint(id)) => g_id = id as i32,
                            (2, ProtoField::Varint(h)) => g_hash = h as i64,
                            (3, ProtoField::Bytes(b)) => g_title = String::from_utf8_lossy(b).to_string(),
                            _ => {}
                        }
                    }
                    if g_id != 0 {
                        if !g_title.is_empty() {
                            names.insert((2, g_id), g_title);
                        }
                        hashes.insert((2, g_id), g_hash);
                    }
                }
            }
        }

        let names = self.peer_names.lock().await;
        let hashes = self.peer_hashes.lock().await;
        let group_types: HashMap<i32, i32> = decoded.groups.iter().map(|g| (g.id, g.group_type)).collect();
        let bot_flags: HashMap<i32, bool> = decoded.users.iter().map(|u| (u.id, u.is_bot)).collect();

        let dialogs: Vec<ChatDialog> = decoded
            .dialogs
            .into_iter()
            .map(|d| {
                let title = names
                    .get(&(d.peer_type, d.peer_id))
                    .cloned()
                    .unwrap_or_else(|| format!("گفتگو {}", d.peer_id));
                let hash = if d.access_hash != 0 {
                    d.access_hash
                } else {
                    *hashes.get(&(d.peer_type, d.peer_id)).unwrap_or(&1)
                };
                let category = if d.peer_type == 1 {
                    if *bot_flags.get(&d.peer_id).unwrap_or(&false) {
                        "bot"
                    } else {
                        "private"
                    }
                } else if *group_types.get(&d.peer_id).unwrap_or(&0) == 1 {
                    "channel"
                } else {
                    "group"
                }
                .to_string();

                ChatDialog {
                    id: format!("{}:{}:{}", d.peer_type, d.peer_id, hash),
                    title: title.clone(),
                    category,
                    avatar_initials: title.chars().take(2).collect(),
                    avatar_color: if d.peer_type == 1 { "#00B894" } else { "#0984E3" }.to_string(),
                    last_message: if d.last_text.is_empty() {
                        "پیام".to_string()
                    } else {
                        d.last_text
                    },
                    last_time: format_bale_time(d.date),
                    unread: d.unread_count.max(0) as u32,
                    pinned: false,
                    verified: false,
                    online: false,
                    subtitle: "متصل از طریق WebSocket امن بله".to_string(),
                    messages: vec![],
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
        let req = encode_load_history(peer_type, peer_id, access_hash, 40);
        let resp = self
            .ws_call("bale.messaging.v2.Messaging", "LoadHistory", req)
            .await?;
        let (history, users) = decode_load_history_response(&resp);

        {
            let mut names = self.peer_names.lock().await;
            for u in users {
                if !u.title.is_empty() {
                    names.insert((1, u.id), u.title);
                }
            }
        }

        let my_id = self.session.lock().await.user_id.unwrap_or(0) as i32;
        let names = self.peer_names.lock().await;

        let messages: Vec<ChatMessage> = history
            .into_iter()
            .rev()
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
                ChatMessage {
                    id: h.rid.to_string(),
                    sender,
                    text: h.text,
                    time: format_bale_time(h.date),
                    outgoing,
                    status: "read".to_string(),
                    reply_to: None,
                    reactions: vec![],
                    is_voice: false,
                    voice_duration: None,
                }
            })
            .collect();

        let mut dialogs = self.dialogs.lock().await;
        if let Some(chat) = dialogs.iter_mut().find(|d| d.id == chat_id) {
            chat.messages = messages.clone();
        }
        Ok(messages)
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
            crate::storage::save_session(&s)?;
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
                                avatar_initials: title.chars().take(2).collect(),
                                avatar_color: "#00B894".to_string(),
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
            crate::storage::save_session(&s)?;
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

fn build_bale_preview_dialogs() -> Vec<ChatDialog> {
    vec![
        ChatDialog {
            id: "saved".to_string(),
            title: "پیام‌های ذخیره‌شده".to_string(),
            category: "private".to_string(),
            avatar_initials: "ذ".to_string(),
            avatar_color: "#00A884".to_string(),
            last_message: "یادداشت امن و رمزنگاری‌شده شخصی".to_string(),
            last_time: "۱۴:۲۰".to_string(),
            unread: 0,
            pinned: true,
            verified: true,
            online: true,
            subtitle: "فضای ابری شخصی".to_string(),
            messages: vec![ChatMessage {
                id: "s1".to_string(),
                sender: "شما".to_string(),
                text: "چک‌لیست نسخه جدید دسکتاپ بله: اتصال مستقیم WebSocket، انیمیشن نرم و مسدودسازی کامل تله‌متری.".to_string(),
                time: "۱۴:۱۸".to_string(),
                outgoing: true,
                status: "read".to_string(),
                reply_to: None,
                reactions: vec![ReactionItem { emoji: "💚".to_string(), count: 1, me: true }],
                is_voice: false,
                voice_duration: None,
            }],
        },
        ChatDialog {
            id: "ch-bale".to_string(),
            title: "کانال رسمی بله".to_string(),
            category: "channel".to_string(),
            avatar_initials: "ب".to_string(),
            avatar_color: "#00B894".to_string(),
            last_message: "به‌روزرسانی خدمات بانکی و کارت به کارت سریع".to_string(),
            last_time: "۱۳:۴۵".to_string(),
            unread: 3,
            pinned: true,
            verified: true,
            online: false,
            subtitle: "۴۲۵ هزار عضو".to_string(),
            messages: vec![ChatMessage {
                id: "c1".to_string(),
                sender: "کانال رسمی بله".to_string(),
                text: "در این نسخه رابط کاربری با انیمیشن‌های روان و حفاظت از حریم خصوصی بازطراحی شده است. هیچ داده‌ای به سرویس‌های ردیابی ارسال نمی‌شود.".to_string(),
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
            }],
        },
        ChatDialog {
            id: "grp-rust".to_string(),
            title: "توسعه‌دهندگان راست ایران".to_string(),
            category: "group".to_string(),
            avatar_initials: "ر".to_string(),
            avatar_color: "#0984E3".to_string(),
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
                },
                ChatMessage {
                    id: "g2".to_string(),
                    sender: "آرش".to_string(),
                    text: "بله! باینری جدید با WebSocket و Protobuf روی لینوکس عالی اجرا شد و مصرف رم خیلی پایینه.".to_string(),
                    time: "۱۲:۱۰".to_string(),
                    outgoing: false,
                    status: "read".to_string(),
                    reply_to: Some("تست فایروال حریم خصوصی رو زدید؟".to_string()),
                    reactions: vec![],
                    is_voice: true,
                    voice_duration: Some("0:24".to_string()),
                },
            ],
        },
    ]
}
