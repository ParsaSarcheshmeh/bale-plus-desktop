//! Live Bale WebSocket client (`wss://next-ws.bale.ai/ws/`) for real dialogs, history & sending messages.

use crate::auth::AuthState;
use crate::bale_proto::{
    decode_load_dialogs_response, decode_load_groups_response, decode_load_history_response,
    decode_load_users_response, decode_ws_frame, encode_load_dialogs, encode_load_groups,
    encode_load_history, encode_load_users, encode_send_text_message, encode_ws_rpc_envelope,
    DecodedEntity, WsFrameKind, BALE_CLIENT_HELLO,
};
use crate::{Dialog, Message};
use chrono::{Local, TimeZone};
use std::collections::HashMap;
use tungstenite::client::IntoClientRequest;
use tungstenite::Message as WsMsg;

const BALE_WS_URL: &str = "wss://next-ws.bale.ai/ws/";

struct BaleWs {
    socket: tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<std::net::TcpStream>>,
    seq: u32,
}

impl BaleWs {
    fn connect(jwt: &str) -> Result<Self, String> {
        if jwt.trim().is_empty() {
            return Err("توکن نشست بله موجود نیست؛ لطفاً دوباره وارد شوید.".into());
        }
        let mut req = BALE_WS_URL
            .into_client_request()
            .map_err(|e| format!("خطا در ساخت درخواست WebSocket: {e}"))?;
        let hdrs = req.headers_mut();
        hdrs.insert(
            "Cookie",
            format!("access_token={}", jwt.trim())
                .parse()
                .map_err(|_| "هدر نشست نامعتبر است".to_string())?,
        );
        hdrs.insert(
            "Origin",
            "https://web.bale.ai"
                .parse()
                .map_err(|_| "هدر Origin نامعتبر است".to_string())?,
        );
        hdrs.insert(
            "User-Agent",
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/135.0.0.0 Safari/537.36"
                .parse()
                .unwrap(),
        );

        let (mut socket, _) = tungstenite::connect(req)
            .map_err(|e| format!("خطا در اتصال زنده به سرور بله: {e}"))?;

        if let tungstenite::stream::MaybeTlsStream::Plain(ref s) = socket.get_ref() {
            let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(12)));
            let _ = s.set_write_timeout(Some(std::time::Duration::from_secs(10)));
        } else if let tungstenite::stream::MaybeTlsStream::Rustls(ref s) = socket.get_ref() {
            let _ = s.get_ref().set_read_timeout(Some(std::time::Duration::from_secs(12)));
            let _ = s.get_ref().set_write_timeout(Some(std::time::Duration::from_secs(10)));
        }

        socket
            .send(WsMsg::Binary(BALE_CLIENT_HELLO.to_vec().into()))
            .map_err(|e| format!("خطا در ارسال Hello به بله: {e}"))?;
        // Read server hello ack
        let _ = socket.read();

        Ok(Self { socket, seq: 1 })
    }

    fn rpc(&mut self, service: &str, method: &str, payload: Vec<u8>) -> Result<Vec<u8>, String> {
        let seq = self.seq;
        self.seq = self.seq.wrapping_add(1).max(1);
        let frame = encode_ws_rpc_envelope(service, method, &payload, seq);
        self.socket
            .send(WsMsg::Binary(frame.into()))
            .map_err(|e| format!("خطا در ارسال درخواست {method}: {e}"))?;

        for _ in 0..40 {
            let msg = self
                .socket
                .read()
                .map_err(|e| format!("پاسخ {method} از سرور بله دریافت نشد: {e}"))?;
            if let WsMsg::Binary(bytes) = msg {
                if let Some(WsFrameKind::RpcReply {
                    seq: rseq,
                    payload: resp,
                }) = decode_ws_frame(&bytes)
                {
                    if rseq == seq {
                        return Ok(resp);
                    }
                }
            } else if let WsMsg::Close(_) = msg {
                return Err("اتصال سرور بله بسته شد.".into());
            }
        }
        Err(format!("پاسخ {method} با تاخیر مواجه شد."))
    }
}

fn format_bale_time(ts_ms: i64) -> String {
    let secs = if ts_ms > 10_000_000_000 {
        ts_ms / 1000
    } else {
        ts_ms
    };
    if secs <= 0 {
        return "اکنون".into();
    }
    Local
        .timestamp_opt(secs, 0)
        .single()
        .map(|dt| dt.format("%H:%M").to_string())
        .unwrap_or_else(|| "اکنون".into())
}

fn initials(title: &str) -> String {
    let chars: Vec<char> = title.chars().filter(|c| !c.is_whitespace()).collect();
    if chars.is_empty() {
        "ب".into()
    } else {
        chars.into_iter().take(2).collect()
    }
}

fn pick_color(id: i32) -> String {
    const COLORS: &[&str] = &[
        "#10B981", "#0EA5E9", "#6366F1", "#F59E0B", "#EC4899", "#14B8A6", "#8B5CF6", "#F97316",
    ];
    COLORS[(id.unsigned_abs() as usize) % COLORS.len()].to_string()
}

fn parse_peer_id(chat_id: &str) -> Result<(i32, i32, i64), String> {
    let parts: Vec<&str> = chat_id.split(':').collect();
    if parts.len() != 3 {
        return Err("شناسه گفتگو برای ارسال آنلاین معتبر نیست.".into());
    }
    let pt = parts[0].parse::<i32>().map_err(|_| "peer_type نامعتبر".to_string())?;
    let pid = parts[1].parse::<i32>().map_err(|_| "peer_id نامعتبر".to_string())?;
    let hash = parts[2].parse::<i64>().map_err(|_| "access_hash نامعتبر".to_string())?;
    Ok((pt, pid, hash))
}

pub fn sync_dialogs(auth: &AuthState) -> Result<Vec<Dialog>, String> {
    let jwt = auth.jwt_token.as_deref().unwrap_or("");
    let mut ws = BaleWs::connect(jwt)?;
    let now_ms = chrono::Utc::now().timestamp_millis();
    let resp = ws.rpc(
        "bale.messaging.v2.Messaging",
        "LoadDialogs",
        encode_load_dialogs(now_ms, 80),
    )?;
    let decoded = decode_load_dialogs_response(&resp);

    let mut users: HashMap<i32, DecodedEntity> = HashMap::new();
    let mut groups: HashMap<i32, DecodedEntity> = HashMap::new();
    for u in decoded.users {
        users.insert(u.id, u);
    }
    for g in decoded.groups {
        groups.insert(g.id, g);
    }

    // Fetch missing user & group entities so real names always appear
    let missing_users: Vec<(i32, i64)> = decoded
        .dialogs
        .iter()
        .filter(|d| d.peer_type == 1 && d.peer_id != 0 && !users.contains_key(&d.peer_id))
        .map(|d| (d.peer_id, d.access_hash))
        .take(40)
        .collect();
    if !missing_users.is_empty() {
        if let Ok(ur) = ws.rpc("bale.users.v1.Users", "LoadUsers", encode_load_users(&missing_users)) {
            for u in decode_load_users_response(&ur) {
                users.insert(u.id, u);
            }
        }
    }

    let missing_groups: Vec<(i32, i64)> = decoded
        .dialogs
        .iter()
        .filter(|d| d.peer_type != 1 && d.peer_id != 0 && !groups.contains_key(&d.peer_id))
        .map(|d| (d.peer_id, d.access_hash))
        .take(40)
        .collect();
    if !missing_groups.is_empty() {
        if let Ok(gr) = ws.rpc("bale.groups.v1.Groups", "LoadGroups", encode_load_groups(&missing_groups)) {
            for g in decode_load_groups_response(&gr) {
                groups.insert(g.id, g);
            }
        }
    }

    let mut out = Vec::new();
    for d in decoded.dialogs {
        let entity = if d.peer_type == 1 {
            users.get(&d.peer_id)
        } else {
            groups.get(&d.peer_id)
        };
        let title = entity
            .and_then(|e| e.best_display_name())
            .unwrap_or_else(|| {
                if d.peer_type == 1 {
                    format!("کاربر {}", d.peer_id)
                } else {
                    format!("گروه {}", d.peer_id)
                }
            });
        let hash = if d.access_hash != 0 {
            d.access_hash
        } else {
            entity.map(|e| e.access_hash).filter(|&h| h != 0).unwrap_or(1)
        };
        let handle = entity
            .map(|e| e.normalized_handle())
            .unwrap_or_default();
        let is_channel = d.peer_type != 1 && entity.map(|e| e.group_type == 1).unwrap_or(false);
        let category = if d.peer_type == 1 {
            if entity.map(|e| e.is_effectively_bot()).unwrap_or(false) {
                "bot"
            } else {
                "private"
            }
        } else if is_channel {
            "channel"
        } else {
            "group"
        };
        let subtitle = if !handle.is_empty() {
            handle.clone()
        } else if is_channel {
            "کانال بله".into()
        } else if d.peer_type != 1 {
            "گروه بله".into()
        } else {
            "گفتگوی خصوصی بله".into()
        };

        out.push(Dialog {
            id: format!("{}:{}:{}", d.peer_type, d.peer_id, hash),
            title: title.clone(),
            subtitle,
            category: category.into(),
            handle,
            avatar_initials: initials(&title),
            avatar_hex: pick_color(d.peer_id),
            last_message: if d.last_text.is_empty() {
                "پیام".into()
            } else {
                d.last_text
            },
            last_time: format_bale_time(d.date),
            unread: d.unread_count.max(0) as u32,
            pinned: false,
            favorite: false,
            muted: false,
            verified: d.ex_info.peer_identity >= 1,
            online: false,
            local_note: String::new(),
            messages: Vec::new(),
            deleted_archive: Vec::new(),
            ..Default::default()
        });
    }
    Ok(out)
}

pub fn load_history(auth: &AuthState, chat_id: &str) -> Result<Vec<Message>, String> {
    let jwt = auth.jwt_token.as_deref().unwrap_or("");
    let my_uid = auth.user_id.unwrap_or(0) as i32;
    let (peer_type, peer_id, access_hash) = parse_peer_id(chat_id)?;
    let mut ws = BaleWs::connect(jwt)?;
    let resp = ws.rpc(
        "bale.messaging.v2.Messaging",
        "LoadHistory",
        encode_load_history(peer_type, peer_id, access_hash, 50),
    )?;
    let (mut history, users) = decode_load_history_response(&resp);
    let mut names: HashMap<i32, String> = HashMap::new();
    for u in users {
        if let Some(n) = u.best_display_name() {
            names.insert(u.id, n);
        }
    }
    history.sort_by_key(|m| m.date);
    let msgs = history
        .into_iter()
        .map(|m| {
            let outgoing = my_uid != 0 && m.sender_uid == my_uid;
            let sender = if outgoing {
                "شما".to_string()
            } else {
                names
                    .get(&m.sender_uid)
                    .cloned()
                    .unwrap_or_else(|| format!("کاربر {}", m.sender_uid))
            };
            Message {
                id: format!("bale-{}", m.rid),
                sender,
                text: if m.text.is_empty() {
                    "📎 فایل / رسانه".into()
                } else {
                    m.text
                },
                time: format_bale_time(m.date),
                outgoing,
                read: true,
                reply_to: None,
                reactions: vec![],
                bookmarked: false,
                edited_previous: None,
                views: None,
                ..Default::default()
            }
        })
        .collect();
    Ok(msgs)
}

pub fn send_text(auth: &AuthState, chat_id: &str, text: &str) -> Result<(), String> {
    let jwt = auth.jwt_token.as_deref().unwrap_or("");
    let (peer_type, peer_id, access_hash) = parse_peer_id(chat_id)?;
    let mut ws = BaleWs::connect(jwt)?;
    let rid: i64 = chrono::Utc::now().timestamp_millis() * 1000 + (rand::random::<u16>() as i64);
    let _ = ws.rpc(
        "bale.messaging.v2.Messaging",
        "SendMessage",
        encode_send_text_message(peer_type, peer_id, access_hash, rid, text),
    )?;
    Ok(())
}
