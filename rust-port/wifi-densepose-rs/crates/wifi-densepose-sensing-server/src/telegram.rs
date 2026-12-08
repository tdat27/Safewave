//! Telegram Fall-Alert Escalation & Interactive Confirmation Bridge.
//!
//! Coordinates:
//! - Configurable UI grace delay (`10`, `20`, or `30` seconds) before escalating an
//!   unacknowledged fall alert to relatives via `scripts/telegram_alert.py --send`.
//! - Persistent configuration (`data/telegram_config.json`) + BotFather token masking.
//! - Managed background `getUpdates` Long Polling worker (`scripts/telegram_alert.py --listen`)
//!   so tapping "✅ Đã kiểm tra" on Telegram immediately calls `POST /api/v1/fall/ack`
//!   and silences the alarm on both server and Web UI.

use std::path::{Path, PathBuf};
use serde::{Deserialize, Serialize};

pub const TELEGRAM_CONFIG_PATH: &str = "data/telegram_config.json";

/// Restrict escalation delay cleanly to supported UI values (10s, 20s, 30s).
pub fn normalize_delay_secs(secs: u64) -> u64 {
    match secs {
        0..=14 => 10,
        15..=24 => 20,
        _ => 30,
    }
}

/// Restrict notification platform cleanly to supported channels (`telegram` or `sms`).
pub fn normalize_platform(raw: &str) -> String {
    if raw.trim().eq_ignore_ascii_case("sms") {
        "sms".to_string()
    } else {
        "telegram".to_string()
    }
}

/// Read a string literal assignment (`VAR = "..."`) from `scripts/telegram_alert.py` so tokens entered
/// directly in code are recognized by the Rust escalation engine without a UI token field.
pub fn read_script_constant(script_path: &Path, key: &str) -> Option<String> {
    let content = std::fs::read_to_string(script_path).ok()?;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') || !trimmed.starts_with(key) {
            continue;
        }
        let rest = trimmed[key.len()..].trim_start();
        if !rest.starts_with('=') {
            continue;
        }
        let rhs = rest[1..].trim_start();
        let quote = rhs.chars().next()?;
        if quote != '"' && quote != '\'' {
            continue;
        }
        let inner = &rhs[1..];
        if let Some(end_idx) = inner.find(quote) {
            return Some(inner[..end_idx].trim().to_string());
        }
    }
    None
}

/// Mask a BotFather token for safe display in browser UI (`801234...XyZ9`).
pub fn mask_bot_token(token: &str) -> String {
    let t = token.trim();
    if t.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = t.chars().collect();
    if chars.len() <= 10 {
        return "*".repeat(chars.len());
    }
    let head: String = chars.iter().take(6).collect();
    let tail: String = chars.iter().skip(chars.len() - 4).collect();
    format!("{head}...{tail}")
}

/// Persisted notification integration configuration (stored on server disk).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelegramConfig {
    pub enabled: bool,
    #[serde(default = "default_platform")]
    pub platform: String,
    pub escalation_delay_secs: u64,
    #[serde(default)]
    pub bot_token: String,
    #[serde(default)]
    pub chat_id: String,
    #[serde(default = "default_person_name")]
    pub person_name: String,
    #[serde(default)]
    pub emergency_phone: String,
    #[serde(default)]
    pub maps_url: String,
}

fn default_platform() -> String {
    "telegram".to_string()
}

fn default_person_name() -> String {
    "Người giám sát".to_string()
}

impl Default for TelegramConfig {
    fn default() -> Self {
        let env_token = std::env::var("TG_BOT_TOKEN").unwrap_or_default();
        let env_chat = std::env::var("TG_CHAT_ID").unwrap_or_default();
        let env_ready = !env_token.trim().is_empty() && !env_chat.trim().is_empty();
        Self {
            enabled: env_ready,
            platform: default_platform(),
            escalation_delay_secs: 20,
            bot_token: env_token,
            chat_id: env_chat,
            person_name: default_person_name(),
            emergency_phone: String::new(),
            maps_url: String::new(),
        }
    }
}

impl TelegramConfig {
    pub fn normalized_platform(&self) -> String {
        normalize_platform(&self.platform)
    }

    pub fn script_token() -> Option<String> {
        read_script_constant(Path::new("scripts/telegram_alert.py"), "TELEGRAM_BOT_TOKEN")
            .filter(|t| !t.is_empty() && t != "DIEN_TOKEN_VAO_DAY")
    }

    pub fn has_sms_gateway() -> bool {
        if let Some(url) = read_script_constant(Path::new("scripts/telegram_alert.py"), "SMS_API_URL") {
            if !url.is_empty() {
                return true;
            }
        }
        !std::env::var("SMS_API_URL").unwrap_or_default().trim().is_empty()
    }

    pub fn resolved_token(&self) -> String {
        let t = self.bot_token.trim();
        if !t.is_empty() && t != "DIEN_TOKEN_VAO_DAY" {
            return t.to_string();
        }
        let env_tok = std::env::var("TG_BOT_TOKEN").unwrap_or_default();
        if !env_tok.trim().is_empty() && env_tok.trim() != "DIEN_TOKEN_VAO_DAY" {
            return env_tok.trim().to_string();
        }
        if let Some(code_tok) = Self::script_token() {
            return code_tok;
        }
        String::new()
    }

    pub fn resolved_chat_id(&self) -> String {
        let c = self.chat_id.trim();
        if !c.is_empty() {
            return c.to_string();
        }
        std::env::var("TG_CHAT_ID").unwrap_or_default().trim().to_string()
    }

    pub fn is_configured(&self) -> bool {
        if self.normalized_platform() == "sms" {
            return !self.emergency_phone.trim().is_empty() && Self::has_sms_gateway();
        }
        let t = self.resolved_token();
        let c = self.resolved_chat_id();
        !t.is_empty() && t != "DIEN_TOKEN_VAO_DAY" && !c.is_empty() && c != "DIEN_CHAT_ID_VAO_DAY"
    }

    pub fn load_or_default() -> Self {
        let path = Path::new(TELEGRAM_CONFIG_PATH);
        if let Ok(raw) = std::fs::read_to_string(path) {
            if let Ok(mut cfg) = serde_json::from_str::<TelegramConfig>(&raw) {
                cfg.escalation_delay_secs = normalize_delay_secs(cfg.escalation_delay_secs);
                cfg.platform = normalize_platform(&cfg.platform);
                return cfg;
            }
        }
        Self::default()
    }

    pub fn save_to_disk(&self) -> Result<(), String> {
        let path = Path::new(TELEGRAM_CONFIG_PATH);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
        }
        let body = serde_json::to_string_pretty(self).map_err(|e| format!("serialize failed: {e}"))?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, body).map_err(|e| format!("write tmp failed: {e}"))?;
        std::fs::rename(&tmp, path).map_err(|e| format!("rename failed: {e}"))?;
        Ok(())
    }

    pub fn to_public(&self) -> TelegramConfigPublic {
        let token = self.resolved_token();
        TelegramConfigPublic {
            enabled: self.enabled,
            platform: self.normalized_platform(),
            escalation_delay_secs: normalize_delay_secs(self.escalation_delay_secs),
            has_bot_token: !token.is_empty() && token != "DIEN_TOKEN_VAO_DAY",
            bot_token_masked: mask_bot_token(&token),
            has_sms_api: Self::has_sms_gateway(),
            chat_id: self.resolved_chat_id(),
            person_name: self.person_name.clone(),
            emergency_phone: self.emergency_phone.clone(),
            maps_url: self.maps_url.clone(),
        }
    }
}

/// Sanitized configuration returned to the browser UI (never leaks raw BotFather token).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelegramConfigPublic {
    pub enabled: bool,
    pub platform: String,
    pub escalation_delay_secs: u64,
    pub has_bot_token: bool,
    pub bot_token_masked: String,
    pub has_sms_api: bool,
    pub chat_id: String,
    pub person_name: String,
    pub emergency_phone: String,
    pub maps_url: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TelegramConfigUpdate {
    pub enabled: Option<bool>,
    pub platform: Option<String>,
    pub escalation_delay_secs: Option<u64>,
    pub bot_token: Option<String>,
    pub chat_id: Option<String>,
    pub person_name: Option<String>,
    pub emergency_phone: Option<String>,
    pub maps_url: Option<String>,
}

/// Real-time notification escalation status included in WebSocket & REST snapshots.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelegramAlertSnapshot {
    pub enabled: bool,
    pub platform: String,
    pub configured: bool,
    pub delay_secs: u64,
    /// "unconfigured" | "idle" | "countdown" | "sending" | "sent" | "failed"
    pub state: String,
    pub remaining_secs: Option<u64>,
    pub sent_at_ms: Option<u64>,
    pub last_message_id: Option<i64>,
    pub last_error: Option<String>,
    pub listener_running: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TelegramDispatchJob {
    pub alert_epoch_ms: u64,
}

/// Deterministic state machine deciding when an active unacknowledged fall alert escalates.
#[derive(Debug, Clone)]
pub struct TelegramEscalator {
    pub active_alert_started_ms: Option<u64>,
    pub dispatched_epoch_ms: Option<u64>,
    pub dispatch_in_flight: bool,
    pub retry_after_ms: Option<u64>,
    pub retry_count: u32,
    pub state: String,
    pub remaining_secs: Option<u64>,
    pub last_sent_ms: Option<u64>,
    pub last_message_id: Option<i64>,
    pub last_error: Option<String>,
    pub listener_running: bool,
}

impl Default for TelegramEscalator {
    fn default() -> Self {
        Self::new()
    }
}

impl TelegramEscalator {
    pub fn new() -> Self {
        Self {
            active_alert_started_ms: None,
            dispatched_epoch_ms: None,
            dispatch_in_flight: false,
            retry_after_ms: None,
            retry_count: 0,
            state: "idle".to_string(),
            remaining_secs: None,
            last_sent_ms: None,
            last_message_id: None,
            last_error: None,
            listener_running: false,
        }
    }

    pub fn tick(
        &mut self,
        cfg: &TelegramConfig,
        fall_status: &str,
        fall_triggered_at_ms: Option<u64>,
        now_ms: u64,
    ) -> Option<TelegramDispatchJob> {
        let configured = cfg.is_configured();
        let delay_secs = normalize_delay_secs(cfg.escalation_delay_secs);

        if fall_status != "alert" {
            self.active_alert_started_ms = None;
            self.dispatched_epoch_ms = None;
            self.dispatch_in_flight = false;
            self.retry_after_ms = None;
            self.retry_count = 0;
            self.remaining_secs = None;
            self.state = if cfg.enabled && configured {
                "idle".to_string()
            } else {
                "unconfigured".to_string()
            };
            return None;
        }

        if !cfg.enabled || !configured {
            self.active_alert_started_ms = None;
            self.remaining_secs = None;
            self.state = "unconfigured".to_string();
            return None;
        }

        let started_ms = *self
            .active_alert_started_ms
            .get_or_insert_with(|| fall_triggered_at_ms.unwrap_or(now_ms));

        if self.dispatched_epoch_ms == Some(started_ms) {
            self.remaining_secs = Some(0);
            if self.last_error.is_none() {
                self.state = "sent".to_string();
            } else {
                self.state = "failed".to_string();
            }
            return None;
        }

        if self.dispatch_in_flight {
            self.remaining_secs = Some(0);
            self.state = "sending".to_string();
            return None;
        }

        if let Some(wait_until) = self.retry_after_ms {
            if now_ms < wait_until {
                self.remaining_secs = Some(0);
                self.state = "failed".to_string();
                return None;
            }
        }

        let elapsed_ms = now_ms.saturating_sub(started_ms);
        let delay_ms = delay_secs.saturating_mul(1000);
        if elapsed_ms < delay_ms {
            let rem = (delay_ms - elapsed_ms).div_ceil(1000);
            self.remaining_secs = Some(rem);
            self.state = "countdown".to_string();
            None
        } else {
            self.remaining_secs = Some(0);
            self.dispatch_in_flight = true;
            self.retry_after_ms = None;
            self.state = "sending".to_string();
            Some(TelegramDispatchJob {
                alert_epoch_ms: started_ms,
            })
        }
    }

    pub fn finish_dispatch(
        &mut self,
        alert_epoch_ms: u64,
        now_ms: u64,
        result: Result<Option<i64>, String>,
    ) {
        self.dispatch_in_flight = false;
        match result {
            Ok(msg_id) => {
                self.dispatched_epoch_ms = Some(alert_epoch_ms);
                self.retry_after_ms = None;
                self.retry_count = 0;
                self.last_sent_ms = Some(now_ms);
                self.last_message_id = msg_id;
                self.last_error = None;
                if self.active_alert_started_ms == Some(alert_epoch_ms) {
                    self.state = "sent".to_string();
                }
            }
            Err(err) => {
                self.last_error = Some(err);
                self.retry_count = self.retry_count.saturating_add(1);
                if self.retry_count >= 6 {
                    self.dispatched_epoch_ms = Some(alert_epoch_ms);
                    self.retry_after_ms = None;
                } else {
                    self.retry_after_ms = Some(now_ms + 4_000);
                }
                if self.active_alert_started_ms == Some(alert_epoch_ms) {
                    self.state = "failed".to_string();
                }
            }
        }
    }

    pub fn snapshot(&self, cfg: &TelegramConfig) -> TelegramAlertSnapshot {
        let configured = cfg.is_configured();
        let effective_state = if !cfg.enabled || !configured {
            "unconfigured".to_string()
        } else {
            self.state.clone()
        };
        TelegramAlertSnapshot {
            enabled: cfg.enabled,
            platform: cfg.normalized_platform(),
            configured,
            delay_secs: normalize_delay_secs(cfg.escalation_delay_secs),
            state: effective_state,
            remaining_secs: self.remaining_secs,
            sent_at_ms: self.last_sent_ms,
            last_message_id: self.last_message_id,
            last_error: self.last_error.clone(),
            listener_running: self.listener_running,
        }
    }
}

/// Locate `scripts/telegram_alert.py` reliably regardless of launch CWD.
pub fn resolve_telegram_script_path(ui_path: &Path) -> PathBuf {
    let direct = PathBuf::from("scripts/telegram_alert.py");
    if direct.exists() {
        return direct;
    }
    if let Some(root) = ui_path.parent() {
        let candidate = root.join("scripts/telegram_alert.py");
        if candidate.exists() {
            return candidate;
        }
    }
    direct
}

#[cfg(test)]
mod tests {
    use super::*;

    fn configured_cfg(delay_secs: u64) -> TelegramConfig {
        TelegramConfig {
            enabled: true,
            platform: "telegram".to_string(),
            escalation_delay_secs: normalize_delay_secs(delay_secs),
            bot_token: "800000000:AAFakeTokenExample123456".to_string(),
            chat_id: "123456789".to_string(),
            person_name: "Ông Nội".to_string(),
            emergency_phone: "0901234567".to_string(),
            maps_url: "https://maps.google.com/?q=10.77,106.70".to_string(),
        }
    }

    #[test]
    fn delay_normalization_supports_10_20_30_only() {
        assert_eq!(normalize_delay_secs(5), 10);
        assert_eq!(normalize_delay_secs(10), 10);
        assert_eq!(normalize_delay_secs(20), 20);
        assert_eq!(normalize_delay_secs(25), 30);
        assert_eq!(normalize_delay_secs(30), 30);
    }

    #[test]
    fn manual_cancel_before_countdown_prevents_dispatch_and_real_expiry_sends_once() {
        let cfg = configured_cfg(10);
        let mut esc = TelegramEscalator::new();

        // Alert starts at t = 1_000 -> counts down cleanly without dispatching.
        assert_eq!(esc.tick(&cfg, "alert", Some(1_000), 1_000), None);
        assert_eq!(esc.state, "countdown");
        assert_eq!(esc.remaining_secs, Some(10));

        assert_eq!(esc.tick(&cfg, "alert", Some(1_000), 6_200), None);
        assert_eq!(esc.remaining_secs, Some(5));

        // Manual Ack / False Positive resets before 10s -> never dispatches!
        assert_eq!(esc.tick(&cfg, "normal", None, 7_000), None);
        assert_eq!(esc.state, "idle");
        assert_eq!(esc.remaining_secs, None);

        // Second alert NOT cancelled -> dispatches EXACTLY ONCE after 10s.
        assert_eq!(esc.tick(&cfg, "alert", Some(20_000), 25_000), None);
        assert_eq!(esc.remaining_secs, Some(5));
        let job = esc.tick(&cfg, "alert", Some(20_000), 30_000);
        assert_eq!(job, Some(TelegramDispatchJob { alert_epoch_ms: 20_000 }));
        assert_eq!(esc.state, "sending");

        // Next tick while in flight or after finishing does NOT send a duplicate.
        assert_eq!(esc.tick(&cfg, "alert", Some(20_000), 30_200), None);
        esc.finish_dispatch(20_000, 30_300, Ok(Some(777)));
        assert_eq!(esc.state, "sent");
        assert_eq!(esc.tick(&cfg, "alert", Some(20_000), 35_000), None);

        // Remote Telegram "Đã kiểm tra" -> ack resets state cleanly back to idle.
        assert_eq!(esc.tick(&cfg, "normal", None, 36_000), None);
        assert_eq!(esc.state, "idle");
    }

    #[test]
    fn bot_token_masking_hides_middle_chars() {
        let masked = mask_bot_token("800000000:AAFakeTokenExample123456");
        assert_eq!(masked, "800000...3456");
    }

    #[test]
    fn dispatch_error_retries_after_backoff_instead_of_dropping_alert() {
        let cfg = configured_cfg(10);
        let mut esc = TelegramEscalator::new();

        let job = esc.tick(&cfg, "alert", Some(1_000), 11_000);
        assert!(job.is_some());

        esc.finish_dispatch(1_000, 11_200, Err("dns hiccup".into()));
        assert_eq!(esc.state, "failed");
        assert_eq!(esc.tick(&cfg, "alert", Some(1_000), 13_000), None);

        let retry_job = esc.tick(&cfg, "alert", Some(1_000), 15_300);
        assert_eq!(retry_job, Some(TelegramDispatchJob { alert_epoch_ms: 1_000 }));
        esc.finish_dispatch(1_000, 15_500, Ok(Some(888)));
        assert_eq!(esc.state, "sent");
    }

    #[test]
    fn web_ui_bot_token_resolves_directly_when_set() {
        let cfg = configured_cfg(20);
        assert_eq!(cfg.resolved_token(), "800000000:AAFakeTokenExample123456");
        assert!(cfg.is_configured());
        assert_eq!(cfg.to_public().bot_token_masked, "800000...3456");

        let mut empty_cfg = configured_cfg(20);
        empty_cfg.bot_token = "DIEN_TOKEN_VAO_DAY".to_string();
        assert_eq!(empty_cfg.resolved_token(), "");
        assert!(!empty_cfg.is_configured());
    }
}
