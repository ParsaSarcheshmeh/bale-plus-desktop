//! Pure-Rust Protobuf wire codec, gRPC-Web framer, and Bale WebSocket Envelope codec.
#![allow(dead_code)]

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use std::time::{SystemTime, UNIX_EPOCH};

pub const BALE_CLIENT_HELLO: [u8; 6] = [0x1A, 0x04, 0x08, 0x01, 0x10, 0x01];
pub const BALE_SERVER_HELLO: [u8; 6] = [0x2A, 0x04, 0x08, 0x01, 0x10, 0x01];

#[derive(Default)]
pub struct ProtoWriter {
    buf: Vec<u8>,
}

impl ProtoWriter {
    pub fn new() -> Self {
        Self { buf: Vec::new() }
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.buf
    }

    pub fn write_varint(&mut self, mut val: u64) {
        loop {
            let byte = (val & 0x7f) as u8;
            val >>= 7;
            if val == 0 {
                self.buf.push(byte);
                break;
            } else {
                self.buf.push(byte | 0x80);
            }
        }
    }

    pub fn write_tag(&mut self, field: u32, wire_type: u8) {
        self.write_varint(((field as u64) << 3) | (wire_type as u64));
    }

    pub fn write_int64(&mut self, field: u32, val: i64) {
        if val != 0 {
            self.write_tag(field, 0);
            self.write_varint(val as u64);
        }
    }

    pub fn write_int64_always(&mut self, field: u32, val: i64) {
        self.write_tag(field, 0);
        self.write_varint(val as u64);
    }

    pub fn write_int32(&mut self, field: u32, val: i32) {
        if val != 0 {
            self.write_tag(field, 0);
            self.write_varint(val as u64);
        }
    }

    pub fn write_uint32(&mut self, field: u32, val: u32) {
        if val != 0 {
            self.write_tag(field, 0);
            self.write_varint(val as u64);
        }
    }

    pub fn write_bool(&mut self, field: u32, val: bool) {
        if val {
            self.write_tag(field, 0);
            self.write_varint(1);
        }
    }

    pub fn write_string(&mut self, field: u32, val: &str) {
        if !val.is_empty() {
            self.write_tag(field, 2);
            self.write_varint(val.len() as u64);
            self.buf.extend_from_slice(val.as_bytes());
        }
    }

    pub fn write_bytes(&mut self, field: u32, val: &[u8]) {
        if !val.is_empty() {
            self.write_tag(field, 2);
            self.write_varint(val.len() as u64);
            self.buf.extend_from_slice(val);
        }
    }

    pub fn write_bytes_always(&mut self, field: u32, val: &[u8]) {
        self.write_tag(field, 2);
        self.write_varint(val.len() as u64);
        self.buf.extend_from_slice(val);
    }

    pub fn write_bool_value(&mut self, field: u32, val: bool) {
        let mut inner = ProtoWriter::new();
        inner.write_tag(1, 0);
        inner.write_varint(if val { 1 } else { 0 });
        self.write_bytes(field, &inner.into_bytes());
    }

    pub fn write_int32_value(&mut self, field: u32, val: i32) {
        let mut inner = ProtoWriter::new();
        inner.write_tag(1, 0);
        inner.write_varint(val as u64);
        self.write_bytes(field, &inner.into_bytes());
    }

    pub fn write_int64_value(&mut self, field: u32, val: i64) {
        let mut inner = ProtoWriter::new();
        inner.write_tag(1, 0);
        inner.write_varint(val as u64);
        self.write_bytes(field, &inner.into_bytes());
    }

    pub fn write_string_value(&mut self, field: u32, val: &str) {
        let mut inner = ProtoWriter::new();
        inner.write_string(1, val);
        self.write_bytes(field, &inner.into_bytes());
    }
}

pub struct ProtoReader<'a> {
    data: &'a [u8],
    pos: usize,
}

#[derive(Debug)]
pub enum ProtoField<'a> {
    Varint(u64),
    Fixed64(u64),
    Bytes(&'a [u8]),
    Fixed32(u32),
}

impl<'a> ProtoReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub fn read_varint(&mut self) -> Result<u64, String> {
        let mut result: u64 = 0;
        let mut shift = 0;
        while self.pos < self.data.len() {
            let b = self.data[self.pos];
            self.pos += 1;
            result |= ((b & 0x7f) as u64) << shift;
            if b & 0x80 == 0 {
                return Ok(result);
            }
            shift += 7;
            if shift >= 64 {
                return Err("Protobuf varint overflow".to_string());
            }
        }
        Err("Unexpected EOF reading varint".to_string())
    }

    pub fn next_field(&mut self) -> Result<Option<(u32, ProtoField<'a>)>, String> {
        if self.pos >= self.data.len() {
            return Ok(None);
        }
        let tag = self.read_varint()?;
        let field = (tag >> 3) as u32;
        let wire = (tag & 0x7) as u8;
        let val = match wire {
            0 => ProtoField::Varint(self.read_varint()?),
            1 => {
                if self.pos + 8 > self.data.len() {
                    return Err("EOF reading fixed64".to_string());
                }
                let v = u64::from_le_bytes(self.data[self.pos..self.pos + 8].try_into().unwrap());
                self.pos += 8;
                ProtoField::Fixed64(v)
            }
            2 => {
                let len = self.read_varint()? as usize;
                if self.pos + len > self.data.len() {
                    return Err("EOF reading length-delimited field".to_string());
                }
                let slice = &self.data[self.pos..self.pos + len];
                self.pos += len;
                ProtoField::Bytes(slice)
            }
            5 => {
                if self.pos + 4 > self.data.len() {
                    return Err("EOF reading fixed32".to_string());
                }
                let v = u32::from_le_bytes(self.data[self.pos..self.pos + 4].try_into().unwrap());
                self.pos += 4;
                ProtoField::Fixed32(v)
            }
            _ => return Err(format!("Unsupported wire type {wire}")),
        };
        Ok(Some((field, val)))
    }
}

pub fn frame_grpc_web(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(5 + payload.len());
    out.push(0x00);
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(payload);
    out
}

pub fn unframe_grpc_web(body: &[u8]) -> Result<(Vec<u8>, Option<String>), String> {
    let mut pos = 0;
    let mut data_payload = Vec::new();
    let mut grpc_message: Option<String> = None;
    let mut grpc_status: Option<String> = None;

    while pos + 5 <= body.len() {
        let flag = body[pos];
        let len = u32::from_be_bytes([body[pos + 1], body[pos + 2], body[pos + 3], body[pos + 4]])
            as usize;
        pos += 5;
        if pos + len > body.len() {
            return Err("Truncated gRPC-Web frame".to_string());
        }
        let slice = &body[pos..pos + len];
        pos += len;

        if flag == 0x00 {
            data_payload.extend_from_slice(slice);
        } else if flag & 0x80 != 0 {
            let trailers = String::from_utf8_lossy(slice);
            for line in trailers.lines() {
                if let Some((k, v)) = line.split_once(':') {
                    let kl = k.trim().to_ascii_lowercase();
                    let val = v.trim().to_string();
                    if kl == "grpc-status" {
                        grpc_status = Some(val);
                    } else if kl == "grpc-message" {
                        grpc_message = Some(val);
                    }
                }
            }
        }
    }

    if let Some(status) = grpc_status {
        if status != "0" {
            return Err(format!(
                "gRPC error (status {}): {}",
                status,
                grpc_message.unwrap_or_else(|| "Unknown error".to_string())
            ));
        }
    }

    Ok((data_payload, grpc_message))
}

pub fn encode_ws_rpc_envelope(service: &str, method: &str, request: &[u8], seq: u32) -> Vec<u8> {
    let sid = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis().to_string())
        .unwrap_or_else(|_| "1700000000000".to_string());

    let meta = [
        ("app_version", "193962"),
        ("browser_type", "1"),
        ("browser_version", "148.0.0.0"),
        ("os_type", "4"),
        ("session_id", sid.as_str()),
        ("mt_app_version", "193962"),
        ("mt_browser_type", "1"),
        ("mt_browser_version", "148.0.0.0"),
        ("mt_os_type", "4"),
        ("mt_session_id", sid.as_str()),
    ];

    let mut headers = ProtoWriter::new();
    for (k, v) in meta {
        let mut str_wrap = ProtoWriter::new();
        str_wrap.write_string(1, v);
        let mut hdr = ProtoWriter::new();
        hdr.write_string(1, k);
        hdr.write_bytes(2, &str_wrap.into_bytes());
        headers.write_bytes(1, &hdr.into_bytes());
    }

    let mut rpc = ProtoWriter::new();
    rpc.write_string(1, service);
    rpc.write_string(2, method);
    rpc.write_bytes_always(3, request);
    rpc.write_bytes(4, &headers.into_bytes());
    rpc.write_uint32(5, seq);

    let mut env = ProtoWriter::new();
    env.write_bytes(1, &rpc.into_bytes());
    env.into_bytes()
}

pub enum WsFrameKind {
    RpcReply { seq: u32, payload: Vec<u8> },
    ServerPush { raw: Vec<u8> },
}

pub fn decode_ws_frame(frame: &[u8]) -> Option<WsFrameKind> {
    let mut r = ProtoReader::new(frame);
    while let Ok(Some((field, val))) = r.next_field() {
        if field == 1 {
            if let ProtoField::Bytes(inner) = val {
                let mut ir = ProtoReader::new(inner);
                let mut seq = 0u32;
                let mut resp = Vec::new();
                while let Ok(Some((f2, v2))) = ir.next_field() {
                    match (f2, v2) {
                        (2, ProtoField::Bytes(b)) => resp = b.to_vec(),
                        (3, ProtoField::Varint(s)) => seq = s as u32,
                        _ => {}
                    }
                }
                if seq > 0 {
                    return Some(WsFrameKind::RpcReply { seq, payload: resp });
                }
            }
        }
    }
    if !frame.is_empty() && frame != BALE_SERVER_HELLO {
        Some(WsFrameKind::ServerPush { raw: frame.to_vec() })
    } else {
        None
    }
}

pub const BALE_WEB_APP_ID: i32 = 4;
pub const BALE_WEB_API_KEY: &str =
    "C28D46DC4C3A7A26564BFCC48B929086A95C93C98E789A19847BEE8627DE4E7D";

pub fn encode_start_phone_auth(phone_number: i64, device_hash: &[u8], device_title: &str) -> Vec<u8> {
    let mut w = ProtoWriter::new();
    w.write_int64(1, phone_number);
    w.write_int32(2, BALE_WEB_APP_ID);
    w.write_string(3, BALE_WEB_API_KEY);
    w.write_bytes(4, device_hash);
    w.write_string(5, device_title);
    w.write_string(7, "fa");
    w.write_int32(9, 1); // AUTHSENDCODETYPE_DEFAULT
    w.write_bytes(10, &[0x00, 0x01]); // packed options: [SUPPORT_TELEGRAM_GATEWAY(0), SIX_DIGIT_OTP(1)]
    w.into_bytes()
}

#[derive(Debug, Default)]
pub struct StartPhoneAuthResult {
    pub transaction_hash: String,
    pub is_registered: bool,
    pub sent_code_type: i32,
}

pub fn decode_start_phone_auth(bytes: &[u8]) -> Result<StartPhoneAuthResult, String> {
    let mut r = ProtoReader::new(bytes);
    let mut out = StartPhoneAuthResult::default();
    while let Some((field, val)) = r.next_field()? {
        match (field, val) {
            (1, ProtoField::Bytes(b)) => out.transaction_hash = String::from_utf8_lossy(b).to_string(),
            (2, ProtoField::Varint(v)) => out.is_registered = v != 0,
            (5, ProtoField::Varint(v)) => out.sent_code_type = v as i32,
            _ => {}
        }
    }
    Ok(out)
}

pub fn encode_validate_code(transaction_hash: &str, code: &str) -> Vec<u8> {
    let mut w = ProtoWriter::new();
    w.write_string(1, transaction_hash);
    w.write_string(2, code);
    w.write_bool_value(3, true);
    w.into_bytes()
}

pub fn encode_validate_password(transaction_hash: &str, password: &str) -> Vec<u8> {
    let mut w = ProtoWriter::new();
    w.write_string(1, transaction_hash);
    w.write_string(2, password);
    w.write_bool_value(3, true);
    w.into_bytes()
}

#[derive(Debug, Default)]
pub struct AuthSuccessResult {
    pub user_id: i64,
    pub display_name: String,
    pub jwt: String,
}

fn decode_string_value(bytes: &[u8]) -> String {
    let mut r = ProtoReader::new(bytes);
    while let Ok(Some((f, v))) = r.next_field() {
        if f == 1 {
            if let ProtoField::Bytes(b) = v {
                return String::from_utf8_lossy(b).to_string();
            }
        }
    }
    String::new()
}

fn decode_int32_value(bytes: &[u8]) -> Option<i32> {
    let mut r = ProtoReader::new(bytes);
    while let Ok(Some((f, v))) = r.next_field() {
        if f == 1 {
            if let ProtoField::Varint(n) = v {
                return Some(n as i32);
            }
        }
    }
    None
}

fn decode_int64_value(bytes: &[u8]) -> Option<i64> {
    let mut r = ProtoReader::new(bytes);
    while let Ok(Some((f, v))) = r.next_field() {
        if f == 1 {
            if let ProtoField::Varint(n) = v {
                return Some(n as i64);
            }
        }
    }
    None
}

pub fn decode_auth_response(bytes: &[u8]) -> Result<AuthSuccessResult, String> {
    let mut r = ProtoReader::new(bytes);
    let mut out = AuthSuccessResult::default();
    while let Some((field, val)) = r.next_field()? {
        match (field, val) {
            (2, ProtoField::Bytes(user_bytes)) => {
                let mut ur = ProtoReader::new(user_bytes);
                while let Ok(Some((uf, uv))) = ur.next_field() {
                    match (uf, uv) {
                        (1, ProtoField::Varint(id)) => out.user_id = id as i64,
                        (3, ProtoField::Bytes(name_b)) => {
                            out.display_name = String::from_utf8_lossy(name_b).to_string();
                        }
                        _ => {}
                    }
                }
            }
            (4, ProtoField::Bytes(jwt_bytes)) => {
                out.jwt = decode_string_value(jwt_bytes);
            }
            _ => {}
        }
    }
    Ok(out)
}

pub fn encode_peer(peer_type: i32, peer_id: i32, access_hash: i64) -> Vec<u8> {
    let mut w = ProtoWriter::new();
    w.write_int32(1, peer_type);
    w.write_int32(2, peer_id);
    w.write_int64(3, access_hash);
    w.into_bytes()
}

pub fn encode_load_dialogs(min_date: i64, limit: i32) -> Vec<u8> {
    let mut w = ProtoWriter::new();
    w.write_int64(1, min_date);
    w.write_int32(2, limit);
    w.into_bytes()
}

pub fn encode_load_history_at(
    peer_type: i32,
    peer_id: i32,
    access_hash: i64,
    before_date: i64,
    limit: i32,
) -> Vec<u8> {
    let mut w = ProtoWriter::new();
    w.write_bytes(1, &encode_peer(peer_type, peer_id, access_hash));
    w.write_int64_always(2, before_date);
    w.write_int32(4, 2);
    w.write_int32(5, limit);
    w.into_bytes()
}

pub fn encode_load_history(peer_type: i32, peer_id: i32, access_hash: i64, limit: i32) -> Vec<u8> {
    encode_load_history_at(peer_type, peer_id, access_hash, -1, limit)
}

pub fn encode_send_text_message(
    peer_type: i32,
    peer_id: i32,
    access_hash: i64,
    rid: i64,
    text: &str,
) -> Vec<u8> {
    let mut txt = ProtoWriter::new();
    txt.write_string(1, text);

    let mut msg = ProtoWriter::new();
    msg.write_bytes(15, &txt.into_bytes());

    let peer_bytes = encode_peer(peer_type, peer_id, access_hash);
    let mut w = ProtoWriter::new();
    w.write_bytes(1, &peer_bytes);
    w.write_int64(2, rid);
    w.write_bytes(3, &msg.into_bytes());
    w.write_bytes(6, &peer_bytes);
    w.into_bytes()
}

pub fn encode_load_users(peers: &[(i32, i64)]) -> Vec<u8> {
    let mut w = ProtoWriter::new();
    for &(uid, hash) in peers {
        let mut up = ProtoWriter::new();
        up.write_int32(1, uid);
        up.write_int64(2, hash);
        w.write_bytes(1, &up.into_bytes());
    }
    w.into_bytes()
}

pub fn encode_load_groups(peers: &[(i32, i64)]) -> Vec<u8> {
    let mut w = ProtoWriter::new();
    for &(gid, hash) in peers {
        let mut gp = ProtoWriter::new();
        gp.write_int32(1, gid);
        gp.write_int64(2, if hash == 0 { 1 } else { hash });
        w.write_bytes(1, &gp.into_bytes());
    }
    w.into_bytes()
}

pub fn encode_reaction(peer_type: i32, peer_id: i32, access_hash: i64, rid: i64, emoji: &str, date: i64) -> Vec<u8> {
    let mut w = ProtoWriter::new();
    w.write_bytes(1, &encode_peer(peer_type, peer_id, access_hash));
    w.write_int64(2, rid);
    w.write_string(3, emoji);
    w.write_int64(4, date);
    w.into_bytes()
}

/// Encodes `ai.bale.server.Files/GetNasimFileUrl` request.
pub fn encode_get_nasim_file_url(file_id: i64, access_hash: i64, storage_version: Option<i32>) -> Vec<u8> {
    let mut loc = ProtoWriter::new();
    loc.write_int64(1, file_id);
    loc.write_int64(2, access_hash);
    if let Some(sv) = storage_version {
        loc.write_int32_value(3, sv);
    }
    let mut req = ProtoWriter::new();
    req.write_bytes(1, &loc.into_bytes());
    req.into_bytes()
}

#[derive(Debug, Default)]
pub struct DecodedFileUrl {
    pub url: String,
    pub unsigned_url: String,
    pub headers: Vec<(String, String)>,
}

pub fn decode_get_nasim_file_url(bytes: &[u8]) -> DecodedFileUrl {
    let mut out = DecodedFileUrl::default();
    let mut r = ProtoReader::new(bytes);
    while let Ok(Some((1, ProtoField::Bytes(furl)))) = r.next_field() {
        let mut fr = ProtoReader::new(furl);
        while let Ok(Some((f, v))) = fr.next_field() {
            match (f, v) {
                (2, ProtoField::Bytes(b)) => out.url = String::from_utf8_lossy(b).to_string(),
                (5, ProtoField::Bytes(b)) => out.unsigned_url = decode_string_value(b),
                (6, ProtoField::Bytes(hb)) => {
                    let mut hr = ProtoReader::new(hb);
                    let (mut k, mut val) = (String::new(), String::new());
                    while let Ok(Some((hf, hv))) = hr.next_field() {
                        match (hf, hv) {
                            (1, ProtoField::Bytes(b)) => k = String::from_utf8_lossy(b).to_string(),
                            (2, ProtoField::Bytes(b)) => val = String::from_utf8_lossy(b).to_string(),
                            _ => {}
                        }
                    }
                    if !k.is_empty() {
                        out.headers.push((k, val));
                    }
                }
                _ => {}
            }
        }
    }
    out
}

/// Encodes `ai.bale.server.Files/GetNasimFileUploadUrl` request.
pub fn encode_get_upload_url(
    size: i32,
    crc: i64,
    uid: i64,
    name: &str,
    mime_type: &str,
    peer_type: i32,
    peer_id: i32,
    access_hash: i64,
) -> Vec<u8> {
    let mut ex_peer = ProtoWriter::new();
    ex_peer.write_int32(1, peer_type);
    ex_peer.write_int32(2, peer_id);
    ex_peer.write_int64(3, access_hash);

    let mut req = ProtoWriter::new();
    req.write_int32(1, size);
    req.write_int64(2, crc);
    req.write_int64(3, uid);
    req.write_string(4, name);
    req.write_string(5, mime_type);
    req.write_bytes(6, &ex_peer.into_bytes());
    req.into_bytes()
}

#[derive(Debug, Default)]
pub struct DecodedUploadUrl {
    pub file_id: i64,
    pub url: String,
    pub duplicate: bool,
}

pub fn decode_get_upload_url(bytes: &[u8]) -> DecodedUploadUrl {
    let mut out = DecodedUploadUrl::default();
    let mut r = ProtoReader::new(bytes);
    while let Ok(Some((f, v))) = r.next_field() {
        match (f, v) {
            (1, ProtoField::Varint(id)) => out.file_id = id as i64,
            (2, ProtoField::Bytes(b)) => out.url = String::from_utf8_lossy(b).to_string(),
            (3, ProtoField::Varint(d)) => out.duplicate = d != 0,
            _ => {}
        }
    }
    out
}

pub fn encode_send_document_message(
    peer_type: i32,
    peer_id: i32,
    access_hash: i64,
    rid: i64,
    file_id: i64,
    file_size: i32,
    name: &str,
    mime_type: &str,
    caption: &str,
) -> Vec<u8> {
    let mut media = ProtoWriter::new();
    media.write_int64(1, file_id);
    media.write_int64(2, 0);
    media.write_int32(3, file_size);
    media.write_string(4, name);
    media.write_string(5, mime_type);
    if !caption.is_empty() {
        let mut cap = ProtoWriter::new();
        cap.write_string(1, caption);
        media.write_bytes(8, &cap.into_bytes());
    }
    if mime_type.starts_with("image/") {
        let mut photo = ProtoWriter::new();
        photo.write_int32(1, 800);
        photo.write_int32(2, 600);
        let mut ext = ProtoWriter::new();
        ext.write_bytes(1, &photo.into_bytes());
        media.write_bytes(7, &ext.into_bytes());
    }

    let mut msg = ProtoWriter::new();
    msg.write_bytes(4, &media.into_bytes());

    let peer_bytes = encode_peer(peer_type, peer_id, access_hash);
    let mut w = ProtoWriter::new();
    w.write_bytes(1, &peer_bytes);
    w.write_int64(2, rid);
    w.write_bytes(3, &msg.into_bytes());
    w.write_bytes(6, &peer_bytes);
    w.into_bytes()
}

#[derive(Debug, Clone, Default)]
pub struct DecodedMedia {
    pub kind: String, // "photo" | "video" | "voice" | "audio" | "gif" | "sticker" | "document"
    pub file_id: i64,
    pub access_hash: i64,
    pub storage_version: Option<i32>,
    pub file_size: i32,
    pub file_name: String,
    pub mime_type: String,
    pub thumb_data_url: Option<String>,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub duration_secs: Option<i32>,
}

#[derive(Debug, Clone, Default)]
pub struct DecodedReaction {
    pub code: String,
    pub count: u32,
}

#[derive(Debug, Clone, Default)]
pub struct DecodedExInfo {
    pub ex_peer_type: i32,  // 1=private, 2=group, 3=channel, 4=bot, 5=supergroup, 6=thread
    pub peer_identity: i32, // 0=informal, 1=verified, 2=legal, 3=top_user
    pub peer_category: String,
}

#[derive(Debug, Clone, Default)]
pub struct DecodedAvatarLoc {
    pub file_id: i64,
    pub access_hash: i64,
    pub storage_version: Option<i32>,
}

#[derive(Debug, Clone, Default)]
pub struct DecodedEntity {
    pub id: i32,
    pub access_hash: i64,
    pub title: String,
    pub local_name: String,
    pub nick: String,
    pub is_bot: bool,
    pub has_bot_ex_info: bool,
    pub is_deleted: bool,
    pub puppeteer: i32,
    pub group_type: i32,
    pub members_count: Option<i32>,
    pub ex_info: DecodedExInfo,
    pub avatar: Option<DecodedAvatarLoc>,
}

impl DecodedEntity {
    pub fn best_display_name(&self) -> Option<String> {
        let local = self.local_name.trim();
        if !local.is_empty() {
            return Some(local.to_string());
        }
        let title = self.title.trim();
        if !title.is_empty() {
            return Some(title.to_string());
        }
        let nick = self.nick.trim().trim_start_matches('@');
        if !nick.is_empty() {
            return Some(format!("@{nick}"));
        }
        None
    }

    pub fn normalized_handle(&self) -> String {
        let n = self.nick.trim().trim_start_matches('@');
        if n.is_empty() {
            String::new()
        } else {
            format!("@{n}")
        }
    }

    pub fn is_verified_or_official(&self) -> bool {
        self.ex_info.peer_identity >= 1
    }

    pub fn is_effectively_bot(&self) -> bool {
        self.is_bot || self.has_bot_ex_info || self.ex_info.ex_peer_type == 4
    }
}

#[derive(Debug, Clone, Default)]
pub struct DecodedDialog {
    pub peer_type: i32,
    pub peer_id: i32,
    pub access_hash: i64,
    pub unread_count: i32,
    pub sender_uid: i32,
    pub date: i64,
    pub last_text: String,
    pub ex_info: DecodedExInfo,
}

#[derive(Debug, Clone, Default)]
pub struct DecodedHistoryMsg {
    pub sender_uid: i32,
    pub rid: i64,
    pub date: i64,
    pub text: String,
    pub reply_to: Option<String>,
    pub reactions: Vec<DecodedReaction>,
    pub media: Option<DecodedMedia>,
}

fn decode_file_location(bytes: &[u8]) -> (i64, i64, Option<i32>) {
    let mut r = ProtoReader::new(bytes);
    let (mut id, mut hash, mut sv) = (0i64, 0i64, None);
    while let Ok(Some((f, v))) = r.next_field() {
        match (f, v) {
            (1, ProtoField::Varint(n)) => id = n as i64,
            (2, ProtoField::Varint(n)) => hash = n as i64,
            (3, ProtoField::Bytes(b)) => sv = decode_int32_value(b),
            _ => {}
        }
    }
    (id, hash, sv)
}

fn decode_image_location(bytes: &[u8]) -> (i64, i64, Option<i32>, i32, i32, i32) {
    let mut r = ProtoReader::new(bytes);
    let (mut id, mut hash, mut sv, mut w, mut h, mut sz) = (0i64, 0i64, None, 0, 0, 0);
    while let Ok(Some((f, v))) = r.next_field() {
        match (f, v) {
            (1, ProtoField::Bytes(fl)) => (id, hash, sv) = decode_file_location(fl),
            (2, ProtoField::Varint(n)) => w = n as i32,
            (3, ProtoField::Varint(n)) => h = n as i32,
            (4, ProtoField::Varint(n)) => sz = n as i32,
            _ => {}
        }
    }
    (id, hash, sv, w, h, sz)
}

fn decode_media_struct(bytes: &[u8]) -> (String, DecodedMedia) {
    let mut m = DecodedMedia {
        kind: "document".to_string(),
        ..Default::default()
    };
    let mut caption = String::new();
    let mut r = ProtoReader::new(bytes);
    while let Ok(Some((f, v))) = r.next_field() {
        match (f, v) {
            (1, ProtoField::Varint(id)) => m.file_id = id as i64,
            (2, ProtoField::Varint(h)) => m.access_hash = h as i64,
            (3, ProtoField::Varint(sz)) => m.file_size = sz as i32,
            (4, ProtoField::Bytes(b)) => m.file_name = String::from_utf8_lossy(b).to_string(),
            (5, ProtoField::Bytes(b)) => m.mime_type = String::from_utf8_lossy(b).to_string(),
            (6, ProtoField::Bytes(tb)) => {
                let mut tr = ProtoReader::new(tb);
                while let Ok(Some((tf, tv))) = tr.next_field() {
                    if tf == 3 {
                        if let ProtoField::Bytes(raw_thumb) = tv {
                            if !raw_thumb.is_empty() {
                                m.thumb_data_url =
                                    Some(format!("data:image/jpeg;base64,{}", B64.encode(raw_thumb)));
                            }
                        }
                    }
                }
            }
            (7, ProtoField::Bytes(ext_b)) => {
                let mut er = ProtoReader::new(ext_b);
                while let Ok(Some((ef, ev))) = er.next_field() {
                    if let ProtoField::Bytes(sub) = ev {
                        let mut sr = ProtoReader::new(sub);
                        match ef {
                            1 => {
                                m.kind = "photo".to_string();
                                while let Ok(Some((sf, ProtoField::Varint(n)))) = sr.next_field() {
                                    if sf == 1 { m.width = Some(n as i32); }
                                    if sf == 2 { m.height = Some(n as i32); }
                                }
                            }
                            2 => {
                                m.kind = "video".to_string();
                                while let Ok(Some((sf, ProtoField::Varint(n)))) = sr.next_field() {
                                    if sf == 1 { m.width = Some(n as i32); }
                                    if sf == 2 { m.height = Some(n as i32); }
                                    if sf == 3 { m.duration_secs = Some(n as i32); }
                                }
                            }
                            3 => {
                                m.kind = "voice".to_string();
                                while let Ok(Some((sf, ProtoField::Varint(n)))) = sr.next_field() {
                                    if sf == 1 { m.duration_secs = Some(n as i32); }
                                }
                            }
                            4 => m.kind = "gif".to_string(),
                            5 => {
                                m.kind = "audio".to_string();
                                while let Ok(Some((sf, ProtoField::Varint(n)))) = sr.next_field() {
                                    if sf == 1 { m.duration_secs = Some(n as i32); }
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            (8, ProtoField::Bytes(cap_b)) => {
                caption = decode_text_message(cap_b);
            }
            (11, ProtoField::Bytes(sv_b)) => {
                m.storage_version = decode_int32_value(sv_b);
            }
            _ => {}
        }
    }

    if m.kind == "document" {
        let lower_mime = m.mime_type.to_ascii_lowercase();
        let lower_name = m.file_name.to_ascii_lowercase();
        if lower_mime.starts_with("image/") || lower_name.ends_with(".jpg") || lower_name.ends_with(".png") || lower_name.ends_with(".webp") {
            m.kind = "photo".to_string();
        } else if lower_mime.starts_with("video/") || lower_name.ends_with(".mp4") {
            m.kind = "video".to_string();
        } else if lower_mime.starts_with("audio/") || lower_mime == "opus" || lower_name.ends_with(".ogg") || lower_name.ends_with(".opus") || lower_name.ends_with(".mp3") {
            m.kind = "audio".to_string();
        } else if m.file_name.is_empty() {
            m.file_name = "فایل ضمیمه".to_string();
        }
    }

    if m.kind == "voice" {
        let lower_mime = m.mime_type.to_ascii_lowercase();
        if lower_mime.is_empty()
            || lower_mime == "audio/opus"
            || lower_mime == "opus"
            || lower_mime == "voice"
            || lower_mime == "application/ogg"
            || lower_mime == "application/octet-stream"
        {
            m.mime_type = "audio/ogg".to_string();
        }
        if m.file_name.is_empty() {
            m.file_name = "voice.ogg".to_string();
        }
    }

    (caption, m)
}

fn decode_sticker_struct(bytes: &[u8], animated: bool) -> DecodedMedia {
    let mut m = DecodedMedia {
        kind: "sticker".to_string(),
        file_name: if animated { "sticker.tgs".to_string() } else { "sticker.webp".to_string() },
        mime_type: if animated { "application/x-tgsticker".to_string() } else { "image/webp".to_string() },
        ..Default::default()
    };
    let mut r = ProtoReader::new(bytes);
    while let Ok(Some((f, v))) = r.next_field() {
        match (f, v) {
            (2, ProtoField::Bytes(b)) => {
                // BytesValue { 1: bytes }
                let mut br = ProtoReader::new(b);
                if let Ok(Some((1, ProtoField::Bytes(raw)))) = br.next_field() {
                    if !raw.is_empty() && !animated {
                        m.thumb_data_url =
                            Some(format!("data:image/webp;base64,{}", B64.encode(raw)));
                    }
                }
            }
            (3, ProtoField::Bytes(img)) | (4, ProtoField::Bytes(img)) => {
                let (id, hash, sv, w, h, sz) = decode_image_location(img);
                if id != 0 && m.file_id == 0 {
                    m.file_id = id;
                    m.access_hash = hash;
                    m.storage_version = sv;
                    m.width = Some(w);
                    m.height = Some(h);
                    m.file_size = sz;
                }
            }
            _ => {}
        }
    }
    m
}

fn media_kind_summary(m: &DecodedMedia) -> String {
    match m.kind.as_str() {
        "photo" => "📷 تصویر".to_string(),
        "video" => "🎬 ویدیو".to_string(),
        "voice" => "🎤 پیام صوتی".to_string(),
        "audio" => "🎵 فایل صوتی".to_string(),
        "gif" => "🎞️ گیف".to_string(),
        "sticker" => "🎨 استیکر".to_string(),
        _ => {
            if m.file_name.trim().is_empty() {
                "📎 فایل ضمیمه".to_string()
            } else {
                format!("📎 {}", m.file_name)
            }
        }
    }
}

fn decode_text_message(bytes: &[u8]) -> String {
    let mut text = String::new();
    let mut ext_text = String::new();
    let mut r = ProtoReader::new(bytes);
    while let Ok(Some((f, v))) = r.next_field() {
        match (f, v) {
            (1, ProtoField::Bytes(b)) => {
                let s = String::from_utf8_lossy(b).to_string();
                if !s.is_empty() {
                    text = s;
                }
            }
            (3, ProtoField::Bytes(ext_b)) => {
                let mut er = ProtoReader::new(ext_b);
                while let Ok(Some((ef, ev))) = er.next_field() {
                    if let ProtoField::Bytes(sub) = ev {
                        match ef {
                            2 => {
                                // TextExMarkdown { 2: markdown }
                                let mut mr = ProtoReader::new(sub);
                                while let Ok(Some((mf, mv))) = mr.next_field() {
                                    if mf == 2 {
                                        if let ProtoField::Bytes(mb) = mv {
                                            let s = String::from_utf8_lossy(mb).to_string();
                                            if !s.is_empty() && ext_text.is_empty() {
                                                ext_text = s;
                                            }
                                        }
                                    }
                                }
                            }
                            3 => {
                                // TextModernMessage { 1: StringValue(text) }
                                let mut mr = ProtoReader::new(sub);
                                while let Ok(Some((mf, mv))) = mr.next_field() {
                                    if mf == 1 {
                                        if let ProtoField::Bytes(tb) = mv {
                                            let s = decode_string_value(tb);
                                            if !s.is_empty() {
                                                ext_text = s;
                                            }
                                        }
                                    }
                                }
                            }
                            1 => {
                                // TextCommand { 1: command }
                                let mut cr = ProtoReader::new(sub);
                                while let Ok(Some((cf, cv))) = cr.next_field() {
                                    if cf == 1 {
                                        if let ProtoField::Bytes(cb) = cv {
                                            let s = String::from_utf8_lossy(cb).to_string();
                                            if !s.is_empty() && ext_text.is_empty() {
                                                ext_text = s;
                                            }
                                        }
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
    }
    if !text.is_empty() {
        text
    } else {
        ext_text
    }
}

fn decode_service_message(bytes: &[u8]) -> String {
    let mut text = String::new();
    let mut ext_desc = String::new();
    let mut r = ProtoReader::new(bytes);
    while let Ok(Some((f, v))) = r.next_field() {
        match (f, v) {
            (1, ProtoField::Bytes(b)) => {
                text = String::from_utf8_lossy(b).trim().to_string();
            }
            (2, ProtoField::Bytes(ext_b)) => {
                let mut er = ProtoReader::new(ext_b);
                while let Ok(Some((ef, ev))) = er.next_field() {
                    ext_desc = match (ef, ev) {
                        (1, _) => "گروه بدون مدیر شد".to_string(),
                        (2, _) => "توضیحات گفتگو به‌روزرسانی شد".to_string(),
                        (3, _) => "تصویر پروفایل تغییر کرد".to_string(),
                        (4, _) => "نام کاربری گفتگو تغییر کرد".to_string(),
                        (5, ProtoField::Bytes(tb)) => {
                            let mut tr = ProtoReader::new(tb);
                            let mut new_title = String::new();
                            if let Ok(Some((1, ProtoField::Bytes(b)))) = tr.next_field() {
                                new_title = String::from_utf8_lossy(b).to_string();
                            }
                            if new_title.is_empty() {
                                "نام گفتگو تغییر کرد".to_string()
                            } else {
                                format!("نام گفتگو به «{new_title}» تغییر کرد")
                            }
                        }
                        (6, _) => "موضوع گفتگو تغییر کرد".to_string(),
                        (7, _) => "گفتگو بایگانی شد".to_string(),
                        (8, _) => "گفتگو از بایگانی خارج شد".to_string(),
                        (9, _) => "به پیام‌رسان بله پیوست".to_string(),
                        (10, _) => "گروه ایجاد شد".to_string(),
                        (11, _) => "📞 تماس صوتی یا تصویری".to_string(),
                        (12, _) => "📵 تماس بی‌پاسخ".to_string(),
                        (13, _) => "👤 عضو جدید به گروه اضافه شد".to_string(),
                        (14, _) => "👤 با لینک دعوت عضو گروه شد".to_string(),
                        (15, _) => "👤 کاربر از گروه حذف شد".to_string(),
                        (16, _) => "👤 گروه را ترک کرد".to_string(),
                        (17, _) | (18, _) => "🎁 پاکت هدیه باز شد".to_string(),
                        (19, _) => "👋 خوش‌آمدید".to_string(),
                        (20, _) => "📞 تماس گروهی آغاز شد".to_string(),
                        (21, _) => "📞 تماس گروهی پایان یافت".to_string(),
                        (23, _) => "📱 داده مینی‌اپ ارسال شد".to_string(),
                        (26, _) | (27, _) | (28, _) | (29, _) => "💬 به‌روزرسانی موضوع گروه".to_string(),
                        _ => "رویداد گفتگو".to_string(),
                    };
                    if !ext_desc.is_empty() {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    if !text.is_empty() {
        text
    } else if !ext_desc.is_empty() {
        ext_desc
    } else {
        "رویداد گفتگو".to_string()
    }
}

fn collect_inline_keyboard_buttons(markup_bytes: &[u8], out: &mut Vec<String>) {
    // InlineKeyboardMarkup { 1: repeated InlineListList { 1: repeated InlineBtn { 1: text } } }
    let mut r = ProtoReader::new(markup_bytes);
    while let Ok(Some((rf, rv))) = r.next_field() {
        if rf == 1 {
            if let ProtoField::Bytes(row_b) = rv {
                let mut rr = ProtoReader::new(row_b);
                while let Ok(Some((rrf, rrv))) = rr.next_field() {
                    if rrf == 1 {
                        if let ProtoField::Bytes(btn_b) = rrv {
                            let mut br = ProtoReader::new(btn_b);
                            while let Ok(Some((bf, bv))) = br.next_field() {
                                if bf == 1 {
                                    if let ProtoField::Bytes(tb) = bv {
                                        let lbl = String::from_utf8_lossy(tb).trim().to_string();
                                        if !lbl.is_empty() && !out.contains(&lbl) && out.len() < 8 {
                                            out.push(lbl);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn decode_template_message(bytes: &[u8]) -> (String, Option<DecodedMedia>) {
    let mut inner_text = String::new();
    let mut inner_media: Option<DecodedMedia> = None;
    let mut buttons: Vec<String> = Vec::new();

    let mut r = ProtoReader::new(bytes);
    while let Ok(Some((f, v))) = r.next_field() {
        match (f, v) {
            (1, ProtoField::Bytes(gm)) => {
                let (txt, media, is_empty) = decode_message_content_detailed(gm);
                if !is_empty {
                    inner_text = txt;
                }
                inner_media = media;
            }
            (3, ProtoField::Bytes(btn_b)) => {
                // Btn { 1: text }
                let mut br = ProtoReader::new(btn_b);
                while let Ok(Some((bf, bv))) = br.next_field() {
                    if bf == 1 {
                        if let ProtoField::Bytes(tb) = bv {
                            let lbl = String::from_utf8_lossy(tb).trim().to_string();
                            if !lbl.is_empty() && !buttons.contains(&lbl) && buttons.len() < 8 {
                                buttons.push(lbl);
                            }
                        }
                    }
                }
            }
            (5, ProtoField::Bytes(kb)) | (6, ProtoField::Bytes(kb)) => {
                collect_inline_keyboard_buttons(kb, &mut buttons);
            }
            _ => {}
        }
    }

    let combined = if buttons.is_empty() {
        inner_text
    } else if inner_text.is_empty() {
        format!("🔘 {}", buttons.join(" | "))
    } else {
        format!("{inner_text}\n🔘 {}", buttons.join(" | "))
    };
    (combined, inner_media)
}

fn decode_bank_message(bytes: &[u8]) -> (String, Option<DecodedMedia>) {
    let mut r = ProtoReader::new(bytes);
    while let Ok(Some((f, v))) = r.next_field() {
        if f != 1 {
            continue;
        }
        let ProtoField::Bytes(ex_b) = v else { continue };
        let mut er = ProtoReader::new(ex_b);
        while let Ok(Some((ef, ev))) = er.next_field() {
            if let ProtoField::Bytes(sub) = ev {
                match ef {
                    1 => {
                        // BankMoneyTransfer { 3: val, 6: StringValue(description) }
                        let mut amount = 0i64;
                        let mut desc = String::new();
                        let mut mr = ProtoReader::new(sub);
                        while let Ok(Some((mf, mv))) = mr.next_field() {
                            match (mf, mv) {
                                (3, ProtoField::Varint(n)) => amount = n as i64,
                                (6, ProtoField::Bytes(db)) => desc = decode_string_value(db),
                                _ => {}
                            }
                        }
                        let mut out = if amount > 0 {
                            format!("💳 انتقال وجه: {amount} ریال")
                        } else {
                            "💳 کارت به کارت / انتقال وجه بانکی".to_string()
                        };
                        if !desc.is_empty() {
                            out.push_str(&format!(" — {desc}"));
                        }
                        return (out, None);
                    }
                    2 => return ("💳 اعلام موجودی حساب بانکی".to_string(), None),
                    3 => {
                        // BankTransaction { 1: repeated { 2: name, 5: amountWithSign, 8: comment } }
                        let mut tr = ProtoReader::new(sub);
                        while let Ok(Some((tf, tv))) = tr.next_field() {
                            if tf != 1 {
                                continue;
                            }
                            let ProtoField::Bytes(txb) = tv else { continue };
                            let mut txr = ProtoReader::new(txb);
                            let (mut name, mut amt, mut cmt) = (String::new(), String::new(), String::new());
                            while let Ok(Some((f2, v2))) = txr.next_field() {
                                if let ProtoField::Bytes(b) = v2 {
                                    match f2 {
                                        2 => name = String::from_utf8_lossy(b).to_string(),
                                        5 => amt = String::from_utf8_lossy(b).to_string(),
                                        8 => cmt = String::from_utf8_lossy(b).to_string(),
                                        _ => {}
                                    }
                                }
                            }
                            let summary = [name, amt, cmt]
                                .into_iter()
                                .filter(|s| !s.trim().is_empty())
                                .collect::<Vec<_>>()
                                .join(" • ");
                            if !summary.is_empty() {
                                return (format!("💳 تراکنش بانکی: {summary}"), None);
                            }
                        }
                        return ("💳 صورت‌حساب / تراکنش بانکی".to_string(), None);
                    }
                    4 => return ("🧾 رسید بانکی".to_string(), None),
                    5 | 6 => {
                        // DeprecatedReceipt / DeprecatedReceiptMessage { 1: originalMessage }
                        let mut dr = ProtoReader::new(sub);
                        while let Ok(Some((df, dv))) = dr.next_field() {
                            if df == 1 {
                                if let ProtoField::Bytes(orig) = dv {
                                    let (t, m, e) = decode_message_content_detailed(orig);
                                    if !e && (!t.is_empty() || m.is_some()) {
                                        return (t, m);
                                    }
                                }
                            }
                        }
                        return ("🧾 رسید تراکنش بانکی".to_string(), None);
                    }
                    _ => {}
                }
            }
        }
    }
    ("💳 پیام بانکی بله".to_string(), None)
}

fn decode_poll_message(bytes: &[u8]) -> String {
    let mut question = String::new();
    let mut options: Vec<String> = Vec::new();
    let mut r = ProtoReader::new(bytes);
    while let Ok(Some((f, v))) = r.next_field() {
        match (f, v) {
            (1, ProtoField::Bytes(qb)) => question = String::from_utf8_lossy(qb).trim().to_string(),
            (2, ProtoField::Bytes(ob)) => {
                // PollOption { 1: id, 2: text }
                let mut or = ProtoReader::new(ob);
                while let Ok(Some((of, ov))) = or.next_field() {
                    if of == 2 {
                        if let ProtoField::Bytes(tb) = ov {
                            let opt = String::from_utf8_lossy(tb).trim().to_string();
                            if !opt.is_empty() {
                                options.push(opt);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    let mut out = if question.is_empty() {
        "📊 نظرسنجی".to_string()
    } else {
        format!("📊 نظرسنجی: {question}")
    };
    for opt in options.iter().take(6) {
        out.push_str(&format!("\n▫️ {opt}"));
    }
    out
}

fn decode_json_message(bytes: &[u8]) -> String {
    let mut raw = String::new();
    let mut r = ProtoReader::new(bytes);
    if let Ok(Some((1, ProtoField::Bytes(b)))) = r.next_field() {
        raw = String::from_utf8_lossy(b).to_string();
    }
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
        let dtype = val
            .get("dataType")
            .or_else(|| val.get("type"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if dtype.contains("location") {
            return "📍 موقعیت مکانی".to_string();
        }
        if dtype.contains("contact") {
            let name = val
                .pointer("/data/name")
                .or_else(|| val.get("name"))
                .and_then(|v| v.as_str())
                .unwrap_or("مخاطب");
            return format!("👤 مخاطب اشتراک‌گذاری‌شده: {name}");
        }
        for ptr in ["/data/text", "/data/title", "/data/caption", "/text", "/title", "/caption", "/message", "/body"] {
            if let Some(s) = val.pointer(ptr).and_then(|v| v.as_str()) {
                let t = s.trim();
                if !t.is_empty() {
                    return t.to_string();
                }
            }
        }
    }
    "🧩 کارت تعاملی بله".to_string()
}

fn decode_gift_packet(bytes: &[u8], is_gold: bool) -> String {
    let mut amount = 0i64;
    let mut note = String::new();
    let mut r = ProtoReader::new(bytes);
    while let Ok(Some((f, v))) = r.next_field() {
        match (is_gold, f, v) {
            (false, 2, ProtoField::Varint(n)) => amount = n as i64,
            (false, 5, ProtoField::Bytes(b)) => note = decode_string_value(b),
            (true, 2, ProtoField::Varint(n)) => amount = n as i64,
            (true, 4, ProtoField::Bytes(b)) => note = String::from_utf8_lossy(b).trim().to_string(),
            _ => {}
        }
    }
    let prefix = if is_gold { "🪙 پاکت هدیه طلا" } else { "🎁 پاکت هدیه" };
    match (note.is_empty(), amount > 0) {
        (false, _) => format!("{prefix}: {note}"),
        (true, true) => format!("{prefix} ({amount})"),
        (true, false) => prefix.to_string(),
    }
}

fn decode_crowd_funding(bytes: &[u8]) -> (String, Option<DecodedMedia>) {
    let mut title = String::new();
    let mut desc = String::new();
    let mut media = None;
    let mut r = ProtoReader::new(bytes);
    while let Ok(Some((f, v))) = r.next_field() {
        match (f, v) {
            (4, ProtoField::Bytes(b)) => title = String::from_utf8_lossy(b).trim().to_string(),
            (5, ProtoField::Bytes(b)) => desc = String::from_utf8_lossy(b).trim().to_string(),
            (8, ProtoField::Bytes(pb)) => {
                let (_, m) = decode_media_struct(pb);
                if m.file_id != 0 {
                    media = Some(m);
                }
            }
            _ => {}
        }
    }
    let body = match (title.is_empty(), desc.is_empty()) {
        (false, false) => format!("🤝 {title}\n{desc}"),
        (false, true) => format!("🤝 {title}"),
        (true, false) => format!("🤝 {desc}"),
        (true, true) => "🤝 پویش جمع‌آوری وجه".to_string(),
    };
    (body, media)
}

fn decode_message_content_detailed(msg_bytes: &[u8]) -> (String, Option<DecodedMedia>, bool) {
    let mut saw_any_field = false;
    let mut r = ProtoReader::new(msg_bytes);
    while let Ok(Some((f, v))) = r.next_field() {
        saw_any_field = true;
        match (f, v) {
            (1, ProtoField::Bytes(bb)) => {
                let (txt, media) = decode_bank_message(bb);
                return (txt, media, false);
            }
            (2, ProtoField::Bytes(bb)) => {
                let mut tag = String::new();
                let mut br = ProtoReader::new(bb);
                if let Ok(Some((1, ProtoField::Bytes(tb)))) = br.next_field() {
                    tag = String::from_utf8_lossy(tb).trim().to_string();
                }
                let msg = if tag.is_empty() {
                    "📦 پیام سیستمی".to_string()
                } else {
                    format!("📦 داده سیستم ({tag})")
                };
                return (msg, None, false);
            }
            (3, ProtoField::Bytes(_)) => return ("[پیام حذف‌شده]".to_string(), None, false),
            (4, ProtoField::Bytes(mb)) => {
                let (caption, media) = decode_media_struct(mb);
                let fallback = if caption.is_empty() {
                    match media.kind.as_str() {
                        "photo" | "video" | "voice" | "audio" | "gif" => String::new(),
                        _ => media.file_name.clone(),
                    }
                } else {
                    caption
                };
                return (fallback, Some(media), false);
            }
            (5, ProtoField::Bytes(_)) => return (String::new(), None, true),
            (7, ProtoField::Bytes(jb)) => return (decode_json_message(jb), None, false),
            (8, ProtoField::Bytes(_)) => return ("🔒 پیام رمزنگاری‌شده".to_string(), None, false),
            (9, ProtoField::Bytes(ob)) => {
                let mut or = ProtoReader::new(ob);
                if let Ok(Some((1, ProtoField::Bytes(ext)))) = or.next_field() {
                    let mut er = ProtoReader::new(ext);
                    if let Ok(Some((kind, _))) = er.next_field() {
                        let txt = match kind {
                            1 => "🧾 سفارش پرداخت قبض",
                            2 => "🔋 سفارش خرید شارژ",
                            3 => "💳 سفارش خدمات پرداخت",
                            _ => "🧾 سفارش بانکی",
                        };
                        return (txt.to_string(), None, false);
                    }
                }
                return ("🧾 سفارش بانکی".to_string(), None, false);
            }
            (10, ProtoField::Bytes(pb)) => {
                let mut pr = ProtoReader::new(pb);
                let mut amt = 0i64;
                while let Ok(Some((pf, pv))) = pr.next_field() {
                    match (pf, pv) {
                        (1, ProtoField::Bytes(inner)) => {
                            let (t, m, e) = decode_message_content_detailed(inner);
                            if !e && (!t.is_empty() || m.is_some()) {
                                return (t, m, false);
                            }
                        }
                        (3, ProtoField::Varint(n)) => amt = n as i64,
                        _ => {}
                    }
                }
                let txt = if amt > 0 {
                    format!("💳 درخواست پرداخت ({amt} ریال)")
                } else {
                    "💳 پیام خرید و پرداخت".to_string()
                };
                return (txt, None, false);
            }
            (11, ProtoField::Bytes(sb)) => return (decode_service_message(sb), None, false),
            (12, ProtoField::Bytes(sb)) => {
                let m = decode_sticker_struct(sb, false);
                return (String::new(), Some(m), false);
            }
            (13, ProtoField::Bytes(tb)) => {
                let (txt, media) = decode_template_message(tb);
                let safe = if txt.is_empty() && media.is_none() {
                    "🔘 پیام تعاملی ربات".to_string()
                } else {
                    txt
                };
                return (safe, media, false);
            }
            (14, ProtoField::Bytes(rb)) => {
                let mut rr = ProtoReader::new(rb);
                let mut tmr = String::new();
                while let Ok(Some((rf, rv))) = rr.next_field() {
                    match (rf, rv) {
                        (1, ProtoField::Bytes(b)) => tmr = String::from_utf8_lossy(b).trim().to_string(),
                        (3, ProtoField::Bytes(inner)) if tmr.is_empty() => {
                            let (t, m, e) = decode_message_content_detailed(inner);
                            if !e && (!t.is_empty() || m.is_some()) {
                                return (t, m, false);
                            }
                        }
                        _ => {}
                    }
                }
                let txt = if tmr.is_empty() { "🔘 پاسخ دکمه".to_string() } else { tmr };
                return (txt, None, false);
            }
            (15, ProtoField::Bytes(tm)) | (30, ProtoField::Bytes(tm)) => {
                let txt = decode_text_message(tm);
                if !txt.is_empty() {
                    return (txt, None, false);
                }
            }
            (16, ProtoField::Bytes(_)) => return ("⚠️ پیام پشتیبانی‌نشده".to_string(), None, false),
            (17, ProtoField::Bytes(gb)) => return (decode_gift_packet(gb, false), None, false),
            (18, ProtoField::Bytes(pb)) | (19, ProtoField::Bytes(pb)) => {
                let mut pr = ProtoReader::new(pb);
                let mut preview: Option<(String, Option<DecodedMedia>)> = None;
                while let Ok(Some((pf, pv))) = pr.next_field() {
                    if let ProtoField::Bytes(inner) = pv {
                        if pf == 3 {
                            let (t, m, e) = decode_message_content_detailed(inner);
                            if !e && (!t.is_empty() || m.is_some()) {
                                return (t, m, false);
                            }
                        } else if pf == 4 && preview.is_none() {
                            let (t, m, e) = decode_message_content_detailed(inner);
                            if !e && (!t.is_empty() || m.is_some()) {
                                preview = Some((t, m));
                            }
                        }
                    }
                }
                if let Some((t, m)) = preview {
                    return (t, m, false);
                }
                return ("⭐ پیام ویژه بله".to_string(), None, false);
            }
            (20, ProtoField::Bytes(pb)) => {
                let mut pr = ProtoReader::new(pb);
                if let Ok(Some((1, ProtoField::Bytes(inner)))) = pr.next_field() {
                    let (t, m, e) = decode_message_content_detailed(inner);
                    if !e && (!t.is_empty() || m.is_some()) {
                        return (t, m, false);
                    }
                }
                return ("⭐ محتوای خریداری‌شده ویژه".to_string(), None, false);
            }
            (21, ProtoField::Bytes(_)) => return ("📢 پیام تبلیغاتی".to_string(), None, false),
            (23, ProtoField::Bytes(cb)) => {
                let (txt, media) = decode_crowd_funding(cb);
                return (txt, media, false);
            }
            (24, ProtoField::Bytes(sb)) => {
                let m = decode_sticker_struct(sb, true);
                return ("[استیکر متحرک]".to_string(), Some(m), false);
            }
            (25, ProtoField::Bytes(_)) => return ("🚫 پیام مسدودشده".to_string(), None, false),
            (26, ProtoField::Bytes(lb)) => {
                let mut lr = ProtoReader::new(lb);
                let mut media = None;
                let mut link = String::new();
                while let Ok(Some((lf, lv))) = lr.next_field() {
                    match (lf, lv) {
                        (1, ProtoField::Bytes(b)) => link = String::from_utf8_lossy(b).to_string(),
                        (4, ProtoField::Bytes(mb)) => {
                            let (_, m) = decode_media_struct(mb);
                            if m.file_id != 0 {
                                media = Some(m);
                            }
                        }
                        _ => {}
                    }
                }
                let txt = if link.is_empty() {
                    "🔴 پخش زنده".to_string()
                } else {
                    format!("🔴 پخش زنده\n{link}")
                };
                return (txt, media, false);
            }
            (27, ProtoField::Bytes(pb)) | (31, ProtoField::Bytes(pb)) => {
                let mut pr = ProtoReader::new(pb);
                if let Ok(Some((1, ProtoField::Bytes(inner)))) = pr.next_field() {
                    return decode_message_content_detailed(inner);
                }
            }
            (28, ProtoField::Bytes(gb)) => return (decode_gift_packet(gb, true), None, false),
            (29, ProtoField::Bytes(pb)) => return (decode_poll_message(pb), None, false),
            (100, ProtoField::Bytes(_)) => return ("⭕ استوری".to_string(), None, false),
            _ => {}
        }
    }
    if !saw_any_field {
        (String::new(), None, true)
    } else {
        ("💬 پیام پشتیبانی‌نشده".to_string(), None, false)
    }
}

fn decode_message_content(msg_bytes: &[u8]) -> (String, Option<DecodedMedia>) {
    let (txt, media, is_empty) = decode_message_content_detailed(msg_bytes);
    if is_empty {
        ("پیام خالی".to_string(), None)
    } else {
        (txt, media)
    }
}

fn decode_bool_value(bytes: &[u8]) -> Option<bool> {
    let mut r = ProtoReader::new(bytes);
    while let Ok(Some((f, v))) = r.next_field() {
        if f == 1 {
            if let ProtoField::Varint(n) = v {
                return Some(n != 0);
            }
        }
    }
    None
}

fn decode_ex_info(bytes: &[u8]) -> DecodedExInfo {
    let mut out = DecodedExInfo::default();
    let mut r = ProtoReader::new(bytes);
    while let Ok(Some((f, v))) = r.next_field() {
        match (f, v) {
            (1, ProtoField::Varint(t)) => out.ex_peer_type = t as i32,
            (2, ProtoField::Varint(id)) => out.peer_identity = id as i32,
            (3, ProtoField::Bytes(b)) => out.peer_category = decode_string_value(b),
            _ => {}
        }
    }
    out
}

fn decode_avatar(bytes: &[u8]) -> Option<DecodedAvatarLoc> {
    let mut small = None;
    let mut large = None;
    let mut full = None;
    let mut r = ProtoReader::new(bytes);
    while let Ok(Some((f, v))) = r.next_field() {
        if let ProtoField::Bytes(img_b) = v {
            let (id, hash, sv, _, _, _) = decode_image_location(img_b);
            if id != 0 {
                let loc = DecodedAvatarLoc {
                    file_id: id,
                    access_hash: hash,
                    storage_version: sv,
                };
                match f {
                    1 => small = Some(loc),
                    2 => large = Some(loc),
                    3 => full = Some(loc),
                    _ => {}
                }
            }
        }
    }
    small.or(large).or(full)
}

pub fn decode_user(bytes: &[u8]) -> DecodedEntity {
    let mut e = DecodedEntity::default();
    let mut r = ProtoReader::new(bytes);
    while let Ok(Some((f, v))) = r.next_field() {
        match (f, v) {
            (1, ProtoField::Varint(id)) => e.id = id as i32,
            (2, ProtoField::Varint(h)) => e.access_hash = h as i64,
            (3, ProtoField::Bytes(b)) => e.title = String::from_utf8_lossy(b).to_string(),
            (4, ProtoField::Bytes(b)) => e.local_name = decode_string_value(b),
            (6, ProtoField::Bytes(b)) => e.avatar = decode_avatar(b),
            (7, ProtoField::Bytes(b)) => {
                if let Some(bv) = decode_bool_value(b) {
                    e.is_bot = bv;
                }
            }
            (9, ProtoField::Bytes(b)) => {
                let nick = decode_string_value(b);
                if !nick.is_empty() {
                    e.nick = nick;
                }
            }
            (16, ProtoField::Bytes(b)) => {
                if let Some(bv) = decode_bool_value(b) {
                    e.is_deleted = bv;
                }
            }
            (18, ProtoField::Varint(p)) => e.puppeteer = p as i32,
            (20, ProtoField::Bytes(b)) => e.ex_info = decode_ex_info(b),
            (21, ProtoField::Bytes(_)) => e.has_bot_ex_info = true,
            _ => {}
        }
    }
    e
}

pub fn decode_group(bytes: &[u8]) -> DecodedEntity {
    let mut e = DecodedEntity::default();
    let mut r = ProtoReader::new(bytes);
    while let Ok(Some((f, v))) = r.next_field() {
        match (f, v) {
            (1, ProtoField::Varint(id)) => e.id = id as i32,
            (2, ProtoField::Varint(h)) => e.access_hash = h as i64,
            (3, ProtoField::Bytes(b)) => e.title = String::from_utf8_lossy(b).to_string(),
            (4, ProtoField::Bytes(b)) => e.avatar = decode_avatar(b),
            (15, ProtoField::Varint(gt)) => e.group_type = gt as i32,
            (17, ProtoField::Bytes(b)) => e.nick = decode_string_value(b),
            (20, ProtoField::Bytes(b)) => e.members_count = decode_int32_value(b),
            (37, ProtoField::Bytes(b)) => e.ex_info = decode_ex_info(b),
            _ => {}
        }
    }
    e
}

pub fn decode_load_users_response(bytes: &[u8]) -> Vec<DecodedEntity> {
    let mut users = Vec::new();
    let mut r = ProtoReader::new(bytes);
    while let Ok(Some((f, v))) = r.next_field() {
        if f == 1 {
            if let ProtoField::Bytes(ub) = v {
                let u = decode_user(ub);
                if u.id != 0 {
                    users.push(u);
                }
            }
        }
    }
    users
}

pub fn decode_load_groups_response(bytes: &[u8]) -> Vec<DecodedEntity> {
    let mut groups = Vec::new();
    let mut r = ProtoReader::new(bytes);
    while let Ok(Some((f, v))) = r.next_field() {
        if f == 1 {
            if let ProtoField::Bytes(gb) = v {
                let g = decode_group(gb);
                if g.id != 0 {
                    groups.push(g);
                }
            }
        }
    }
    groups
}

pub struct DecodedDialogsResponse {
    pub dialogs: Vec<DecodedDialog>,
    pub users: Vec<DecodedEntity>,
    pub groups: Vec<DecodedEntity>,
    pub user_peers: Vec<(i32, i64)>,
    pub group_peers: Vec<(i32, i64)>,
}

pub fn decode_load_dialogs_response(bytes: &[u8]) -> DecodedDialogsResponse {
    let mut out = DecodedDialogsResponse {
        dialogs: Vec::new(),
        users: Vec::new(),
        groups: Vec::new(),
        user_peers: Vec::new(),
        group_peers: Vec::new(),
    };
    let mut r = ProtoReader::new(bytes);
    while let Ok(Some((f, v))) = r.next_field() {
        match (f, v) {
            (1, ProtoField::Bytes(b)) => out.groups.push(decode_group(b)),
            (2, ProtoField::Bytes(b)) => out.users.push(decode_user(b)),
            (3, ProtoField::Bytes(db)) => {
                let mut d = DecodedDialog::default();
                let mut msg_was_empty = false;
                let mut is_forwarded = false;
                let mut dr = ProtoReader::new(db);
                while let Ok(Some((df, dv))) = dr.next_field() {
                    match (df, dv) {
                        (1, ProtoField::Bytes(pb)) => {
                            let mut pr = ProtoReader::new(pb);
                            while let Ok(Some((pf, pv))) = pr.next_field() {
                                match (pf, pv) {
                                    (1, ProtoField::Varint(t)) => d.peer_type = t as i32,
                                    (2, ProtoField::Varint(id)) => d.peer_id = id as i32,
                                    (3, ProtoField::Varint(h)) => d.access_hash = h as i64,
                                    _ => {}
                                }
                            }
                        }
                        (2, ProtoField::Varint(u)) => d.unread_count = u as i32,
                        (4, ProtoField::Varint(su)) => d.sender_uid = su as i32,
                        (6, ProtoField::Varint(dt)) => d.date = dt as i64,
                        (13, ProtoField::Bytes(eb)) => d.ex_info = decode_ex_info(eb),
                        (14, ProtoField::Varint(fw)) => is_forwarded = fw != 0,
                        (19, ProtoField::Bytes(epb)) => {
                            let mut epr = ProtoReader::new(epb);
                            while let Ok(Some((ef, ev))) = epr.next_field() {
                                match (ef, ev) {
                                    (1, ProtoField::Varint(t)) if d.peer_type == 0 => d.peer_type = t as i32,
                                    (2, ProtoField::Varint(id)) if d.peer_id == 0 => d.peer_id = id as i32,
                                    (3, ProtoField::Varint(h)) if d.access_hash == 0 => d.access_hash = h as i64,
                                    _ => {}
                                }
                            }
                        }
                        (7, ProtoField::Bytes(mb)) => {
                            let (txt, media, is_empty) = decode_message_content_detailed(mb);
                            msg_was_empty = is_empty;
                            d.last_text = if !txt.is_empty() {
                                txt
                            } else if let Some(m) = media {
                                media_kind_summary(&m)
                            } else if is_empty {
                                String::new()
                            } else {
                                "پیام".to_string()
                            };
                        }
                        _ => {}
                    }
                }
                if msg_was_empty {
                    d.last_text = if is_forwarded {
                        "↪ پیام بازنشری".to_string()
                    } else {
                        "پیام خالی".to_string()
                    };
                }
                if d.peer_id != 0 {
                    out.dialogs.push(d);
                }
            }
            (4, ProtoField::Bytes(up)) => {
                let mut ur = ProtoReader::new(up);
                let (mut uid, mut h) = (0i32, 0i64);
                while let Ok(Some((uf, uv))) = ur.next_field() {
                    match (uf, uv) {
                        (1, ProtoField::Varint(v)) => uid = v as i32,
                        (2, ProtoField::Varint(v)) => h = v as i64,
                        _ => {}
                    }
                }
                if uid != 0 {
                    out.user_peers.push((uid, h));
                }
            }
            (5, ProtoField::Bytes(gp)) => {
                let mut gr = ProtoReader::new(gp);
                let (mut gid, mut h) = (0i32, 0i64);
                while let Ok(Some((gf, gv))) = gr.next_field() {
                    match (gf, gv) {
                        (1, ProtoField::Varint(v)) => gid = v as i32,
                        (2, ProtoField::Varint(v)) => h = v as i64,
                        _ => {}
                    }
                }
                if gid != 0 {
                    out.group_peers.push((gid, h));
                }
            }
            _ => {}
        }
    }
    out
}

pub fn decode_load_history_response(bytes: &[u8]) -> (Vec<DecodedHistoryMsg>, Vec<DecodedEntity>) {
    let mut msgs = Vec::new();
    let mut users = Vec::new();
    let mut r = ProtoReader::new(bytes);
    while let Ok(Some((f, v))) = r.next_field() {
        match (f, v) {
            (1, ProtoField::Bytes(hb)) => {
                let mut hm = DecodedHistoryMsg::default();
                let mut msg_was_empty = false;
                let mut quoted_content: Option<(String, Option<DecodedMedia>, bool)> = None;
                let mut quoted_has_story = false;
                let mut hr = ProtoReader::new(hb);
                while let Ok(Some((hf, hv))) = hr.next_field() {
                    match (hf, hv) {
                        (1, ProtoField::Varint(u)) => hm.sender_uid = u as i32,
                        (2, ProtoField::Varint(rid)) => hm.rid = rid as i64,
                        (3, ProtoField::Varint(dt)) => hm.date = dt as i64,
                        (4, ProtoField::Bytes(mb)) => {
                            let (txt, media, is_empty) = decode_message_content_detailed(mb);
                            msg_was_empty = is_empty;
                            hm.text = txt;
                            hm.media = media;
                        }
                        (6, ProtoField::Bytes(rb)) => {
                            let mut rr = ProtoReader::new(rb);
                            let mut code = String::new();
                            let mut count = 0u32;
                            while let Ok(Some((rf, rv))) = rr.next_field() {
                                match (rf, rv) {
                                    (1, ProtoField::Varint(_)) => count += 1,
                                    (2, ProtoField::Bytes(b)) => code = String::from_utf8_lossy(b).to_string(),
                                    (3, ProtoField::Bytes(cb)) => {
                                        if let Some(c) = decode_int64_value(cb) {
                                            count = c.max(0) as u32;
                                        }
                                    }
                                    _ => {}
                                }
                            }
                            if !code.is_empty() && count > 0 {
                                hm.reactions.push(DecodedReaction { code, count });
                            }
                        }
                        (8, ProtoField::Bytes(qb)) => {
                            let mut qr = ProtoReader::new(qb);
                            while let Ok(Some((qf, qv))) = qr.next_field() {
                                match (qf, qv) {
                                    (5, ProtoField::Bytes(qmb)) => {
                                        quoted_content = Some(decode_message_content_detailed(qmb));
                                    }
                                    (7, ProtoField::Bytes(_)) => {
                                        quoted_has_story = true;
                                    }
                                    _ => {}
                                }
                            }
                        }
                        _ => {}
                    }
                }
                if msg_was_empty {
                    if let Some((qt, qm, q_empty)) = quoted_content {
                        if !q_empty && (!qt.is_empty() || qm.is_some()) {
                            hm.text = if qt.is_empty() {
                                String::new()
                            } else {
                                format!("↪ {qt}")
                            };
                            hm.media = qm;
                        } else if quoted_has_story {
                            hm.text = "⭕ پیام از استوری".to_string();
                        } else {
                            hm.text = "↪ پیام بازنشری".to_string();
                        }
                    } else if quoted_has_story {
                        hm.text = "⭕ پاسخ به استوری".to_string();
                    } else {
                        hm.text = "پیام خالی".to_string();
                    }
                } else if let Some((qt, qm, _)) = quoted_content {
                    let reply_snippet = if !qt.trim().is_empty() {
                        qt
                    } else if let Some(m) = qm {
                        media_kind_summary(&m)
                    } else {
                        String::new()
                    };
                    if !reply_snippet.is_empty() {
                        hm.reply_to = Some(reply_snippet.chars().take(72).collect());
                    }
                }
                msgs.push(hm);
            }
            (2, ProtoField::Bytes(ub)) => users.push(decode_user(ub)),
            _ => {}
        }
    }
    (msgs, users)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grpc_web_roundtrip() {
        let payload = encode_start_phone_auth(989123456789, b"anonhash1234", "Bale Privacy");
        let framed = frame_grpc_web(&payload);
        assert_eq!(framed[0], 0x00);
        let (unframed, err) = unframe_grpc_web(&framed).unwrap();
        assert!(err.is_none());
        assert_eq!(unframed, payload);
    }

    #[test]
    fn start_phone_auth_decode() {
        let mut w = ProtoWriter::new();
        w.write_string(1, "tx_abc_123");
        w.write_bool(2, true);
        w.write_int32(5, 1);
        let res = decode_start_phone_auth(&w.into_bytes()).unwrap();
        assert_eq!(res.transaction_hash, "tx_abc_123");
        assert!(res.is_registered);
        assert_eq!(res.sent_code_type, 1);
    }

    #[test]
    fn ws_envelope_roundtrip_smoke() {
        let req = encode_load_dialogs(1_700_000_000_000, 30);
        let env = encode_ws_rpc_envelope("bale.messaging.v2.Messaging", "LoadDialogs", &req, 7);
        assert!(!env.is_empty());

        let mut inner = ProtoWriter::new();
        inner.write_bytes(2, &req);
        inner.write_uint32(3, 7);
        let mut frame = ProtoWriter::new();
        frame.write_bytes(1, &inner.into_bytes());

        match decode_ws_frame(&frame.into_bytes()).unwrap() {
            WsFrameKind::RpcReply { seq, payload } => {
                assert_eq!(seq, 7);
                assert_eq!(payload, req);
            }
            _ => panic!("expected RpcReply"),
        }
    }

    #[test]
    fn media_decode_extracts_file_id_and_photo_ext() {
        let mut ext_photo = ProtoWriter::new();
        ext_photo.write_int32(1, 1280);
        ext_photo.write_int32(2, 720);
        let mut ext = ProtoWriter::new();
        ext.write_bytes(1, &ext_photo.into_bytes());

        let mut media = ProtoWriter::new();
        media.write_int64(1, 987654321);
        media.write_int64(2, 11223344);
        media.write_int32(3, 204800);
        media.write_string(4, "photo.jpg");
        media.write_string(5, "image/jpeg");
        media.write_bytes(7, &ext.into_bytes());

        let mut msg = ProtoWriter::new();
        msg.write_bytes(4, &media.into_bytes());

        let (_, decoded) = decode_message_content(&msg.into_bytes());
        let dm = decoded.expect("media should decode");
        assert_eq!(dm.file_id, 987654321);
        assert_eq!(dm.access_hash, 11223344);
        assert_eq!(dm.kind, "photo");
        assert_eq!(dm.width, Some(1280));
    }

    #[test]
    fn user_and_group_extract_avatar_names_and_ex_info() {
        // FileLocation { 1: fileId, 2: accessHash }
        let mut floc = ProtoWriter::new();
        floc.write_int64(1, 55667788);
        floc.write_int64(2, 99887766);

        let mut img = ProtoWriter::new();
        img.write_bytes(1, &floc.into_bytes());

        let mut avatar = ProtoWriter::new();
        avatar.write_bytes(1, &img.into_bytes()); // smallImage

        let mut local_name = ProtoWriter::new();
        local_name.write_string(1, "علی رضایی");

        let mut nick = ProtoWriter::new();
        nick.write_string(1, "alireza_dev");

        let mut is_bot = ProtoWriter::new();
        is_bot.write_bool(1, true);

        let mut ex_info = ProtoWriter::new();
        ex_info.write_int32(1, 4); // EXPEERTYPE_BOT
        ex_info.write_int32(2, 1); // PEERIDENTITY_VERIFIED

        let mut user = ProtoWriter::new();
        user.write_int32(1, 535433);
        user.write_int64(2, 123456789);
        user.write_string(3, ""); // empty public name -> local_name should win
        user.write_bytes(4, &local_name.into_bytes());
        user.write_bytes(6, &avatar.into_bytes());
        user.write_bytes(7, &is_bot.into_bytes());
        user.write_bytes(9, &nick.into_bytes());
        user.write_bytes(20, &ex_info.into_bytes());

        let decoded_u = decode_user(&user.into_bytes());
        assert_eq!(decoded_u.id, 535433);
        assert_eq!(decoded_u.best_display_name().as_deref(), Some("علی رضایی"));
        assert_eq!(decoded_u.normalized_handle(), "@alireza_dev");
        assert!(decoded_u.is_effectively_bot());
        assert!(decoded_u.is_verified_or_official());
        let av = decoded_u.avatar.expect("user avatar should decode");
        assert_eq!(av.file_id, 55667788);
        assert_eq!(av.access_hash, 99887766);

        // Channel Group with avatar + exInfo
        let mut g_floc = ProtoWriter::new();
        g_floc.write_int64(1, 777111);
        g_floc.write_int64(2, 222333);
        let mut g_img = ProtoWriter::new();
        g_img.write_bytes(1, &g_floc.into_bytes());
        let mut g_av = ProtoWriter::new();
        g_av.write_bytes(2, &g_img.into_bytes()); // largeImage fallback
        let mut g_ex = ProtoWriter::new();
        g_ex.write_int32(1, 3); // EXPEERTYPE_CHANNEL
        g_ex.write_int32(2, 2); // PEERIDENTITY_LEGAL
        let mut g_nick = ProtoWriter::new();
        g_nick.write_string(1, "bale_news");

        let mut grp = ProtoWriter::new();
        grp.write_int32(1, 9001);
        grp.write_int64(2, 444555);
        grp.write_string(3, "کانال رسمی بله");
        grp.write_bytes(4, &g_av.into_bytes());
        grp.write_int32(15, 1); // GROUPTYPE_CHANNEL
        grp.write_bytes(17, &g_nick.into_bytes());
        grp.write_int32_value(20, 425000);
        grp.write_bytes(37, &g_ex.into_bytes());

        let decoded_g = decode_group(&grp.into_bytes());
        assert_eq!(decoded_g.title, "کانال رسمی بله");
        assert_eq!(decoded_g.group_type, 1);
        assert_eq!(decoded_g.members_count, Some(425000));
        assert_eq!(decoded_g.normalized_handle(), "@bale_news");
        assert!(decoded_g.is_verified_or_official());
        let gav = decoded_g.avatar.expect("group avatar should decode");
        assert_eq!(gav.file_id, 777111);
    }

    #[test]
    fn decodes_all_bale_message_variants_and_forwards() {
        // 1. TemplateMessage { 1: generalMessage(TextMessage), 3: btnList }
        let mut inner_tm = ProtoWriter::new();
        inner_tm.write_string(1, "کد ورود شما: 48291");
        let mut general_msg = ProtoWriter::new();
        general_msg.write_bytes(15, &inner_tm.into_bytes());
        let mut btn = ProtoWriter::new();
        btn.write_string(1, "کپی کد");
        let mut tpl = ProtoWriter::new();
        tpl.write_bytes(1, &general_msg.into_bytes());
        tpl.write_bytes(3, &btn.into_bytes());
        let mut msg_tpl = ProtoWriter::new();
        msg_tpl.write_bytes(13, &tpl.into_bytes());
        let (txt, _) = decode_message_content(&msg_tpl.into_bytes());
        assert!(txt.contains("کد ورود شما: 48291"));
        assert!(txt.contains("کپی کد"));

        // 2. PollMessage { 1: question, 2: options }
        let mut opt1 = ProtoWriter::new();
        opt1.write_int32(1, 1);
        opt1.write_string(2, "گزینه اول");
        let mut poll = ProtoWriter::new();
        poll.write_string(1, "نسخه جدید چطور است؟");
        poll.write_bytes(2, &opt1.into_bytes());
        let mut msg_poll = ProtoWriter::new();
        msg_poll.write_bytes(29, &poll.into_bytes());
        let (ptxt, _) = decode_message_content(&msg_poll.into_bytes());
        assert!(ptxt.contains("نسخه جدید چطور است؟"));
        assert!(ptxt.contains("گزینه اول"));

        // 3. BankMessage { 1: BankEx { 1: BankMoneyTransfer } }
        let mut desc_sv = ProtoWriter::new();
        desc_sv.write_string(1, "بابت خرید");
        let mut xfer = ProtoWriter::new();
        xfer.write_int64(3, 500_000);
        xfer.write_bytes(6, &desc_sv.into_bytes());
        let mut bank_ex = ProtoWriter::new();
        bank_ex.write_bytes(1, &xfer.into_bytes());
        let mut bank = ProtoWriter::new();
        bank.write_bytes(1, &bank_ex.into_bytes());
        let mut msg_bank = ProtoWriter::new();
        msg_bank.write_bytes(1, &bank.into_bytes());
        let (btxt, _) = decode_message_content(&msg_bank.into_bytes());
        assert!(btxt.contains("500000"));
        assert!(btxt.contains("بابت خرید"));

        // 4. ServiceMessage { 2: ext { 5: changedTitle } }
        let mut chg_title = ProtoWriter::new();
        chg_title.write_string(1, "گروه جدید");
        let mut svc_ext = ProtoWriter::new();
        svc_ext.write_bytes(5, &chg_title.into_bytes());
        let mut svc = ProtoWriter::new();
        svc.write_bytes(2, &svc_ext.into_bytes());
        let mut msg_svc = ProtoWriter::new();
        msg_svc.write_bytes(11, &svc.into_bytes());
        let (stxt, _) = decode_message_content(&msg_svc.into_bytes());
        assert!(stxt.contains("گروه جدید"));

        // 5. JsonMessage { 1: rawJson }
        let mut json_msg = ProtoWriter::new();
        json_msg.write_string(1, r#"{"dataType":"location","lat":35.6892}"#);
        let mut msg_json = ProtoWriter::new();
        msg_json.write_bytes(7, &json_msg.into_bytes());
        let (jtxt, _) = decode_message_content(&msg_json.into_bytes());
        assert!(jtxt.contains("موقعیت مکانی"));

        // 6. Forwarded message encoded as EmptyMessage (5) + QuotedMessage (8)
        let mut msg_empty = ProtoWriter::new();
        msg_empty.write_tag(5, 2);
        msg_empty.write_varint(0);

        let mut fwd_tm = ProtoWriter::new();
        fwd_tm.write_string(1, "متن پیام بازنشری واقعی");
        let mut fwd_content = ProtoWriter::new();
        fwd_content.write_bytes(15, &fwd_tm.into_bytes());
        let mut quoted = ProtoWriter::new();
        quoted.write_bytes(5, &fwd_content.into_bytes());

        let mut hist_msg = ProtoWriter::new();
        hist_msg.write_int32(1, 42);
        hist_msg.write_int64(2, 999);
        hist_msg.write_int64(3, 1_700_000_000_000);
        hist_msg.write_bytes(4, &msg_empty.into_bytes());
        hist_msg.write_bytes(8, &quoted.into_bytes());

        let mut resp = ProtoWriter::new();
        resp.write_bytes(1, &hist_msg.into_bytes());
        let (msgs, _) = decode_load_history_response(&resp.into_bytes());
        assert_eq!(msgs.len(), 1);
        assert!(msgs[0].text.contains("متن پیام بازنشری واقعی"));
    }

    #[test]
    fn voice_mime_normalizes_opus_and_history_pagination_encodes_date() {
        let mut voice_ex = ProtoWriter::new();
        voice_ex.write_int32(1, 18);
        let mut doc_ext = ProtoWriter::new();
        doc_ext.write_bytes(3, &voice_ex.into_bytes());
        let mut doc = ProtoWriter::new();
        doc.write_int64(1, 111222);
        doc.write_int64(2, 333444);
        doc.write_int32(3, 4096);
        doc.write_string(5, "audio/opus");
        doc.write_bytes(7, &doc_ext.into_bytes());

        let (cap, media) = decode_media_struct(&doc.into_bytes());
        assert_eq!(cap, "");
        assert_eq!(media.kind, "voice");
        assert_eq!(media.mime_type, "audio/ogg");
        assert_eq!(media.duration_secs, Some(18));

        let req = encode_load_history_at(1, 500, 99, 1_700_000_000_000, 50);
        let mut pr = ProtoReader::new(&req);
        let mut saw_date = None;
        let mut saw_limit = None;
        while let Ok(Some((f, v))) = pr.next_field() {
            match (f, v) {
                (2, ProtoField::Varint(n)) => saw_date = Some(n as i64),
                (5, ProtoField::Varint(n)) => saw_limit = Some(n as i32),
                _ => {}
            }
        }
        assert_eq!(saw_date, Some(1_700_000_000_000));
        assert_eq!(saw_limit, Some(50));
    }

    #[test]
    fn meet_protos_roundtrip_cleanly() {
        // Test StartCall request encoding (field 6 = liveKitCall)
        let req = encode_start_call_req(1, 12345, 99887766, 555111, true);
        let mut r = ProtoReader::new(&req);
        let mut got_video = false;
        let mut got_peer_id = 0;
        while let Ok(Some((f, v))) = r.next_field() {
            if f == 6 {
                if let ProtoField::Bytes(lk) = v {
                    let mut lr = ProtoReader::new(lk);
                    while let Ok(Some((lf, lv))) = lr.next_field() {
                        match (lf, lv) {
                            (1, ProtoField::Bytes(p)) => {
                                let (_, pid, _) = decode_peer_struct(p);
                                got_peer_id = pid;
                            }
                            (3, ProtoField::Varint(b)) => got_video = b != 0,
                            _ => {}
                        }
                    }
                }
            }
        }
        assert_eq!(got_peer_id, 12345);
        assert!(got_video);

        // Test decoding GroupCall response (used by StartGroupCall & GenerateCallLink)
        let mut gc = ProtoWriter::new();
        gc.write_int64(1, 777888999);
        gc.write_string(2, "bale-room-abc");
        gc.write_string(3, "eyJhbGciOi.lk.tok");
        gc.write_string_value(4, "wss://meet.bale.ai");
        gc.write_bool(5, true);
        gc.write_int32(11, 2);
        gc.write_string(12, "https://meet.bale.ai/abc-xyz");
        gc.write_string(16, "جلسه تیمی بله");
        let mut outer = ProtoWriter::new();
        outer.write_bytes(1, &gc.into_bytes());

        let parsed = decode_group_call_response(&outer.into_bytes());
        assert_eq!(parsed.id, 777888999);
        assert_eq!(parsed.room, "bale-room-abc");
        assert_eq!(parsed.token, "eyJhbGciOi.lk.tok");
        assert_eq!(parsed.url, "wss://meet.bale.ai");
        assert_eq!(parsed.link, "https://meet.bale.ai/abc-xyz");
        assert_eq!(parsed.title, "جلسه تیمی بله");
        assert!(parsed.video);
        assert_eq!(parsed.mode, 2);
    }
}

#[derive(Debug, Clone, Default)]
pub struct DecodedCallInfo {
    pub id: i64,
    pub room: String,
    pub token: String,
    pub url: String,
    pub video: bool,
    pub link: String,
    pub title: String,
    pub mode: i32,
    pub create_date: i64,
    pub peer_type: i32,
    pub peer_id: i32,
}

#[derive(Debug, Clone, Default)]
pub struct DecodedCallLog {
    pub call_id: i64,
    pub peer_type: i32,
    pub peer_id: i32,
    pub initiator_id: i32,
    pub duration: i64,
    pub start_date: i64,
    pub creation_date: i64,
    pub title: String,
    pub link: String,
    pub is_group: bool,
    pub is_public: bool,
}

pub fn decode_peer_struct(bytes: &[u8]) -> (i32, i32, i64) {
    let mut pt = 0i32;
    let mut pid = 0i32;
    let mut hash = 0i64;
    let mut r = ProtoReader::new(bytes);
    while let Ok(Some((f, v))) = r.next_field() {
        match (f, v) {
            (1, ProtoField::Varint(n)) => pt = n as i32,
            (2, ProtoField::Varint(n)) => pid = n as i32,
            (3, ProtoField::Varint(n)) => hash = n as i64,
            _ => {}
        }
    }
    (pt, pid, hash)
}

pub fn encode_peer_short(peer_type: i32, peer_id: i32) -> Vec<u8> {
    let mut w = ProtoWriter::new();
    w.write_int32(1, peer_type);
    w.write_int32(2, peer_id);
    w.into_bytes()
}

pub fn encode_start_call_req(
    peer_type: i32,
    peer_id: i32,
    access_hash: i64,
    rid: i64,
    video: bool,
) -> Vec<u8> {
    let mut lk = ProtoWriter::new();
    lk.write_bytes(1, &encode_peer(peer_type, peer_id, access_hash));
    lk.write_int64(2, rid);
    lk.write_bool(3, video);
    lk.write_bool_value(4, true);

    let mut w = ProtoWriter::new();
    w.write_bytes(6, &lk.into_bytes());
    w.into_bytes()
}

pub fn encode_start_group_call_req(
    peer_type: i32,
    peer_id: i32,
    rid: i64,
    video: bool,
    mode: i32,
) -> Vec<u8> {
    let mut w = ProtoWriter::new();
    w.write_bytes(1, &encode_peer_short(peer_type, peer_id));
    w.write_int64(2, rid);
    w.write_bool(3, video);
    w.write_int32(4, mode);
    w.into_bytes()
}

pub fn encode_join_group_call_req(call_id: i64, display_name: &str) -> Vec<u8> {
    let mut w = ProtoWriter::new();
    w.write_int64(1, call_id);
    if !display_name.trim().is_empty() {
        w.write_string_value(2, display_name.trim());
    }
    w.into_bytes()
}

pub fn encode_leave_group_call_req(call_id: i64, end: bool) -> Vec<u8> {
    let mut w = ProtoWriter::new();
    w.write_int64(1, call_id);
    w.write_bool(2, end);
    w.into_bytes()
}

pub fn encode_discard_call_req(call_id: i64, duration: i32, reason: i32) -> Vec<u8> {
    let mut w = ProtoWriter::new();
    w.write_int64(1, call_id);
    w.write_int32(2, duration);
    w.write_int32(3, reason);
    w.write_int32(4, 1);
    w.into_bytes()
}

pub fn encode_generate_call_link_req(is_public: bool, call_id: Option<i64>) -> Vec<u8> {
    let mut w = ProtoWriter::new();
    w.write_bool(1, is_public);
    if let Some(cid) = call_id {
        w.write_int64_value(2, cid);
    }
    w.into_bytes()
}

pub fn encode_get_call_link_details_req(session: &str) -> Vec<u8> {
    let mut w = ProtoWriter::new();
    w.write_string(1, session);
    w.into_bytes()
}

pub fn encode_get_group_call_req(peer_type: i32, peer_id: i32) -> Vec<u8> {
    let mut w = ProtoWriter::new();
    w.write_bytes(1, &encode_peer_short(peer_type, peer_id));
    w.into_bytes()
}

pub fn encode_get_call_logs_req(page_number: i64, page_size: i64) -> Vec<u8> {
    let mut w = ProtoWriter::new();
    w.write_int64_value(1, page_number);
    w.write_int64_value(2, page_size);
    w.into_bytes()
}

pub fn encode_get_ongoing_calls_req() -> Vec<u8> {
    Vec::new()
}

fn read_string_val_bytes(data: &[u8]) -> String {
    let mut r = ProtoReader::new(data);
    while let Ok(Some((f, v))) = r.next_field() {
        if f == 1 {
            if let ProtoField::Bytes(b) = v {
                return String::from_utf8_lossy(b).to_string();
            }
        }
    }
    String::new()
}

fn read_int64_val_bytes(data: &[u8]) -> i64 {
    let mut r = ProtoReader::new(data);
    while let Ok(Some((f, v))) = r.next_field() {
        if f == 1 {
            if let ProtoField::Varint(n) = v {
                return n as i64;
            }
        }
    }
    0
}

fn decode_call_inner(data: &[u8]) -> DecodedCallInfo {
    let mut out = DecodedCallInfo {
        mode: 1,
        ..Default::default()
    };
    let mut r = ProtoReader::new(data);
    while let Ok(Some((f, v))) = r.next_field() {
        match (f, v) {
            (1, ProtoField::Varint(n)) => out.id = n as i64,
            (2, ProtoField::Bytes(b)) => out.token = String::from_utf8_lossy(b).to_string(),
            (3, ProtoField::Bytes(b)) => out.room = String::from_utf8_lossy(b).to_string(),
            (4, ProtoField::Bytes(b)) => out.url = read_string_val_bytes(b),
            (5, ProtoField::Varint(n)) => out.video = n != 0,
            (6, ProtoField::Varint(n)) => out.create_date = n as i64,
            _ => {}
        }
    }
    out
}

fn decode_group_call_inner(data: &[u8]) -> DecodedCallInfo {
    let mut out = DecodedCallInfo {
        mode: 2,
        ..Default::default()
    };
    let mut r = ProtoReader::new(data);
    while let Ok(Some((f, v))) = r.next_field() {
        match (f, v) {
            (1, ProtoField::Varint(n)) => out.id = n as i64,
            (2, ProtoField::Bytes(b)) => out.room = String::from_utf8_lossy(b).to_string(),
            (3, ProtoField::Bytes(b)) => out.token = String::from_utf8_lossy(b).to_string(),
            (4, ProtoField::Bytes(b)) => out.url = read_string_val_bytes(b),
            (5, ProtoField::Varint(n)) => out.video = n != 0,
            (6, ProtoField::Bytes(b)) => out.create_date = read_int64_val_bytes(b),
            (9, ProtoField::Bytes(b)) => {
                let (pt, pid, _) = decode_peer_struct(b);
                out.peer_type = pt;
                out.peer_id = pid;
            }
            (11, ProtoField::Varint(n)) => out.mode = n as i32,
            (12, ProtoField::Bytes(b)) => out.link = String::from_utf8_lossy(b).to_string(),
            (16, ProtoField::Bytes(b)) => out.title = String::from_utf8_lossy(b).to_string(),
            _ => {}
        }
    }
    out
}

pub fn decode_start_call_response(data: &[u8]) -> DecodedCallInfo {
    let mut r = ProtoReader::new(data);
    while let Ok(Some((f, v))) = r.next_field() {
        if f == 1 {
            if let ProtoField::Bytes(b) = v {
                return decode_call_inner(b);
            }
        }
    }
    decode_call_inner(data)
}

pub fn decode_group_call_response(data: &[u8]) -> DecodedCallInfo {
    let mut r = ProtoReader::new(data);
    while let Ok(Some((f, v))) = r.next_field() {
        if f == 1 {
            if let ProtoField::Bytes(b) = v {
                return decode_group_call_inner(b);
            }
        }
    }
    decode_group_call_inner(data)
}

pub fn decode_get_ongoing_calls_response(data: &[u8]) -> Vec<DecodedCallInfo> {
    let mut list = Vec::new();
    let mut r = ProtoReader::new(data);
    while let Ok(Some((f, v))) = r.next_field() {
        if f == 1 {
            if let ProtoField::Bytes(b) = v {
                let item = decode_group_call_inner(b);
                if item.id != 0 || !item.room.is_empty() || !item.link.is_empty() {
                    list.push(item);
                }
            }
        }
    }
    list
}

pub fn decode_get_call_logs_response(data: &[u8]) -> Vec<DecodedCallLog> {
    let mut logs = Vec::new();
    let mut r = ProtoReader::new(data);
    while let Ok(Some((f, v))) = r.next_field() {
        if f == 1 {
            if let ProtoField::Bytes(b) = v {
                let mut item = DecodedCallLog::default();
                let mut ir = ProtoReader::new(b);
                while let Ok(Some((cf, cv))) = ir.next_field() {
                    match (cf, cv) {
                        (1, ProtoField::Bytes(pb)) => {
                            let (_, pid, _) = decode_peer_struct(pb);
                            item.initiator_id = pid;
                        }
                        (2, ProtoField::Bytes(pb)) => {
                            let (pt, pid, _) = decode_peer_struct(pb);
                            item.peer_type = pt;
                            item.peer_id = pid;
                        }
                        (4, ProtoField::Varint(n)) => item.duration = n as i64,
                        (5, ProtoField::Varint(n)) => item.start_date = n as i64,
                        (8, ProtoField::Bytes(_)) | (11, ProtoField::Bytes(_)) => item.is_group = true,
                        (10, ProtoField::Bytes(cb)) => item.call_id = read_int64_val_bytes(cb),
                        (12, ProtoField::Bytes(sb)) => item.title = String::from_utf8_lossy(sb).to_string(),
                        (13, ProtoField::Bytes(sb)) => item.link = String::from_utf8_lossy(sb).to_string(),
                        (14, ProtoField::Varint(n)) => item.is_public = n != 0,
                        (16, ProtoField::Varint(n)) => item.creation_date = n as i64,
                        _ => {}
                    }
                }
                if item.call_id != 0 || item.peer_id != 0 || !item.link.is_empty() {
                    logs.push(item);
                }
            }
        }
    }
    logs
}
