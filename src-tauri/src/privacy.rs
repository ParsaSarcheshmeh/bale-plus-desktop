use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::Mutex;
use url::Url;

/// Domains explicitly allowed for core Bale messaging transport only.
pub const ALLOWED_BALE_HOSTS: &[&str] = &[
    "next-ws.bale.ai",
    "beta-ws.bale.ai",
    "maviz-ws.bale.ai",
    "web.bale.ai",
    "meet.bale.ai",
    "bale.ai",
    "assets.bale.ai",
    "tapi.bale.ai",
    "ble.ir",
    "cdn.ir",
];

/// Telemetry, analytics, crash-reporting, and ad SDK hosts observed in Bale Web
/// and blocked unconditionally by this client.
pub const BLOCKED_TELEMETRY_HOSTS: &[&str] = &[
    "www.googletagmanager.com",
    "googletagmanager.com",
    "www.google-analytics.com",
    "google-analytics.com",
    "analytics.google.com",
    "firebase.googleapis.com",
    "firebaseinstallations.googleapis.com",
    "firebaselogging-pa.googleapis.com",
    "firebaseremoteconfig.googleapis.com",
    "najva-1104.firebaseio.com",
    "sentry.hamravesh.com",
    "sentry.io",
    "fetch.adivery.com",
    "adivery.com",
    "flags.ble.ir",
];

/// Internal Bale RPC services used strictly for telemetry/analytics/performance reporting.
pub const BLOCKED_BALE_RPCS: &[&str] = &[
    "bale.fanoos.v1.fanoos",
    "bale.report.v1.Report",
    "bale.feedback.v1.FeedBack",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlockedEvent {
    pub timestamp: String,
    pub target: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrivacySnapshot {
    pub blocked_count: u64,
    pub allowed_count: u64,
    pub allowed_hosts: Vec<String>,
    pub blocked_hosts: Vec<String>,
    pub blocked_rpcs: Vec<String>,
    pub recent_blocks: Vec<BlockedEvent>,
    pub ghost_mode: bool,
    pub strip_fingerprints: bool,
}

pub struct PrivacyFirewall {
    blocked_count: Mutex<u64>,
    allowed_count: Mutex<u64>,
    recent_blocks: Mutex<VecDeque<BlockedEvent>>,
    ghost_mode: Mutex<bool>,
    strip_fingerprints: Mutex<bool>,
}

impl Default for PrivacyFirewall {
    fn default() -> Self {
        Self::new()
    }
}

impl PrivacyFirewall {
    pub fn new() -> Self {
        Self {
            blocked_count: Mutex::new(0),
            allowed_count: Mutex::new(0),
            recent_blocks: Mutex::new(VecDeque::with_capacity(40)),
            ghost_mode: Mutex::new(true),
            strip_fingerprints: Mutex::new(true),
        }
    }

    pub fn set_ghost_mode(&self, enabled: bool) {
        if let Ok(mut g) = self.ghost_mode.lock() {
            *g = enabled;
        }
    }

    pub fn is_ghost_mode(&self) -> bool {
        self.ghost_mode.lock().map(|g| *g).unwrap_or(true)
    }

    pub fn set_strip_fingerprints(&self, enabled: bool) {
        if let Ok(mut s) = self.strip_fingerprints.lock() {
            *s = enabled;
        }
    }

    pub fn is_strip_fingerprints(&self) -> bool {
        self.strip_fingerprints.lock().map(|s| *s).unwrap_or(true)
    }

    fn record_block(&self, target: &str, reason: &str) {
        if let Ok(mut c) = self.blocked_count.lock() {
            *c += 1;
        }
        if let Ok(mut q) = self.recent_blocks.lock() {
            if q.len() >= 40 {
                q.pop_back();
            }
            q.push_front(BlockedEvent {
                timestamp: Utc::now().format("%H:%M:%S").to_string(),
                target: target.to_string(),
                reason: reason.to_string(),
            });
        }
    }

    fn record_allow(&self) {
        if let Ok(mut c) = self.allowed_count.lock() {
            *c += 1;
        }
    }

    /// Validates an outbound HTTP/HTTPS/WS/WSS URL against the telemetry blocklist and strict allowlist.
    pub fn check_url(&self, raw_url: &str) -> Result<Url, String> {
        let parsed = Url::parse(raw_url).map_err(|e| format!("Invalid URL: {e}"))?;
        match parsed.scheme() {
            "https" | "wss" => {}
            other => {
                self.record_block(raw_url, "Insecure scheme blocked");
                return Err(format!("Blocked non-TLS scheme: {other}"));
            }
        }

        let host = parsed
            .host_str()
            .ok_or_else(|| "URL missing host".to_string())?
            .to_ascii_lowercase();

        if is_host_in_list(&host, BLOCKED_TELEMETRY_HOSTS) {
            self.record_block(&host, "Telemetry / analytics host blocked");
            return Err(format!("PrivacyFirewall blocked telemetry host: {host}"));
        }

        if !is_host_in_list(&host, ALLOWED_BALE_HOSTS) {
            self.record_block(&host, "Host not on Bale allowlist");
            return Err(format!(
                "PrivacyFirewall blocked non-allowlisted host: {host}"
            ));
        }

        self.record_allow();
        Ok(parsed)
    }

    /// Validates an RPC service/method path before serializing or sending it to Bale.
    pub fn check_rpc(&self, service_path: &str) -> Result<(), String> {
        let normalized = service_path.trim_start_matches('/');
        for blocked in BLOCKED_BALE_RPCS {
            if normalized.starts_with(blocked) {
                self.record_block(normalized, "Bale telemetry RPC blocked");
                return Err(format!(
                    "PrivacyFirewall blocked telemetry RPC: {normalized}"
                ));
            }
        }
        Ok(())
    }

    /// Records a simulated or UI-side blocked telemetry probe (e.g. if web assets attempt tracking).
    pub fn record_telemetry_probe(&self, target: &str, reason: &str) {
        self.record_block(target, reason);
    }

    pub fn snapshot(&self) -> PrivacySnapshot {
        let blocked_count = self.blocked_count.lock().map(|c| *c).unwrap_or(0);
        let allowed_count = self.allowed_count.lock().map(|c| *c).unwrap_or(0);
        let recent_blocks = self
            .recent_blocks
            .lock()
            .map(|q| q.iter().cloned().collect())
            .unwrap_or_default();

        PrivacySnapshot {
            blocked_count,
            allowed_count,
            allowed_hosts: ALLOWED_BALE_HOSTS.iter().map(|s| s.to_string()).collect(),
            blocked_hosts: BLOCKED_TELEMETRY_HOSTS
                .iter()
                .map(|s| s.to_string())
                .collect(),
            blocked_rpcs: BLOCKED_BALE_RPCS.iter().map(|s| s.to_string()).collect(),
            recent_blocks,
            ghost_mode: self.is_ghost_mode(),
            strip_fingerprints: self.is_strip_fingerprints(),
        }
    }
}

fn is_host_in_list(host: &str, list: &[&str]) -> bool {
    list.iter().any(|entry| {
        let e = entry.to_ascii_lowercase();
        host == e || host.ends_with(&format!(".{e}"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_core_bale_endpoints() {
        let fw = PrivacyFirewall::new();
        assert!(fw
            .check_url("https://next-ws.bale.ai/bale.auth.v1.Auth/StartPhoneAuth")
            .is_ok());
        assert!(fw.check_url("wss://next-ws.bale.ai/ws/").is_ok());
        assert!(fw.check_url("https://tapi.bale.ai/bot123/getMe").is_ok());
        assert!(fw.check_url("https://nasim.ble.ir/file/12345").is_ok());
    }

    #[test]
    fn blocks_bale_telemetry_and_trackers() {
        let fw = PrivacyFirewall::new();
        assert!(fw.check_url("https://sentry.hamravesh.com/api/1/envelope/").is_err());
        assert!(fw.check_url("https://www.googletagmanager.com/gtm.js").is_err());
        assert!(fw.check_url("https://fetch.adivery.com/v1/ad").is_err());
        assert!(fw.check_url("https://flags.ble.ir/api/features").is_err());
        assert!(fw.check_url("https://najva-1104.firebaseio.com/data.json").is_err());
        assert!(fw.check_rpc("/bale.fanoos.v1.fanoos/SendBatch").is_err());
        assert!(fw.check_rpc("/bale.auth.v1.Auth/StartPhoneAuth").is_ok());
        assert_eq!(fw.snapshot().blocked_count, 6);
    }

    #[test]
    fn blocks_unlisted_and_insecure_hosts() {
        let fw = PrivacyFirewall::new();
        assert!(fw.check_url("http://next-ws.bale.ai/test").is_err());
        assert!(fw.check_url("https://evil.example.com/collect").is_err());
    }
}
