//! Minimal pure-Rust Protobuf wire codec & gRPC-Web framer for Bale's internal RPCs.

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

    pub fn write_int32(&mut self, field: u32, val: i32) {
        if val != 0 {
            self.write_tag(field, 0);
            self.write_varint(val as u64);
        }
    }

    #[allow(dead_code)]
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

    /// Encodes google.protobuf.BoolValue { value = val } as an embedded message.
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

#[allow(dead_code)]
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

/// Frames a protobuf payload into a gRPC-Web data frame: [0x00][u32 big-endian length][payload].
pub fn frame_grpc_web(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(5 + payload.len());
    out.push(0x00);
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(payload);
    out
}

/// Unframes a gRPC-Web response body, returning the data payload and optional trailer error message.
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

pub const BALE_WEB_APP_ID: i32 = 4;
pub const BALE_WEB_API_KEY: &str =
    "C28D46DC4C3A7A26564BFCC48B929086A95C93C98E789A19847BEE8627DE4E7D";

pub fn encode_start_phone_auth(
    phone_number: i64,
    device_hash: &[u8],
    device_title: &str,
) -> Vec<u8> {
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
            (1, ProtoField::Bytes(b)) => {
                out.transaction_hash = String::from_utf8_lossy(b).to_string();
            }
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
    w.write_bool_value(3, true); // isJwt = true
    w.into_bytes()
}

pub fn encode_validate_password(transaction_hash: &str, password: &str) -> Vec<u8> {
    let mut w = ProtoWriter::new();
    w.write_string(1, transaction_hash);
    w.write_string(2, password);
    w.write_bool_value(3, true); // isJwt = true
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
}
