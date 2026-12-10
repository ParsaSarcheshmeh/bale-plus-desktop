use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppPreferences {
    pub accent_color: String,
    pub wallpaper: String, // "clean" | "pattern" | "lines" | "mint"
    pub font_size: u8,
    pub bubble_radius: u8,
    pub compact_mode: bool,
    pub auto_load_media: bool,
    pub send_on_enter: bool,
    pub sound_enabled: bool,
}

impl Default for AppPreferences {
    fn default() -> Self {
        Self {
            accent_color: "#00a884".to_string(),
            wallpaper: "clean".to_string(),
            font_size: 14,
            bubble_radius: 16,
            compact_mode: false,
            auto_load_media: true,
            send_on_enter: true,
            sound_enabled: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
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
    pub prefs: AppPreferences,
}

impl Default for StoredSession {
    fn default() -> Self {
        Self {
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
            prefs: AppPreferences::default(),
        }
    }
}

fn config_dir() -> Result<PathBuf, String> {
    let base = dirs::config_dir().ok_or_else(|| "Cannot determine config directory".to_string())?;
    Ok(base.join("bale-client-privacy"))
}

pub fn media_cache_dir() -> Result<PathBuf, String> {
    let base = dirs::cache_dir().unwrap_or_else(std::env::temp_dir);
    let dir = base.join("bale-client-media");
    fs::create_dir_all(&dir).map_err(|e| format!("Failed creating cache dir: {e}"))?;
    Ok(dir)
}

fn session_path() -> Result<PathBuf, String> {
    Ok(config_dir()?.join("session.json"))
}

pub fn load_session() -> StoredSession {
    let Ok(path) = session_path() else {
        return StoredSession::default();
    };
    let Ok(raw) = fs::read_to_string(&path) else {
        return StoredSession::default();
    };
    let mut s: StoredSession = serde_json::from_str(&raw).unwrap_or_default();
    if s.device_hash_hex.is_empty() {
        s.device_hash_hex = generate_anon_device_hash();
    }
    s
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
    if let Ok(cache) = media_cache_dir() {
        if cache.exists() {
            let _ = fs::remove_dir_all(&cache);
        }
    }
    Ok(())
}

pub fn generate_anon_device_hash() -> String {
    let bytes: [u8; 32] = rand::random();
    hex::encode(bytes)
}
