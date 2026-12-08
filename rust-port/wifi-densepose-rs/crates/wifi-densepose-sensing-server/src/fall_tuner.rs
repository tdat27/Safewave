//! Fall Detection Replay Engine, Session Manifest & Parameter Tuner (Hướng 1).
//!
//! Zero-duplication design:
//! - Replays `.jsonl` CSI recordings (`raw_csi_frame` or legacy `sensing_update` + `edge_vitals`)
//!   through the exact `MultiNodeAnalyzer` + `FallEngine` pipeline used at runtime.
//! - Uses strict session/day-level holdout splits (never random per-frame splitting) to prevent
//!   temporal data leakage across adjacent frames.
//! - Sweeps `FallTuningParams` (`impact_thresh`, immobility thresholds, `sensitivity_scale`,
//!   `room_walking_shield`, confirmation timings) with heavy false-positive penalties, and
//!   persists optimal parameters + `sensitivity_scale` state to `data/fall_params.json`.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::multinode::{
    EdgeVitalsInfo, FallEngine, FallEvalMetrics, FallEvaluationSummary, FallParamsFile,
    FallTickInput, FallTuningParams, MultiNodeAnalyzer, RoomConfig,
};

pub fn resolve_data_dir() -> PathBuf {
    if Path::new("data").exists() {
        PathBuf::from("data")
    } else if Path::new("../../data").exists() {
        PathBuf::from("../../data")
    } else {
        PathBuf::from("data")
    }
}

pub fn recordings_dir() -> PathBuf {
    resolve_data_dir().join("recordings")
}

pub fn fall_manifest_path_in(rec_dir: &Path) -> PathBuf {
    rec_dir.join("fall_manifest.json")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FallSessionMeta {
    pub session_id: String,
    pub file_name: String,
    pub path: String,
    /// Canonical label: "fall" | "walking" | "sitting" | "plop_sit" | "bend" | "lie_down" | "empty" | "non_fall"
    pub label: String,
    pub is_fall: bool,
    /// Session-level split: "train" | "test" | "ignore"
    pub split: String,
    pub day: String,
    pub notes: String,
    pub duration_secs: f64,
    pub frame_count: usize,
    pub size_bytes: u64,
    pub has_raw_csi: bool,
    pub label_inferred: bool,
}

impl Default for FallSessionMeta {
    fn default() -> Self {
        Self {
            session_id: String::new(),
            file_name: String::new(),
            path: String::new(),
            label: "non_fall".into(),
            is_fall: false,
            split: "train".into(),
            day: String::new(),
            notes: String::new(),
            duration_secs: 0.0,
            frame_count: 0,
            size_bytes: 0,
            has_raw_csi: false,
            label_inferred: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct FallManifestFile {
    pub version: u32,
    pub sessions: BTreeMap<String, FallSessionMeta>,
}

pub fn canonical_fall_label(raw: &str) -> (&'static str, bool) {
    let s = raw.trim().to_ascii_lowercase();
    if s.contains("non_fall") || s.contains("other") {
        ("non_fall", false)
    } else if s.contains("fall") || s.contains("nga") || s.contains("té") || s == "tp" || s == "1" {
        ("fall", true)
    } else if s.contains("plop") || s.contains("phich") || s.contains("sit_fast") {
        ("plop_sit", false)
    } else if s.contains("bend") || s.contains("cui") || s.contains("nhat") || s.contains("pickup") {
        ("bend", false)
    } else if s.contains("lie") || s.contains("nam") || s.contains("bed") || s.contains("giuong") {
        ("lie_down", false)
    } else if s.contains("walk") || s.contains("di_bo") || s.contains("di ") {
        ("walking", false)
    } else if s.contains("sit") || s.contains("ngoi") {
        ("sitting", false)
    } else if s.contains("empty") || s.contains("trong") {
        ("empty", false)
    } else {
        ("non_fall", false)
    }
}

pub fn canonical_split(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "test" | "eval" | "holdout" => "test",
        "ignore" | "skip" => "ignore",
        _ => "train",
    }
}

pub fn load_manifest(rec_dir: &Path) -> FallManifestFile {
    let path = fall_manifest_path_in(rec_dir);
    if let Ok(raw) = std::fs::read_to_string(&path) {
        if let Ok(m) = serde_json::from_str::<FallManifestFile>(&raw) {
            return m;
        }
    }
    FallManifestFile {
        version: 1,
        sessions: BTreeMap::new(),
    }
}

pub fn save_manifest(rec_dir: &Path, manifest: &FallManifestFile) -> Result<(), String> {
    std::fs::create_dir_all(rec_dir).map_err(|e| format!("create recordings dir failed: {e}"))?;
    let path = fall_manifest_path_in(rec_dir);
    let json = serde_json::to_string_pretty(manifest)
        .map_err(|e| format!("serialize fall_manifest failed: {e}"))?;
    std::fs::write(path, json).map_err(|e| format!("write fall_manifest failed: {e}"))
}

pub fn upsert_session_label(
    rec_dir: &Path,
    session_id: &str,
    label_raw: &str,
    split_raw: &str,
    day: Option<&str>,
    notes: Option<&str>,
) -> Result<FallSessionMeta, String> {
    let safe_id = Path::new(session_id)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .trim_end_matches(".jsonl");
    if safe_id.is_empty() {
        return Err("invalid session_id".into());
    }
    let mut manifest = load_manifest(rec_dir);
    let (label, is_fall) = canonical_fall_label(label_raw);
    let split = canonical_split(split_raw);

    let mut entry = manifest
        .sessions
        .get(safe_id)
        .cloned()
        .unwrap_or_else(|| FallSessionMeta {
            session_id: safe_id.to_string(),
            file_name: format!("{safe_id}.jsonl"),
            path: rec_dir.join(format!("{safe_id}.jsonl")).display().to_string(),
            ..Default::default()
        });
    entry.label = label.to_string();
    entry.is_fall = is_fall;
    entry.split = split.to_string();
    entry.label_inferred = false;
    if let Some(d) = day {
        if !d.trim().is_empty() {
            entry.day = d.trim().to_string();
        }
    }
    if let Some(n) = notes {
        entry.notes = n.trim().to_string();
    }
    if entry.day.is_empty() {
        let fpath = rec_dir.join(format!("{safe_id}.jsonl"));
        if let Ok(meta) = std::fs::metadata(&fpath) {
            entry.day = format_mtime_day(&meta);
        }
    }
    manifest.version = 1;
    manifest.sessions.insert(safe_id.to_string(), entry.clone());
    save_manifest(rec_dir, &manifest)?;
    Ok(entry)
}

fn format_mtime_day(meta: &std::fs::Metadata) -> String {
    if let Ok(modified) = meta.modified() {
        let dt: chrono::DateTime<chrono::Utc> = modified.into();
        dt.format("%Y-%m-%d").to_string()
    } else {
        chrono::Utc::now().format("%Y-%m-%d").to_string()
    }
}

pub fn discover_fall_sessions(rec_dir: &Path) -> Vec<FallSessionMeta> {
    let manifest = load_manifest(rec_dir);
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(rec_dir) else {
        return out;
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("jsonl"))
        .collect();
    paths.sort();

    for path in paths {
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let meta_fs = std::fs::metadata(&path).ok();
        let size_bytes = meta_fs.as_ref().map(|m| m.len()).unwrap_or(0);
        let default_day = meta_fs
            .as_ref()
            .map(format_mtime_day)
            .unwrap_or_else(|| chrono::Utc::now().format("%Y-%m-%d").to_string());
        let (frame_count, duration_secs, has_raw_csi, first_day) = inspect_jsonl_quick(&path);

        let mut item = if let Some(saved) = manifest.sessions.get(stem) {
            saved.clone()
        } else {
            let (label, is_fall) = canonical_fall_label(stem);
            FallSessionMeta {
                session_id: stem.to_string(),
                file_name: format!("{stem}.jsonl"),
                path: path.display().to_string(),
                label: label.to_string(),
                is_fall,
                split: "train".into(),
                day: first_day.clone().unwrap_or_else(|| default_day.clone()),
                notes: String::new(),
                duration_secs,
                frame_count,
                size_bytes,
                has_raw_csi,
                label_inferred: true,
            }
        };
        item.session_id = stem.to_string();
        item.file_name = format!("{stem}.jsonl");
        item.path = path.display().to_string();
        item.duration_secs = duration_secs;
        item.frame_count = frame_count;
        item.size_bytes = size_bytes;
        item.has_raw_csi = has_raw_csi;
        if item.day.is_empty() {
            item.day = first_day.unwrap_or(default_day);
        }
        out.push(item);
    }
    out
}

fn inspect_jsonl_quick(path: &Path) -> (usize, f64, bool, Option<String>) {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return (0, 0.0, false, None);
    };
    let mut lines = 0usize;
    let mut t_first: Option<u64> = None;
    let mut t_last: Option<u64> = None;
    let mut has_raw = false;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        lines += 1;
        let Ok(v) = serde_json::from_str::<serde_json::Value>(trimmed) else {
            continue;
        };
        if v.get("type").and_then(|t| t.as_str()) == Some("raw_csi_frame") {
            has_raw = true;
        }
        if let Some(ts) = extract_ts_ms(&v) {
            if t_first.is_none() {
                t_first = Some(ts);
            }
            t_last = Some(ts);
        }
    }
    let dur = match (t_first, t_last) {
        (Some(a), Some(b)) if b >= a => ((b - a) as f64) / 1000.0,
        _ => 0.0,
    };
    let day = t_first.and_then(|ms| {
        if ms > 1_000_000_000_000 {
            chrono::DateTime::<chrono::Utc>::from_timestamp_millis(ms as i64)
                .map(|dt| dt.format("%Y-%m-%d").to_string())
        } else {
            None
        }
    });
    (lines, (dur * 100.0).round() / 100.0, has_raw, day)
}

fn extract_ts_ms(v: &serde_json::Value) -> Option<u64> {
    if let Some(ts_ms) = v.get("ts_ms").and_then(|x| x.as_u64()) {
        return Some(ts_ms);
    }
    if let Some(ts_f) = v.get("timestamp").and_then(|x| x.as_f64()) {
        if ts_f.is_finite() && ts_f > 0.0 {
            return Some((ts_f * 1000.0).round() as u64);
        }
    }
    None
}

// ── Unified Replay Event Representation ─────────────────────────────────────

#[derive(Debug, Clone)]
pub enum ReplayEvent {
    CsiFrame {
        ts_ms: u64,
        ip: String,
        source_addr: String,
        node_id: u8,
        rssi: i8,
        noise_floor: i8,
        amplitudes: Vec<f64>,
        phases: Vec<f64>,
        sequence: Option<u32>,
    },
    EdgeVitals {
        ip: String,
        source_addr: String,
        info: EdgeVitalsInfo,
    },
}

#[derive(Debug, Clone)]
pub struct ParsedRecording {
    pub meta: FallSessionMeta,
    pub replay_mode: &'static str,
    pub start_ms: u64,
    pub end_ms: u64,
    pub events: Vec<ReplayEvent>,
}

pub fn load_recording_events(meta: &FallSessionMeta) -> Result<ParsedRecording, String> {
    let raw = std::fs::read_to_string(&meta.path)
        .map_err(|e| format!("cannot read {}: {e}", meta.path))?;

    let mut raw_csi_events = Vec::new();
    let mut legacy_events = Vec::new();
    let mut has_raw_csi = false;
    let mut last_ts_ms: u64 = 0;

    // Deduplication state for legacy 30 Hz `sensing_update` snapshots so unchanged held buffers
    // don't masquerade as 3x packet rate during replay.
    let mut prev_node_sig: HashMap<u8, (Option<u64>, i64, Vec<f64>)> = HashMap::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(trimmed) else {
            continue;
        };
        let msg_type = v.get("type").and_then(|x| x.as_str()).unwrap_or("");
        if let Some(ts) = extract_ts_ms(&v) {
            last_ts_ms = last_ts_ms.max(ts);
        }
        let cur_ts = if last_ts_ms > 0 { last_ts_ms } else { 1_000 };

        if msg_type == "raw_csi_frame" {
            has_raw_csi = true;
            let node_id = v.get("node_id").and_then(|x| x.as_u64()).unwrap_or(1) as u8;
            let ip = v
                .get("ip")
                .and_then(|x| x.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| format!("192.168.110.{}", node_id));
            let source_addr = v
                .get("source_addr")
                .and_then(|x| x.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| format!("{ip}:5005"));
            let rssi = v.get("rssi").and_then(|x| x.as_i64()).unwrap_or(-55).clamp(-127, 0) as i8;
            let noise_floor = v
                .get("noise_floor")
                .and_then(|x| x.as_i64())
                .unwrap_or(-95)
                .clamp(-127, 0) as i8;
            let amplitudes: Vec<f64> = v
                .get("amplitudes")
                .and_then(|x| x.as_array())
                .map(|arr| arr.iter().filter_map(|f| f.as_f64()).collect())
                .unwrap_or_default();
            let phases: Vec<f64> = v
                .get("phases")
                .and_then(|x| x.as_array())
                .map(|arr| arr.iter().filter_map(|f| f.as_f64()).collect())
                .unwrap_or_default();
            let sequence = v.get("sequence").and_then(|x| x.as_u64()).map(|s| s as u32);
            if !amplitudes.is_empty() {
                raw_csi_events.push(ReplayEvent::CsiFrame {
                    ts_ms: cur_ts,
                    ip,
                    source_addr,
                    node_id,
                    rssi,
                    noise_floor,
                    amplitudes,
                    phases,
                    sequence,
                });
            }
        } else if msg_type == "edge_vitals" {
            let node_id = v.get("node_id").and_then(|x| x.as_u64()).unwrap_or(1) as u8;
            let source_addr = v
                .get("source_addr")
                .and_then(|x| x.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| format!("192.168.110.{}:5005", node_id));
            let ip = v
                .get("ip")
                .and_then(|x| x.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| {
                    source_addr
                        .split(':')
                        .next()
                        .unwrap_or("127.0.0.1")
                        .to_string()
                });
            let info = EdgeVitalsInfo {
                node_id,
                presence: v.get("presence").and_then(|x| x.as_bool()).unwrap_or(false),
                fall_detected: v
                    .get("fall_detected")
                    .and_then(|x| x.as_bool())
                    .unwrap_or(false),
                motion: v.get("motion").and_then(|x| x.as_bool()).unwrap_or(false),
                breathing_rate_bpm: v
                    .get("breathing_rate_bpm")
                    .and_then(|x| x.as_f64())
                    .unwrap_or(0.0),
                heartrate_bpm: v
                    .get("heartrate_bpm")
                    .and_then(|x| x.as_f64())
                    .unwrap_or(0.0),
                rssi: v.get("rssi").and_then(|x| x.as_i64()).unwrap_or(-55).clamp(-127, 0) as i8,
                n_persons: v.get("n_persons").and_then(|x| x.as_u64()).unwrap_or(0) as u8,
                motion_energy: v
                    .get("motion_energy")
                    .and_then(|x| x.as_f64())
                    .unwrap_or(0.0) as f32,
                presence_score: v
                    .get("presence_score")
                    .and_then(|x| x.as_f64())
                    .unwrap_or(0.0) as f32,
                timestamp_ms: v.get("timestamp_ms").and_then(|x| x.as_u64()).unwrap_or(cur_ts) as u32,
                received_at_ms: cur_ts,
            };
            let ev = ReplayEvent::EdgeVitals {
                ip,
                source_addr,
                info,
            };
            if has_raw_csi {
                raw_csi_events.push(ev);
            } else {
                legacy_events.push(ev);
            }
        } else if msg_type == "sensing_update" && !has_raw_csi {
            let Some(nodes) = v.get("nodes").and_then(|x| x.as_array()) else {
                continue;
            };
            for (ni, node) in nodes.iter().enumerate() {
                let node_id = node.get("node_id").and_then(|x| x.as_u64()).unwrap_or(1) as u8;
                let source_addr = node
                    .get("source_addr")
                    .and_then(|x| x.as_str())
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("192.168.110.{}:5005", node_id));
                let ip = source_addr
                    .split(':')
                    .next()
                    .unwrap_or("127.0.0.1")
                    .to_string();
                let rssi_f = node.get("rssi_dbm").and_then(|x| x.as_f64()).unwrap_or(-55.0);
                let rssi_i = (rssi_f.round() as i64).clamp(-127, 0);
                let frames_rx = node.get("frames_received").and_then(|x| x.as_u64());
                let raw_amp: Vec<f64> = node
                    .get("amplitude")
                    .and_then(|x| x.as_array())
                    .map(|arr| arr.iter().filter_map(|f| f.as_f64()).collect())
                    .unwrap_or_default();
                if raw_amp.is_empty() {
                    continue;
                }
                let changed = match prev_node_sig.get(&node_id) {
                    Some((prev_fr, prev_rssi, prev_a)) => {
                        *prev_fr != frames_rx || *prev_rssi != rssi_i || *prev_a != raw_amp
                    }
                    None => true,
                };
                if !changed {
                    continue;
                }
                prev_node_sig.insert(node_id, (frames_rx, rssi_i, raw_amp.clone()));

                // Legacy Nov 29 recordings stored L2-normalized amplitudes (~0.0..0.22 with 0.0 on nulls).
                // Scale them back into raw physical magnitude range (> 0.5 for active subcarriers)
                // so null/guard masking (`<= 0.5`) and `20*log10(a+1)` DSP behave accurately.
                let max_a = raw_amp.iter().copied().fold(0.0_f64, f64::max);
                let scaled_amp = if max_a > 0.0 && max_a <= 1.0 {
                    raw_amp.into_iter().map(|a| a * 200.0).collect()
                } else {
                    raw_amp
                };
                let phases = vec![0.0; scaled_amp.len()];
                legacy_events.push(ReplayEvent::CsiFrame {
                    ts_ms: cur_ts + (ni as u64),
                    ip,
                    source_addr,
                    node_id,
                    rssi: rssi_i as i8,
                    noise_floor: -95,
                    amplitudes: scaled_amp,
                    phases,
                    sequence: frames_rx.map(|s| s as u32),
                });
            }
        }
    }

    let (events, replay_mode) = if has_raw_csi {
        (raw_csi_events, "raw_csi")
    } else {
        (legacy_events, "legacy_sensing_update")
    };
    let mut start_ms = u64::MAX;
    let mut end_ms = 0u64;
    for ev in &events {
        let t = event_ts_ms(ev);
        start_ms = start_ms.min(t);
        end_ms = end_ms.max(t);
    }
    if start_ms == u64::MAX {
        return Err(format!("no replayable frames found in {}", meta.file_name));
    }
    Ok(ParsedRecording {
        meta: meta.clone(),
        replay_mode,
        start_ms,
        end_ms,
        events,
    })
}

fn event_ts_ms(ev: &ReplayEvent) -> u64 {
    match ev {
        ReplayEvent::CsiFrame { ts_ms, .. } => *ts_ms,
        ReplayEvent::EdgeVitals { info, .. } => info.received_at_ms,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FallReplaySessionResult {
    pub session_id: String,
    pub label: String,
    pub is_fall: bool,
    pub split: String,
    pub day: String,
    pub replay_mode: String,
    pub duration_secs: f64,
    pub frame_count: usize,
    pub triggered: bool,
    pub outcome: String,
    pub first_impact_secs: Option<f64>,
    pub first_alert_secs: Option<f64>,
    pub alert_latency_secs: Option<f64>,
    pub alert_ticks: usize,
    pub monitoring_ticks: usize,
    pub max_fused_score: f64,
    pub max_confidence: f64,
    pub alert_reason: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub trace_lines: Vec<String>,
}

/// Replay a parsed session end-to-end through a real `MultiNodeAnalyzer` + `FallEngine`.
/// Note: Always clears `sensitivity_scale` baseline overrides cleanly via `params`, does NOT
/// mutate disk files, and ticks `compute_snapshot` at 10 Hz (`100 ms`) across the recording span.
pub fn replay_recording_full(
    rec: &ParsedRecording,
    params: &FallTuningParams,
    load_room_calibration: bool,
) -> FallReplaySessionResult {
    let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::load_or_default());
    if load_room_calibration {
        analyzer.load_calibration_readonly();
    }
    analyzer.set_fall_params(params.clone(), params.sensitivity_scale);

    let mut ev_idx = 0usize;
    let n_ev = rec.events.len();
    let mut tick_ms = rec.start_ms;
    let end_ms = rec.end_ms;

    let mut first_impact_ms: Option<u64> = None;
    let mut first_alert_ms: Option<u64> = None;
    let mut alert_ticks = 0usize;
    let mut monitoring_ticks = 0usize;
    let mut max_fused = 0.0_f64;
    let mut max_conf = 0.0_f64;
    let mut alert_reason: Option<String> = None;

    let mut eval_trace = Vec::new();
    while tick_ms <= end_ms + 100 {
        while ev_idx < n_ev && event_ts_ms(&rec.events[ev_idx]) <= tick_ms {
            match &rec.events[ev_idx] {
                ReplayEvent::CsiFrame {
                    ts_ms,
                    ip,
                    source_addr,
                    node_id,
                    rssi,
                    noise_floor,
                    amplitudes,
                    phases,
                    sequence,
                } => {
                    analyzer.ingest_csi_frame_with_seq(
                        ip.clone(),
                        source_addr.clone(),
                        *node_id,
                        *rssi,
                        *noise_floor,
                        amplitudes,
                        phases,
                        *sequence,
                        *ts_ms,
                    );
                }
                ReplayEvent::EdgeVitals {
                    ip,
                    source_addr,
                    info,
                } => {
                    analyzer.ingest_edge_vitals(ip.clone(), source_addr.clone(), info.clone());
                }
            }
            ev_idx += 1;
        }

        let snap = analyzer.compute_snapshot(tick_ms);
        let f = &snap.fall;
        let rel_s = (tick_ms.saturating_sub(rec.start_ms)) as f64 / 1000.0;
        let _ = &mut eval_trace;
        if f.status != "normal" || snap.nodes.iter().any(|n| n.motion_score >= 0.08 || n.db_motion_energy >= 0.35) {
            eval_trace.push(format!(
                "t={:5.2}s st={:<10} conf={:.2} fused={:.2} nodes={:?} corr={} imp={:.2} still={:.2} shift={:.2} mn={:?} | {}",
                rel_s,
                f.status,
                f.confidence,
                f.fused_score,
                f.contributing_nodes,
                f.corroboration_nodes,
                f.impact_component,
                f.stillness_component,
                f.posture_shift_component,
                snap.nodes.iter().map(|n| (n.node_id, (n.motion_score*1000.0).round()/1000.0, (n.db_motion_energy*100.0).round()/100.0, (n.static_shift*1000.0).round()/1000.0, n.rssi_dbm as i32)).collect::<Vec<_>>(),
                f.reason
            ));
        }
        max_fused = max_fused.max(f.fused_score);
        max_conf = max_conf.max(f.confidence);
        if f.status == "monitoring" {
            monitoring_ticks += 1;
            if first_impact_ms.is_none() {
                first_impact_ms = Some(tick_ms);
            }
        } else if f.status == "alert" {
            alert_ticks += 1;
            if first_impact_ms.is_none() {
                first_impact_ms = Some(tick_ms);
            }
            if first_alert_ms.is_none() {
                first_alert_ms = Some(f.triggered_at_ms.unwrap_or(tick_ms));
                alert_reason = Some(f.reason.clone());
            }
        }

        tick_ms += 100;
    }

    let triggered = first_alert_ms.is_some();
    let outcome = match (rec.meta.is_fall, triggered) {
        (true, true) => "TP",
        (false, true) => "FP",
        (false, false) => "TN",
        (true, false) => "FN",
    }
    .to_string();
    let first_impact_secs =
        first_impact_ms.map(|t| ((t.saturating_sub(rec.start_ms)) as f64 / 1000.0 * 100.0).round() / 100.0);
    let first_alert_secs =
        first_alert_ms.map(|t| ((t.saturating_sub(rec.start_ms)) as f64 / 1000.0 * 100.0).round() / 100.0);
    let alert_latency_secs = match (first_impact_ms, first_alert_ms) {
        (Some(ti), Some(ta)) if ta >= ti => Some(((ta - ti) as f64 / 1000.0 * 100.0).round() / 100.0),
        _ => None,
    };

    FallReplaySessionResult {
        session_id: rec.meta.session_id.clone(),
        label: rec.meta.label.clone(),
        is_fall: rec.meta.is_fall,
        split: rec.meta.split.clone(),
        day: rec.meta.day.clone(),
        replay_mode: rec.replay_mode.to_string(),
        duration_secs: ((rec.end_ms.saturating_sub(rec.start_ms)) as f64 / 1000.0 * 100.0).round() / 100.0,
        frame_count: rec.events.len(),
        triggered,
        outcome,
        first_impact_secs,
        first_alert_secs,
        alert_latency_secs,
        alert_ticks,
        monitoring_ticks,
        max_fused_score: (max_fused * 1000.0).round() / 1000.0,
        max_confidence: (max_conf * 1000.0).round() / 1000.0,
        alert_reason,
        trace_lines: eval_trace,
    }
}

// ── Fast Precomputed Replay Trace for Microsecond Parameter Sweeps ──────────

#[derive(Debug, Clone)]
pub struct PrecomputedFallTrace {
    pub meta: FallSessionMeta,
    pub start_ms: u64,
    pub ticks: Vec<FallTickInput>,
}

pub fn prepare_session_trace(
    rec: &ParsedRecording,
    load_room_calibration: bool,
) -> PrecomputedFallTrace {
    let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::load_or_default());
    if load_room_calibration {
        analyzer.load_calibration_readonly();
    }
    analyzer.enable_fall_input_trace();

    let mut ev_idx = 0usize;
    let n_ev = rec.events.len();
    let mut tick_ms = rec.start_ms;
    while tick_ms <= rec.end_ms + 100 {
        while ev_idx < n_ev && event_ts_ms(&rec.events[ev_idx]) <= tick_ms {
            match &rec.events[ev_idx] {
                ReplayEvent::CsiFrame {
                    ts_ms,
                    ip,
                    source_addr,
                    node_id,
                    rssi,
                    noise_floor,
                    amplitudes,
                    phases,
                    sequence,
                } => {
                    analyzer.ingest_csi_frame_with_seq(
                        ip.clone(),
                        source_addr.clone(),
                        *node_id,
                        *rssi,
                        *noise_floor,
                        amplitudes,
                        phases,
                        *sequence,
                        *ts_ms,
                    );
                }
                ReplayEvent::EdgeVitals {
                    ip,
                    source_addr,
                    info,
                } => {
                    analyzer.ingest_edge_vitals(ip.clone(), source_addr.clone(), info.clone());
                }
            }
            ev_idx += 1;
        }
        let _ = analyzer.compute_snapshot(tick_ms);
        tick_ms += 100;
    }

    PrecomputedFallTrace {
        meta: rec.meta.clone(),
        start_ms: rec.start_ms,
        ticks: analyzer.take_fall_input_trace(),
    }
}

#[derive(Debug, Clone)]
struct FastReplayEval {
    is_fall: bool,
    triggered: bool,
    monitoring_ticks: usize,
    alert_latency_secs: Option<f64>,
}

fn replay_trace_fast(trace: &PrecomputedFallTrace, params: &FallTuningParams) -> FastReplayEval {
    let mut engine = FallEngine::with_params(params.clone());
    let mut first_impact_ms: Option<u64> = None;
    let mut first_alert_ms: Option<u64> = None;
    let mut monitoring_ticks = 0usize;

    for t in &trace.ticks {
        engine.check_auto_recovery_inputs(
            &t.node_inputs,
            t.max_motion,
            t.raw_presence,
            t.absent_streak,
            t.now_ms,
        );
        let f = engine.update_from_inputs(
            &t.node_inputs,
            t.estimated_zone.clone(),
            t.raw_presence,
            t.now_ms,
        );
        if f.status == "monitoring" {
            monitoring_ticks += 1;
            if first_impact_ms.is_none() {
                first_impact_ms = Some(t.now_ms);
            }
        } else if f.status == "alert" {
            if first_impact_ms.is_none() {
                first_impact_ms = Some(t.now_ms);
            }
            if first_alert_ms.is_none() {
                first_alert_ms = Some(f.triggered_at_ms.unwrap_or(t.now_ms));
            }
        }
    }
    let alert_latency_secs = match (first_impact_ms, first_alert_ms) {
        (Some(ti), Some(ta)) if ta >= ti => Some((ta - ti) as f64 / 1000.0),
        _ => None,
    };
    FastReplayEval {
        is_fall: trace.meta.is_fall,
        triggered: first_alert_ms.is_some(),
        monitoring_ticks,
        alert_latency_secs,
    }
}

fn param_drift_l2(p: &FallTuningParams) -> f64 {
    let d = FallTuningParams::default();
    let terms = [
        (p.sensitivity_scale - d.sensitivity_scale) / 0.15,
        (p.impact_thresh - d.impact_thresh) / 0.02,
        (p.impact_motion_min - d.impact_motion_min) / 0.04,
        (p.impact_db_min - d.impact_db_min) / 0.25,
        (p.edge_energy_min - d.edge_energy_min) as f64 / 4.0,
        (p.still_short_motion_max - d.still_short_motion_max) / 0.02,
        (p.still_db_collapsed_max - d.still_db_collapsed_max) / 0.08,
        (p.min_still_frames as f64 - d.min_still_frames as f64) / 2.0,
        (p.max_post_quiet_ratio - d.max_post_quiet_ratio) / 0.10,
        (p.min_baseline_shift - d.min_baseline_shift) / 0.02,
        (p.confirm_elapsed_ms as f64 - d.confirm_elapsed_ms as f64) / 300.0,
        (p.room_walk_shield_ticks as f64 - d.room_walk_shield_ticks as f64) / 3.0,
        (p.room_walk_shield_motion - d.room_walk_shield_motion) / 0.02,
        (p.multi_fused_score_min - d.multi_fused_score_min) / 0.08,
    ];
    terms.iter().map(|t| t * t).sum::<f64>()
}

pub fn summarize_session_results(
    split: &str,
    results: &[FallReplaySessionResult],
    params: &FallTuningParams,
) -> FallEvalMetrics {
    let mut tp = 0usize;
    let mut fp = 0usize;
    let mut tn = 0usize;
    let mut fn_count = 0usize;
    let mut fall_sessions = 0usize;
    let mut non_fall_sessions = 0usize;
    let mut nonfall_mon = 0usize;
    let mut lats = Vec::new();

    for r in results {
        if r.is_fall {
            fall_sessions += 1;
            if r.triggered {
                tp += 1;
                if let Some(l) = r.alert_latency_secs {
                    lats.push(l);
                }
            } else {
                fn_count += 1;
            }
        } else {
            non_fall_sessions += 1;
            nonfall_mon += r.monitoring_ticks;
            if r.triggered {
                fp += 1;
            } else {
                tn += 1;
            }
        }
    }

    let precision = if tp + fp > 0 {
        tp as f64 / (tp + fp) as f64
    } else if non_fall_sessions > 0 && fp == 0 && fall_sessions == 0 {
        1.0
    } else {
        0.0
    };
    let recall = if tp + fn_count > 0 {
        tp as f64 / (tp + fn_count) as f64
    } else {
        0.0
    };
    let f1 = if precision + recall > 0.0 {
        2.0 * precision * recall / (precision + recall)
    } else {
        0.0
    };
    let mean_lat = if lats.is_empty() {
        None
    } else {
        let m = lats.iter().sum::<f64>() / lats.len() as f64;
        Some((m * 100.0).round() / 100.0)
    };
    let lat_bonus = mean_lat
        .map(|l| (1.0 - (l / 5.0).clamp(0.0, 1.0)) * 0.05)
        .unwrap_or(0.0);
    // Objective: reward TP falls (+1.0 each), heavily penalize false-positive sessions (-2.5 each),
    // penalize missed falls (-1.1 each), lightly discourage monitoring flicker and excessive drift.
    let objective = (tp as f64) * 1.0
        - (fp as f64) * 2.5
        - (fn_count as f64) * 1.1
        - 0.002 * (nonfall_mon as f64)
        - 0.015 * param_drift_l2(params)
        + lat_bonus;

    FallEvalMetrics {
        split: split.to_string(),
        total_sessions: results.len(),
        fall_sessions,
        non_fall_sessions,
        tp,
        fp,
        tn,
        fn_count,
        precision: (precision * 1000.0).round() / 1000.0,
        recall: (recall * 1000.0).round() / 1000.0,
        f1: (f1 * 1000.0).round() / 1000.0,
        mean_alert_latency_secs: mean_lat,
        objective_score: (objective * 1000.0).round() / 1000.0,
    }
}

fn score_fast_evals(evals: &[FastReplayEval], params: &FallTuningParams) -> f64 {
    let mut tp = 0usize;
    let mut fp = 0usize;
    let mut fn_count = 0usize;
    let mut nonfall_mon = 0usize;
    let mut lat_sum = 0.0_f64;
    let mut lat_n = 0usize;
    for e in evals {
        if e.is_fall {
            if e.triggered {
                tp += 1;
                if let Some(l) = e.alert_latency_secs {
                    lat_sum += l;
                    lat_n += 1;
                }
            } else {
                fn_count += 1;
            }
        } else {
            nonfall_mon += e.monitoring_ticks;
            if e.triggered {
                fp += 1;
            }
        }
    }
    let lat_bonus = if lat_n > 0 {
        let m = lat_sum / lat_n as f64;
        (1.0 - (m / 5.0).clamp(0.0, 1.0)) * 0.05
    } else {
        0.0
    };
    (tp as f64) * 1.0
        - (fp as f64) * 2.5
        - (fn_count as f64) * 1.1
        - 0.002 * (nonfall_mon as f64)
        - 0.015 * param_drift_l2(params)
        + lat_bonus
}

#[derive(Debug, Clone)]
struct XorShift64(u64);

impl XorShift64 {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / ((1u64 << 53) as f64)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FallTuneResponse {
    pub baseline_params: FallTuningParams,
    pub best_params: FallTuningParams,
    pub saved_to_disk: bool,
    pub params_path: String,
    pub evaluation: FallEvaluationSummary,
    pub train_sessions_before: Vec<FallReplaySessionResult>,
    pub train_sessions_after: Vec<FallReplaySessionResult>,
    pub test_sessions_before: Vec<FallReplaySessionResult>,
    pub test_sessions_after: Vec<FallReplaySessionResult>,
    pub warnings: Vec<String>,
}

/// Tune `FallEngine` parameters exclusively on `train` sessions using structured Grid Search +
/// deterministic Random/Coordinate Search, then verify BEFORE vs AFTER on both `train` and held-out
/// `test` sessions via full `MultiNodeAnalyzer` end-to-end replay (zero data leakage).
pub fn tune_fall_params(
    parsed_sessions: &[ParsedRecording],
    base_params: &FallTuningParams,
    max_extra_random: usize,
    load_room_calibration: bool,
    save_path: Option<&Path>,
) -> Result<FallTuneResponse, String> {
    let mut train_recs: Vec<&ParsedRecording> = Vec::new();
    let mut test_recs: Vec<&ParsedRecording> = Vec::new();
    for r in parsed_sessions {
        match r.meta.split.as_str() {
            "test" => test_recs.push(r),
            "ignore" => {}
            _ => train_recs.push(r),
        }
    }

    let mut warnings = Vec::new();
    let mut split_method = "explicit_session_split".to_string();

    if train_recs.is_empty() {
        return Err("Không có phiên nào được gắn split='train' trong data/recordings/".into());
    }
    if test_recs.is_empty() {
        let train_falls: Vec<usize> = train_recs
            .iter()
            .enumerate()
            .filter(|(_, r)| r.meta.is_fall)
            .map(|(i, _)| i)
            .collect();
        let train_nonfalls: Vec<usize> = train_recs
            .iter()
            .enumerate()
            .filter(|(_, r)| !r.meta.is_fall)
            .map(|(i, _)| i)
            .collect();
        if train_falls.len() >= 2 && train_nonfalls.len() >= 2 {
            // Automatically hold out newest fall and newest non-fall session cleanly by session!
            let hold_f = *train_falls.last().unwrap();
            let hold_nf = *train_nonfalls.last().unwrap();
            let all_ref = train_recs;
            train_recs = Vec::new();
            for (idx, rec) in all_ref.into_iter().enumerate() {
                if idx == hold_f || idx == hold_nf {
                    test_recs.push(rec);
                } else {
                    train_recs.push(rec);
                }
            }
            split_method = "auto_session_holdout_newest".to_string();
            warnings.push(
                "Chưa tách nhãn Test thủ công: tự động giữ lại phiên ngã & không-ngã mới nhất làm tập Test theo phiên."
                    .into(),
            );
        } else {
            split_method = "train_only_small_dataset".to_string();
            warnings.push(
                "Số phiên ít (< 2 ngã và < 2 không-ngã): chưa đủ tách tập Test độc lập. Hãy thu thêm các ca không phải ngã (ngồi phịch, cúi nhặt, nằm xuống) và gắn Test theo phiên/ngày."
                    .into(),
            );
        }
    }

    let has_pos = train_recs.iter().any(|r| r.meta.is_fall);
    let has_neg = train_recs.iter().any(|r| !r.meta.is_fall);
    if !has_pos {
        warnings.push("Tập Train chưa có phiên nhãn 'fall' (té ngã).".into());
    }
    if !has_neg {
        warnings.push(
            "Tập Train chưa có mẫu không phải ngã (walking/plop_sit/bend/lie_down/sitting/empty): thiếu nhóm đối chứng giảm báo nhầm."
                .into(),
        );
    }

    // Step 1: Precompute immutable DSP/RTI/presence trace ONCE per train session.
    let train_traces: Vec<PrecomputedFallTrace> = train_recs
        .iter()
        .map(|r| prepare_session_trace(r, load_room_calibration))
        .collect();

    // Step 2: Structured Grid Search over user-requested physical axes:
    // impact_thresh, still_short_motion_max + min_still_frames, sensitivity_scale, room_walking_shield, confirm_elapsed_ms
    let base_clean = base_params.sanitized();
    let mut candidates: Vec<FallTuningParams> = Vec::with_capacity(1024);
    candidates.push(FallTuningParams::default());
    candidates.push(base_clean.clone());

    let sens_grid = [0.92, 0.98, 1.00, 1.04, 1.10, 1.16];
    let impact_grid = [0.056, 0.064, 0.072, 0.082, 0.094];
    let immob_grid = [
        (0.056_f64, 7u32, 0.38_f64),
        (0.064, 6, 0.42),
        (0.074, 5, 0.48),
        (0.082, 4, 0.54),
    ];
    let shield_grid = [
        (6u32, 0.082_f64, 2_600u64, 700u64),
        (8, 0.095, 2_200, 800),
        (10, 0.110, 1_600, 950),
    ];
    let confirm_grid = [1_350u64, 1_550, 1_750];

    for &sens in &sens_grid {
        for &imp in &impact_grid {
            for &(still_m, min_sf, q_ratio) in &immob_grid {
                for &(sh_ticks, sh_mot, sh_cool, glob_cancel) in &shield_grid {
                    for &conf_ms in &confirm_grid {
                        let mut p = base_clean.clone();
                        p.sensitivity_scale = sens;
                        p.impact_thresh = imp;
                        p.still_short_motion_max = still_m;
                        p.min_still_frames = min_sf;
                        p.max_post_quiet_ratio = q_ratio;
                        p.room_walk_shield_ticks = sh_ticks;
                        p.room_walk_shield_motion = sh_mot;
                        p.room_walk_cooldown_ms = sh_cool;
                        p.global_walk_cancel_ms = glob_cancel;
                        p.confirm_elapsed_ms = conf_ms;
                        candidates.push(p.sanitized());
                    }
                }
            }
        }
    }

    let mut best_param = candidates[0].clone();
    let mut best_score = f64::NEG_INFINITY;

    for cand in &candidates {
        let evals: Vec<FastReplayEval> = train_traces
            .iter()
            .map(|tr| replay_trace_fast(tr, cand))
            .collect();
        let sc = score_fast_evals(&evals, cand);
        if sc > best_score {
            best_score = sc;
            best_param = cand.clone();
        }
    }

    // Step 3: Deterministic seeded local refinement (also sweeps impact_motion_min, impact_db_min,
    // edge_energy_min, min_baseline_shift, still_db_collapsed_max, per_node_walk_cancel_ms, multi_fused_score_min).
    let mut rng = XorShift64(0x5AFE_FA11_2026_1208);
    let mut refined_count = 0usize;
    let anchor = best_param.clone();
    for _ in 0..max_extra_random {
        let mut p = anchor.clone();
        let jitter = |r: &mut XorShift64, val: f64, span: f64| val + (r.next_f64() * 2.0 - 1.0) * span;
        p.sensitivity_scale = jitter(&mut rng, p.sensitivity_scale, 0.06);
        p.impact_thresh = jitter(&mut rng, p.impact_thresh, 0.014);
        p.impact_motion_min = jitter(&mut rng, p.impact_motion_min, 0.035);
        p.impact_db_min = jitter(&mut rng, p.impact_db_min, 0.16);
        p.edge_energy_min = jitter(&mut rng, p.edge_energy_min as f64, 2.5) as f32;
        p.still_short_motion_max = jitter(&mut rng, p.still_short_motion_max, 0.010);
        p.still_db_collapsed_max = jitter(&mut rng, p.still_db_collapsed_max, 0.04);
        p.max_post_quiet_ratio = jitter(&mut rng, p.max_post_quiet_ratio, 0.08);
        p.min_baseline_shift = jitter(&mut rng, p.min_baseline_shift, 0.015);
        p.multi_fused_score_min = jitter(&mut rng, p.multi_fused_score_min, 0.06);
        p.room_walk_shield_motion = jitter(&mut rng, p.room_walk_shield_motion, 0.015);
        let sf_delta = ((rng.next_f64() * 3.0).floor() as i32) - 1;
        p.min_still_frames = (p.min_still_frames as i32 + sf_delta).clamp(4, 9) as u32;
        let sh_delta = ((rng.next_f64() * 5.0).floor() as i32) - 2;
        p.room_walk_shield_ticks = (p.room_walk_shield_ticks as i32 + sh_delta).clamp(5, 12) as u32;
        let pn_delta = (((rng.next_f64() * 5.0).floor() as i64) - 2) * 150;
        p.per_node_walk_cancel_ms = (p.per_node_walk_cancel_ms as i64 + pn_delta).clamp(1_400, 2_500) as u64;
        let cand = p.sanitized();

        let evals: Vec<FastReplayEval> = train_traces
            .iter()
            .map(|tr| replay_trace_fast(tr, &cand))
            .collect();
        let sc = score_fast_evals(&evals, &cand);
        refined_count += 1;
        if sc > best_score {
            best_score = sc;
            best_param = cand;
        }
    }

    // Round numerical noise to readable clean decimals.
    let round4 = |x: f64| (x * 10_000.0).round() / 10_000.0;
    let round3 = |x: f64| (x * 1_000.0).round() / 1_000.0;
    best_param.sensitivity_scale = round3(best_param.sensitivity_scale);
    best_param.impact_thresh = round4(best_param.impact_thresh);
    best_param.impact_motion_min = round4(best_param.impact_motion_min);
    best_param.impact_db_min = round3(best_param.impact_db_min);
    best_param.edge_energy_min = ((best_param.edge_energy_min * 10.0).round()) / 10.0;
    best_param.still_short_motion_max = round4(best_param.still_short_motion_max);
    best_param.still_db_collapsed_max = round3(best_param.still_db_collapsed_max);
    best_param.max_post_quiet_ratio = round3(best_param.max_post_quiet_ratio);
    best_param.min_baseline_shift = round4(best_param.min_baseline_shift);
    best_param.room_walk_shield_motion = round3(best_param.room_walk_shield_motion);
    best_param.multi_fused_score_min = round3(best_param.multi_fused_score_min);

    // Step 4: Full end-to-end verification (Before vs After on Train and held-out Test).
    let train_before_res: Vec<FallReplaySessionResult> = train_recs
        .iter()
        .map(|r| replay_recording_full(r, &base_clean, load_room_calibration))
        .collect();
    let train_after_res: Vec<FallReplaySessionResult> = train_recs
        .iter()
        .map(|r| replay_recording_full(r, &best_param, load_room_calibration))
        .collect();
    let test_before_res: Vec<FallReplaySessionResult> = test_recs
        .iter()
        .map(|r| replay_recording_full(r, &base_clean, load_room_calibration))
        .collect();
    let test_after_res: Vec<FallReplaySessionResult> = test_recs
        .iter()
        .map(|r| replay_recording_full(r, &best_param, load_room_calibration))
        .collect();

    let train_before = summarize_session_results("train", &train_before_res, &base_clean);
    let train_after = summarize_session_results("train", &train_after_res, &best_param);
    let (test_before, test_after) = if test_recs.is_empty() {
        (None, None)
    } else {
        (
            Some(summarize_session_results("test", &test_before_res, &base_clean)),
            Some(summarize_session_results("test", &test_after_res, &best_param)),
        )
    };

    let evaluation = FallEvaluationSummary {
        split_method,
        candidates_evaluated: candidates.len() + refined_count,
        train_before,
        train_after,
        test_before,
        test_after,
    };

    let mut saved_to_disk = false;
    let params_path = save_path
        .map(PathBuf::from)
        .unwrap_or_else(MultiNodeAnalyzer::fall_params_path);
    if let Some(target_path) = save_path {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        if target_path.exists() {
            let _ = analyzer.load_fall_params_from_path(target_path);
        }
        let prev_fp = analyzer.export_fall_params_file().false_positives_logged;
        let prev_rec = analyzer.export_fall_params_file().auto_recovered_count;
        let file_payload = FallParamsFile {
            version: 1,
            updated_at: chrono::Utc::now().to_rfc3339(),
            tuned_source: format!(
                "replay_tuner ({} train / {} test sessions, {} candidates)",
                train_recs.len(),
                test_recs.len(),
                evaluation.candidates_evaluated
            ),
            tuned_baseline_scale: best_param.sensitivity_scale,
            false_positives_logged: prev_fp,
            auto_recovered_count: prev_rec,
            params: best_param.clone(),
            evaluation: Some(evaluation.clone()),
        };
        analyzer.apply_fall_params_file(&file_payload);
        analyzer.save_fall_params_to_path(target_path)?;
        saved_to_disk = true;
    }

    Ok(FallTuneResponse {
        baseline_params: base_clean,
        best_params: best_param,
        saved_to_disk,
        params_path: params_path.display().to_string(),
        evaluation,
        train_sessions_before: train_before_res,
        train_sessions_after: train_after_res,
        test_sessions_before: test_before_res,
        test_sessions_after: test_after_res,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_csi_vec(base_amp: f64, spread: f64, n_sub: usize) -> (Vec<f64>, Vec<f64>) {
        let amps: Vec<f64> = (0..n_sub)
            .map(|k| {
                if k == 0 || (27..=37).contains(&k) {
                    0.0
                } else {
                    (base_amp + ((k as f64) * 0.25).sin() * spread).max(4.0)
                }
            })
            .collect();
        let phases = vec![0.0; n_sub];
        (amps, phases)
    }

    fn write_raw_csi_session(dir: &Path, name: &str, is_fall: bool, strength: f64) -> PathBuf {
        use std::io::Write;
        let path = dir.join(format!("{name}.jsonl"));
        let mut f = std::fs::File::create(&path).expect("create jsonl");
        let (stand1, p0) = synthetic_csi_vec(22.0, 1.5, 64);
        let (stand2, _) = synthetic_csi_vec(20.0, 1.4, 64);
        let (walk_a, _) = synthetic_csi_vec(21.0, 3.0, 64);
        let (walk_b, _) = synthetic_csi_vec(17.5, 2.2, 64);
        let (crash1, _) = synthetic_csi_vec(14.0, 4.8 * strength, 64);
        let (floor1, _) = synthetic_csi_vec(17.0, 3.8 * strength, 64);

        let mut t = 1_796_200_000_000u64;
        let emit_csi = |f: &mut std::fs::File, ts: u64, nid: u8, rssi: i8, amp: &[f64], ph: &[f64]| {
            let line = serde_json::json!({
                "type": "raw_csi_frame",
                "ts_ms": ts,
                "ip": format!("192.168.110.{}", 10 + nid),
                "source_addr": format!("192.168.110.{}:5005", 10 + nid),
                "node_id": nid,
                "rssi": rssi,
                "noise_floor": -95,
                "amplitudes": amp,
                "phases": ph,
                "sequence": (ts / 100) as u32,
            });
            writeln!(f, "{line}").unwrap();
        };
        let emit_ev = |f: &mut std::fs::File, ts: u64, nid: u8, fall: bool, energy: f32, rssi: i8| {
            let line = serde_json::json!({
                "type": "edge_vitals",
                "ts_ms": ts,
                "ip": format!("192.168.110.{}", 10 + nid),
                "source_addr": format!("192.168.110.{}:5005", 10 + nid),
                "node_id": nid,
                "presence": true,
                "fall_detected": fall,
                "motion": true,
                "breathing_rate_bpm": 15.0,
                "heartrate_bpm": 74.0,
                "rssi": rssi,
                "n_persons": 1,
                "motion_energy": energy,
                "presence_score": 4.0,
                "timestamp_ms": ts as u32,
            });
            writeln!(f, "{line}").unwrap();
        };

        for _ in 0..30 {
            t += 100;
            emit_csi(&mut f, t, 1, -40, &stand1, &p0);
            emit_csi(&mut f, t + 10, 2, -41, &stand2, &p0);
            emit_csi(&mut f, t + 20, 3, -43, &stand2, &p0);
        }

        if is_fall {
            for k in 0..6 {
                t += 100;
                let f1 = if k % 2 == 0 { &crash1 } else { &stand1 };
                emit_csi(&mut f, t, 1, -47, f1, &p0);
                emit_csi(&mut f, t + 10, 2, -45, &stand2, &p0);
                emit_csi(&mut f, t + 20, 3, -45, &stand2, &p0);
                emit_ev(&mut f, t + 5, 1, true, (22.0 * strength) as f32, -47);
                emit_ev(&mut f, t + 15, 2, false, (15.0 * strength) as f32, -45);
            }
            for _ in 0..28 {
                t += 100;
                emit_csi(&mut f, t, 1, -49, &floor1, &p0);
                emit_csi(&mut f, t + 10, 2, -41, &stand2, &p0);
                emit_csi(&mut f, t + 20, 3, -43, &stand2, &p0);
            }
        } else {
            for step in 0..50 {
                t += 100;
                let fa = if step % 2 == 0 { &walk_a } else { &walk_b };
                let fb = if step % 3 == 0 { &walk_a } else { &stand2 };
                emit_csi(&mut f, t, 1, -39, fa, &p0);
                emit_csi(&mut f, t + 10, 2, -44, fb, &p0);
                emit_csi(&mut f, t + 20, 3, -47, &stand2, &p0);
            }
        }
        path
    }

    #[test]
    fn fast_trace_and_full_replay_agree_on_raw_csi_and_tuner_saves_params() {
        let dir = tempfile::tempdir().expect("tempdir");
        let rec_dir = dir.path();

        write_raw_csi_session(rec_dir, "train_fall_s1", true, 1.0);
        write_raw_csi_session(rec_dir, "train_walking_s1", false, 1.0);
        write_raw_csi_session(rec_dir, "test_fall_s2", true, 1.05);
        write_raw_csi_session(rec_dir, "test_plop_sit_s2", false, 1.0);

        upsert_session_label(rec_dir, "train_fall_s1", "fall", "train", Some("2026-12-08"), None).unwrap();
        upsert_session_label(rec_dir, "train_walking_s1", "walking", "train", Some("2026-12-08"), None).unwrap();
        upsert_session_label(rec_dir, "test_fall_s2", "fall", "test", Some("2026-12-09"), None).unwrap();
        upsert_session_label(rec_dir, "test_plop_sit_s2", "plop_sit", "test", Some("2026-12-09"), None).unwrap();

        let metas = discover_fall_sessions(rec_dir);
        assert_eq!(metas.len(), 4);
        let parsed: Vec<ParsedRecording> = metas
            .iter()
            .map(|m| load_recording_events(m).expect("load rec"))
            .collect();
        assert!(parsed.iter().all(|p| p.replay_mode == "raw_csi"));

        let base = FallTuningParams::default();
        for p in &parsed {
            let full = replay_recording_full(p, &base, false);
            let trace = prepare_session_trace(p, false);
            let fast = replay_trace_fast(&trace, &base);
            assert_eq!(
                full.triggered, fast.triggered,
                "full vs fast trace mismatch on {}",
                p.meta.session_id
            );
            assert_eq!(full.triggered, p.meta.is_fall, "expected accurate baseline on {}", p.meta.session_id);
        }

        let out_params = rec_dir.join("fall_params.json");
        let tuned = tune_fall_params(&parsed, &base, 40, false, Some(&out_params)).expect("tune");
        assert!(tuned.saved_to_disk);
        assert!(out_params.exists());
        assert_eq!(tuned.evaluation.split_method, "explicit_session_split");
        assert_eq!(tuned.evaluation.train_after.tp, 1);
        assert_eq!(tuned.evaluation.train_after.fp, 0);
        let test_after = tuned.evaluation.test_after.expect("test eval");
        assert_eq!(test_after.tp, 1);
        assert_eq!(test_after.fp, 0);
    }

    #[test]
    fn canonical_labels_cover_all_fall_and_non_fall_scenarios() {
        assert_eq!(canonical_fall_label("train_fall_1795929794"), ("fall", true));
        assert_eq!(canonical_fall_label("train_walking_1p_179"), ("walking", false));
        assert_eq!(canonical_fall_label("train_plop_sit_1"), ("plop_sit", false));
        assert_eq!(canonical_fall_label("train_bend_pickup"), ("bend", false));
        assert_eq!(canonical_fall_label("train_lie_down_bed"), ("lie_down", false));
        assert_eq!(canonical_fall_label("train_sitting_1p"), ("sitting", false));
        assert_eq!(canonical_fall_label("train_empty"), ("empty", false));
    }
}
