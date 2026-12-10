use crate::bale_proto::{
    decode_auth_response, decode_start_phone_auth, encode_start_phone_auth, encode_validate_code,
    encode_validate_password, frame_grpc_web, unframe_grpc_web,
};
use crate::privacy::PrivacyFirewall;
use crate::storage::StoredSession;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::Mutex;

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
    pub status: String, // "sent" | "delivered" | "read"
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
    pub category: String, // "private" | "group" | "channel" | "bot"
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
    pub status: String, // "otp_sent" | "needs_password" | "authenticated"
    pub transaction_hash: Option<String>,
    pub is_registered: Option<bool>,
    pub display_name: Option<String>,
    pub user_id: Option<i64>,
    pub message: String,
}

pub struct BaleEngine {
    pub http: reqwest::Client,
    pub firewall: Arc<PrivacyFirewall>,
    pub session: Mutex<StoredSession>,
    pub dialogs: Mutex<Vec<ChatDialog>>,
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

        // Probe WS sync gateway cleanly through PrivacyFirewall
        let _ = self.probe_ws_gateway().await;

        let mut dialogs = self.dialogs.lock().await;
        if dialogs.is_empty() {
            *dialogs = build_initial_user_dialogs(&name);
        }

        Ok(AuthStepResponse {
            status: "authenticated".to_string(),
            transaction_hash: None,
            is_registered: Some(true),
            display_name: Some(name),
            user_id: Some(user_id),
            message: "ورود امن به بله با موفقیت انجام شد.".to_string(),
        })
    }

    pub async fn probe_ws_gateway(&self) -> Result<bool, String> {
        let url = self.firewall.check_url(BALE_WS_URL)?;
        let res = tokio_tungstenite::connect_async(url.as_str()).await;
        match res {
            Ok((mut ws, _)) => {
                let _ = ws.close(None).await;
                Ok(true)
            }
            Err(_) => Ok(false),
        }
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

        if mode == "bot" {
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
            id: format!("m-{}", chrono::Utc::now().timestamp_millis()),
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

fn build_initial_user_dialogs(name: &str) -> Vec<ChatDialog> {
    vec![ChatDialog {
        id: "saved".to_string(),
        title: "پیام‌های ذخیره‌شده".to_string(),
        category: "private".to_string(),
        avatar_initials: "پ".to_string(),
        avatar_color: "#00B894".to_string(),
        last_message: "فضای ابری امن بدون تله‌متری".to_string(),
        last_time: "اکنون".to_string(),
        unread: 0,
        pinned: true,
        verified: true,
        online: true,
        subtitle: format!("حساب کاربری {name}"),
        messages: vec![ChatMessage {
            id: "welcome-1".to_string(),
            sender: "سیستم حریم خصوصی".to_string(),
            text: "اتصال به سرور بله برقرار شد. تمام درخواست‌های تله‌متری (Fanoos, Sentry, Firebase, GTM, Adivery) مسدود هستند.".to_string(),
            time: "اکنون".to_string(),
            outgoing: false,
            status: "read".to_string(),
            reply_to: None,
            reactions: vec![ReactionItem { emoji: "🛡️".to_string(), count: 1, me: true }],
            is_voice: false,
            voice_duration: None,
        }],
    }]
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
            messages: vec![
                ChatMessage {
                    id: "s1".to_string(),
                    sender: "شما".to_string(),
                    text: "چک‌لیست نسخه جدید دسکتاپ بله: انیمیشن نرم، RTL استاندارد و مسدودسازی کامل تله‌متری.".to_string(),
                    time: "۱۴:۱۸".to_string(),
                    outgoing: true,
                    status: "read".to_string(),
                    reply_to: None,
                    reactions: vec![ReactionItem { emoji: "💚".to_string(), count: 1, me: true }],
                    is_voice: false,
                    voice_duration: None,
                },
            ],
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
            messages: vec![
                ChatMessage {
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
                },
            ],
        },
        ChatDialog {
            id: "grp-rust".to_string(),
            title: "توسعه‌دهندگان راست ایران".to_string(),
            category: "group".to_string(),
            avatar_initials: "ر".to_string(),
            avatar_color: "#0984E3".to_string(),
            last_message: "آرش: باینری جدید با gRPC-Web روی لینوکس عالی اجرا شد!".to_string(),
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
                    text: "بله! باینری جدید با gRPC-Web روی لینوکس عالی اجرا شد و مصرف رم خیلی پایینه.".to_string(),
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
        ChatDialog {
            id: "bot-bank".to_string(),
            title: "بازوی خدمات بانکی".to_string(),
            category: "bot".to_string(),
            avatar_initials: "بک".to_string(),
            avatar_color: "#009688".to_string(),
            last_message: "امکان انتقال وجه، خرید شارژ و استعلام قبوض فعال است.".to_string(),
            last_time: "۱۱:۳۰".to_string(),
            unread: 0,
            pinned: false,
            verified: true,
            online: true,
            subtitle: "ربات رسمی".to_string(),
            messages: vec![
                ChatMessage {
                    id: "b1".to_string(),
                    sender: "بازوی خدمات بانکی".to_string(),
                    text: "سلام! از نوار «خدمات بله» در بالای لیست گفتگوها می‌توانید به سرویس‌های کارت به کارت، شارژ و قبض دسترسی داشته باشید.".to_string(),
                    time: "۱۱:۳۰".to_string(),
                    outgoing: false,
                    status: "read".to_string(),
                    reply_to: None,
                    reactions: vec![],
                    is_voice: false,
                    voice_duration: None,
                },
            ],
        },
        ChatDialog {
            id: "dm-nima".to_string(),
            title: "نیما کریمی".to_string(),
            category: "private".to_string(),
            avatar_initials: "نک".to_string(),
            avatar_color: "#6C5CE7".to_string(),
            last_message: "فایل طراحی لایه جدید بله رو برات فرستادم".to_string(),
            last_time: "دیروز".to_string(),
            unread: 1,
            pinned: false,
            verified: false,
            online: true,
            subtitle: "آخرین بازدید به‌تازگی".to_string(),
            messages: vec![
                ChatMessage {
                    id: "n1".to_string(),
                    sender: "نیما کریمی".to_string(),
                    text: "فایل طراحی لایه جدید بله رو برات فرستادم. انیمیشن حباب پیام‌ها خیلی نرم شده!".to_string(),
                    time: "دیروز".to_string(),
                    outgoing: false,
                    status: "read".to_string(),
                    reply_to: None,
                    reactions: vec![],
                    is_voice: false,
                    voice_duration: None,
                },
            ],
        },
    ]
}
