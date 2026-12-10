//! Pure-Rust Protobuf wire codec, gRPC-Web framer, and Bale WebSocket Envelope codec.
#![allow(dead_code)]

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

pub fn decode_ws_server_frame(frame: &[u8]) -> Option<(u32, Vec<u8>)> {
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
                    return Some((seq, resp));
                }
            }
        }
    }
    None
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

pub fn encode_load_history(peer_type: i32, peer_id: i32, access_hash: i64, limit: i32) -> Vec<u8> {
    let mut w = ProtoWriter::new();
    w.write_bytes(1, &encode_peer(peer_type, peer_id, access_hash));
    w.write_int64_always(2, -1);
    w.write_int32(4, 2);
    w.write_int32(5, limit);
    w.into_bytes()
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

#[derive(Debug, Clone, Default)]
pub struct DecodedEntity {
    pub id: i32,
    pub access_hash: i64,
    pub title: String,
    pub is_bot: bool,
    pub group_type: i32,
}

#[derive(Debug, Clone, Default)]
pub struct DecodedDialog {
    pub peer_type: i32,
    pub peer_id: i32,
    pub access_hash: i64,
    pub unread_count: i32,
    pub date: i64,
    pub last_text: String,
}

#[derive(Debug, Clone, Default)]
pub struct DecodedHistoryMsg {
    pub sender_uid: i32,
    pub rid: i64,
    pub date: i64,
    pub text: String,
}

fn decode_message_text(msg_bytes: &[u8]) -> String {
    let mut r = ProtoReader::new(msg_bytes);
    while let Ok(Some((f, v))) = r.next_field() {
        match (f, v) {
            (15, ProtoField::Bytes(tm)) => {
                let mut tr = ProtoReader::new(tm);
                while let Ok(Some((tf, tv))) = tr.next_field() {
                    if tf == 1 {
                        if let ProtoField::Bytes(b) = tv {
                            return String::from_utf8_lossy(b).to_string();
                        }
                    }
                }
            }
            (30, ProtoField::Bytes(ltm)) => {
                let mut tr = ProtoReader::new(ltm);
                while let Ok(Some((tf, tv))) = tr.next_field() {
                    if tf == 1 {
                        if let ProtoField::Bytes(b) = tv {
                            return String::from_utf8_lossy(b).to_string();
                        }
                    }
                }
            }
            (4, ProtoField::Bytes(_)) => return "[فایل / رسانه]".to_string(),
            (12, ProtoField::Bytes(_)) | (24, ProtoField::Bytes(_)) => return "[استیکر]".to_string(),
            (11, ProtoField::Bytes(_)) => return "[پیام سیستمی]".to_string(),
            _ => {}
        }
    }
    "[پیام]".to_string()
}

fn decode_user(bytes: &[u8]) -> DecodedEntity {
    let mut e = DecodedEntity::default();
    let mut r = ProtoReader::new(bytes);
    while let Ok(Some((f, v))) = r.next_field() {
        match (f, v) {
            (1, ProtoField::Varint(id)) => e.id = id as i32,
            (2, ProtoField::Varint(h)) => e.access_hash = h as i64,
            (3, ProtoField::Bytes(b)) => e.title = String::from_utf8_lossy(b).to_string(),
            (7, ProtoField::Bytes(b)) => {
                let mut br = ProtoReader::new(b);
                if let Ok(Some((1, ProtoField::Varint(bv)))) = br.next_field() {
                    e.is_bot = bv != 0;
                }
            }
            _ => {}
        }
    }
    e
}

fn decode_group(bytes: &[u8]) -> DecodedEntity {
    let mut e = DecodedEntity::default();
    let mut r = ProtoReader::new(bytes);
    while let Ok(Some((f, v))) = r.next_field() {
        match (f, v) {
            (1, ProtoField::Varint(id)) => e.id = id as i32,
            (2, ProtoField::Varint(h)) => e.access_hash = h as i64,
            (3, ProtoField::Bytes(b)) => e.title = String::from_utf8_lossy(b).to_string(),
            (15, ProtoField::Varint(gt)) => e.group_type = gt as i32,
            _ => {}
        }
    }
    e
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
                        (6, ProtoField::Varint(dt)) => d.date = dt as i64,
                        (7, ProtoField::Bytes(mb)) => d.last_text = decode_message_text(mb),
                        _ => {}
                    }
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
                let mut hr = ProtoReader::new(hb);
                while let Ok(Some((hf, hv))) = hr.next_field() {
                    match (hf, hv) {
                        (1, ProtoField::Varint(u)) => hm.sender_uid = u as i32,
                        (2, ProtoField::Varint(rid)) => hm.rid = rid as i64,
                        (3, ProtoField::Varint(dt)) => hm.date = dt as i64,
                        (4, ProtoField::Bytes(mb)) => hm.text = decode_message_text(mb),
                        _ => {}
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

        let (seq, resp) = decode_ws_server_frame(&frame.into_bytes()).unwrap();
        assert_eq!(seq, 7);
        assert_eq!(resp, req);
    }
}
