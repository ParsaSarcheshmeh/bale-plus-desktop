use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StoredSession {
    pub mode: String, // "user" | "bot" | "preview"
    pub phone: String,
    pub jwt_token: Option<String>,
    pub bot_token: Option<String>,
    pub user_id: Option<i64>,
    pub display_name: Option<String>,
    pub device_hash_hex: String,
    pub ghost_mode: bool,
    pub strip_fingerprints: bool,
    pub theme: String, // "light" | "dark"
}

fn config_dir() -> Result<PathBuf, String> {
    let base = dirs::config_dir().ok_or_else(|| "Cannot determine config directory".to_string())?;
    Ok(base.join("bale-client-privacy"))
}

fn session_path() -> Result<PathBuf, String> {
    Ok(config_dir()?.join("session.json"))
}

pub fn load_session() -> StoredSession {
    let Ok(path) = session_path() else {
        return default_session();
    };
    let Ok(raw) = fs::read_to_string(&path) else {
        return default_session();
    };
    serde_json::from_str(&raw).unwrap_or_else(|_| default_session())
}

pub fn save_session(session: &StoredSession) -> Result<(), String> {
    let dir = config_dir()?;
    fs::create_dir_all(&dir).map_err(|e| format!("Failed creating config dir: {e}"))?;
    let path = dir.join("session.json");
    let json = serde_json::to_string_pretty(session).map_err(|e| e.to_string())?;
    fs::write(&path, json).map_err(|e| format!("Failed writing session: {e}"))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = fs::Permissions::from_mode(0o600);
        let _ = fs::set_permissions(&path, perms);
    }
    Ok(())
}

pub fn wipe_all_local_data() -> Result<(), String> {
    let dir = config_dir()?;
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(|e| format!("Failed wiping local data: {e}"))?;
    }
    Ok(())
}

fn default_session() -> StoredSession {
    StoredSession {
        mode: String::new(),
        phone: String::new(),
        jwt_token: None,
        bot_token: None,
        user_id: None,
        display_name: None,
        device_hash_hex: generate_anon_device_hash(),
        ghost_mode: true,
        strip_fingerprints: true,
        theme: "light".to_string(),
    }
}

pub fn generate_anon_device_hash() -> String {
    let bytes: [u8; 32] = rand::random();
    hex::encode(bytes)
}
