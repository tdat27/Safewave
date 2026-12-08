//! WiFi-DensePose Sensing Server
//!
//! Lightweight Axum server that:
//! - Receives ESP32 CSI frames via UDP (port 5005)
//! - Processes signals using RuVector-powered wifi-densepose-signal crate
//! - Broadcasts sensing updates via WebSocket (ws://localhost:8765/ws/sensing)
//! - Serves the static UI files (port 8080)
//!
//! Replaces both ws_server.py and the Python HTTP server.

// Core runtime modules (exposed via lib.rs)
use wifi_densepose_sensing_server::{fall_tuner, multinode, stage3_ml, telegram, vital_signs};
use multinode::{
    EdgeVitalsInfo, MultiNodeAnalyzer, MultiNodeSnapshot, RoomConfig, Stage3PredictionSummary,
};

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path,
        State,
    },
    response::{Html, IntoResponse, Json, Redirect},
    routing::{delete, get, post},
    Router,
};
use clap::Parser;

use serde::{Deserialize, Serialize};
use tokio::net::UdpSocket;
use tokio::sync::{broadcast, RwLock};
use tower_http::services::ServeDir;
use tower_http::set_header::SetResponseHeaderLayer;
use axum::http::HeaderValue;
use tracing::{info, warn, debug, error};

use vital_signs::{VitalSignDetector, VitalSigns};

// ADR-022 Phase 3: Multi-BSSID pipeline integration
use wifi_densepose_wifiscan::{
    BssidRegistry, WindowsWifiPipeline,
};
use wifi_densepose_wifiscan::parse_netsh_output as parse_netsh_bssid_output;

// ── CLI ──────────────────────────────────────────────────────────────────────

#[derive(Parser, Debug)]
#[command(name = "sensing-server", about = "WiFi-DensePose sensing server")]
struct Args {
    /// HTTP port for UI and REST API
    #[arg(long, default_value = "8080")]
    http_port: u16,

    /// WebSocket port for sensing stream
    #[arg(long, default_value = "8765")]
    ws_port: u16,

    /// UDP port for ESP32 CSI frames
    #[arg(long, default_value = "5005")]
    udp_port: u16,

    /// Path to UI static files
    #[arg(long, default_value = "../../ui")]
    ui_path: PathBuf,

    /// Tick interval in milliseconds (default 100 ms = 10 fps for smooth pose animation)
    #[arg(long, default_value = "100")]
    tick_ms: u64,

    /// Bind address (default 127.0.0.1; set to 0.0.0.0 for network access)
    #[arg(long, default_value = "127.0.0.1", env = "SENSING_BIND_ADDR")]
    bind_addr: String,

    /// Data source: auto, wifi, esp32, simulate
    #[arg(long, default_value = "auto")]
    source: String,

    /// Run vital sign detection benchmark (1000 frames) and exit
    #[arg(long)]
    benchmark: bool,
}

// ── Data types ───────────────────────────────────────────────────────────────

/// ADR-018 ESP32 CSI binary frame header (20 bytes)
#[derive(Debug, Clone)]
#[allow(dead_code)]
struct Esp32Frame {
    magic: u32,
    node_id: u8,
    n_antennas: u8,
    n_subcarriers: u8,
    freq_mhz: u16,
    sequence: u32,
    rssi: i8,
    noise_floor: i8,
    amplitudes: Vec<f64>,
    phases: Vec<f64>,
}

/// Sensing update broadcast to WebSocket clients
#[derive(Debug, Clone, Serialize, Deserialize)]
struct SensingUpdate {
    #[serde(rename = "type")]
    msg_type: String,
    timestamp: f64,
    source: String,
    tick: u64,
    nodes: Vec<NodeInfo>,
    features: FeatureInfo,
    classification: ClassificationInfo,
    signal_field: SignalField,
    /// Vital sign estimates (breathing rate, heart rate, confidence).
    #[serde(skip_serializing_if = "Option::is_none")]
    vital_signs: Option<VitalSigns>,
    // ── ADR-022 Phase 3: Enhanced multi-BSSID pipeline fields ──
    /// Enhanced motion estimate from multi-BSSID pipeline.
    #[serde(skip_serializing_if = "Option::is_none")]
    enhanced_motion: Option<serde_json::Value>,
    /// Enhanced breathing estimate from multi-BSSID pipeline.
    #[serde(skip_serializing_if = "Option::is_none")]
    enhanced_breathing: Option<serde_json::Value>,
    /// Posture classification from BSSID fingerprint matching.
    #[serde(skip_serializing_if = "Option::is_none")]
    posture: Option<String>,
    /// Signal quality score from multi-BSSID quality gate [0.0, 1.0].
    #[serde(skip_serializing_if = "Option::is_none")]
    signal_quality_score: Option<f64>,
    /// Quality gate verdict: "Permit", "Warn", or "Deny".
    #[serde(skip_serializing_if = "Option::is_none")]
    quality_verdict: Option<String>,
    /// Number of BSSIDs used in the enhanced sensing cycle.
    #[serde(skip_serializing_if = "Option::is_none")]
    bssid_count: Option<usize>,
    // ── ADR-023 Phase 7-8: Model inference fields ──
    /// Pose keypoints when a trained model is loaded (x, y, z, confidence).
    #[serde(skip_serializing_if = "Option::is_none")]
    pose_keypoints: Option<Vec<[f64; 4]>>,
    /// Model status when a trained model is loaded.
    #[serde(skip_serializing_if = "Option::is_none")]
    model_status: Option<serde_json::Value>,
    // ── Multi-person detection (issue #97) ──
    /// Detected persons from WiFi sensing (multi-person support).
    #[serde(skip_serializing_if = "Option::is_none")]
    persons: Option<Vec<PersonDetection>>,
    /// Estimated person count from CSI feature heuristics (1-3 for single ESP32).
    #[serde(skip_serializing_if = "Option::is_none")]
    estimated_persons: Option<usize>,
    /// Multi-node fusion snapshot (per-node health, 2D RTI grid, localization, 3-phase fall).
    #[serde(skip_serializing_if = "Option::is_none")]
    multinode: Option<MultiNodeSnapshot>,
    /// Telegram escalation countdown & remote confirmation listener state.
    #[serde(skip_serializing_if = "Option::is_none")]
    telegram_alert: Option<telegram::TelegramAlertSnapshot>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct NodeInfo {
    node_id: u8,
    rssi_dbm: f64,
    position: [f64; 3],
    amplitude: Vec<f64>,
    subcarrier_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_addr: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    packet_rate_hz: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    frames_received: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    online: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct FeatureInfo {
    mean_rssi: f64,
    variance: f64,
    motion_band_power: f64,
    breathing_band_power: f64,
    dominant_freq_hz: f64,
    change_points: usize,
    spectral_power: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ClassificationInfo {
    motion_level: String,
    presence: bool,
    confidence: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SignalField {
    grid_size: [usize; 3],
    values: Vec<f64>,
}

/// WiFi-derived pose keypoint (17 COCO keypoints)
#[derive(Debug, Clone, Serialize, Deserialize)]
struct PoseKeypoint {
    name: String,
    x: f64,
    y: f64,
    z: f64,
    confidence: f64,
}

/// Person detection from WiFi sensing
#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersonDetection {
    id: u32,
    confidence: f64,
    keypoints: Vec<PoseKeypoint>,
    bbox: BoundingBox,
    zone: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct BoundingBox {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// Shared application state
struct AppStateInner {
    latest_update: Option<SensingUpdate>,
    rssi_history: VecDeque<f64>,
    /// Circular buffer of recent CSI amplitude vectors for temporal analysis.
    /// Each entry is the full subcarrier amplitude vector for one frame.
    /// Capacity: FRAME_HISTORY_CAPACITY frames.
    frame_history: VecDeque<Vec<f64>>,
    tick: u64,
    source: String,
    tx: broadcast::Sender<String>,
    total_detections: u64,
    start_time: std::time::Instant,
    /// Vital sign detector (processes CSI frames to estimate HR/RR).
    vital_detector: VitalSignDetector,
    /// Most recent vital sign reading for the REST endpoint.
    latest_vitals: VitalSigns,
    /// Smoothed person count (EMA) for hysteresis — prevents frame-to-frame jumping.
    smoothed_person_score: f64,
    // ── Motion smoothing & adaptive baseline (ADR-047 tuning) ────────────
    /// EMA-smoothed motion score (alpha ~0.15 for ~10 FPS → ~1s time constant).
    smoothed_motion: f64,
    /// Current classification state for hysteresis debounce.
    current_motion_level: String,
    /// How many consecutive frames the *raw* classification has agreed with a
    /// *candidate* new level.  State only changes after DEBOUNCE_FRAMES.
    debounce_counter: u32,
    /// The candidate motion level that the debounce counter is tracking.
    debounce_candidate: String,
    /// Adaptive baseline: EMA of motion score when room is "quiet" (low motion).
    /// Subtracted from raw score so slow environmental drift doesn't inflate readings.
    baseline_motion: f64,
    /// Number of frames processed so far (for baseline warm-up).
    baseline_frames: u64,
    // ── Vital signs smoothing ────────────────────────────────────────────
    /// EMA-smoothed heart rate (BPM).
    smoothed_hr: f64,
    /// EMA-smoothed breathing rate (BPM).
    smoothed_br: f64,
    /// EMA-smoothed HR confidence.
    smoothed_hr_conf: f64,
    /// EMA-smoothed BR confidence.
    smoothed_br_conf: f64,
    /// Median filter buffer for HR (last N raw values for outlier rejection).
    hr_buffer: VecDeque<f64>,
    /// Median filter buffer for BR.
    br_buffer: VecDeque<f64>,
    /// ADR-039: Latest edge vitals packet from ESP32.
    edge_vitals: Option<Esp32VitalsPacket>,
    /// ADR-040: Latest WASM output packet from ESP32.
    latest_wasm_events: Option<WasmOutputPacket>,
    // ── Recording fields ────────────────────────────────────────────────────
    /// Metadata for recorded CSI data files.
    recordings: Vec<serde_json::Value>,
    /// Whether CSI recording is currently in progress.
    recording_active: bool,
    /// When the current recording started.
    recording_start_time: Option<std::time::Instant>,
    /// ID of the current recording (used for filename).
    recording_current_id: Option<String>,
    /// Shutdown signal for the recording writer task.
    recording_stop_tx: Option<tokio::sync::watch::Sender<bool>>,
    /// Dedicated channel for raw UDP CSI/edge_vitals capture during active recording (zero WS impact).
    recording_raw_tx: Option<tokio::sync::mpsc::UnboundedSender<String>>,
    /// Stage 3 ML collector & Random Forest + Zone Classifier bundle.
    stage3_collector: stage3_ml::Stage3Collector,
    stage3_dataset_stats: stage3_ml::Stage3DatasetStats,
    stage3_model: Option<stage3_ml::Stage3ModelBundle>,
    /// Multi-node fusion, 2D RTI localization, person counting & 3-phase fall detector.
    multinode: MultiNodeAnalyzer,
    /// Telegram fall-alert config, escalation state & managed Long Polling reload signal.
    telegram_config: telegram::TelegramConfig,
    telegram_escalator: telegram::TelegramEscalator,
    telegram_script_path: PathBuf,
    telegram_server_url: String,
    telegram_reload_tx: tokio::sync::watch::Sender<u64>,
}

/// Number of frames retained in `frame_history` for temporal analysis.
/// At 500 ms ticks this covers ~50 seconds; at 100 ms ticks ~10 seconds.
const FRAME_HISTORY_CAPACITY: usize = 100;

type SharedState = Arc<RwLock<AppStateInner>>;

// ── ESP32 Edge Vitals Packet (ADR-039, magic 0xC511_0002) ────────────────────

/// Decoded vitals packet from ESP32 edge processing pipeline.
#[derive(Debug, Clone, Serialize)]
struct Esp32VitalsPacket {
    node_id: u8,
    presence: bool,
    fall_detected: bool,
    motion: bool,
    breathing_rate_bpm: f64,
    heartrate_bpm: f64,
    rssi: i8,
    n_persons: u8,
    motion_energy: f32,
    presence_score: f32,
    timestamp_ms: u32,
}

/// Parse a 32-byte edge vitals packet (magic 0xC511_0002).
fn parse_esp32_vitals(buf: &[u8]) -> Option<Esp32VitalsPacket> {
    if buf.len() < 32 {
        return None;
    }
    let magic = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
    if magic != 0xC511_0002 {
        return None;
    }

    let node_id = buf[4];
    let flags = buf[5];
    let breathing_raw = u16::from_le_bytes([buf[6], buf[7]]);
    let heartrate_raw = u32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]);
    let rssi = buf[12] as i8;
    let n_persons = buf[13];
    let motion_energy = f32::from_le_bytes([buf[16], buf[17], buf[18], buf[19]]);
    let presence_score = f32::from_le_bytes([buf[20], buf[21], buf[22], buf[23]]);
    let timestamp_ms = u32::from_le_bytes([buf[24], buf[25], buf[26], buf[27]]);

    Some(Esp32VitalsPacket {
        node_id,
        presence: (flags & 0x01) != 0,
        fall_detected: (flags & 0x02) != 0,
        motion: (flags & 0x04) != 0,
        breathing_rate_bpm: breathing_raw as f64 / 100.0,
        heartrate_bpm: heartrate_raw as f64 / 10000.0,
        rssi,
        n_persons,
        motion_energy,
        presence_score,
        timestamp_ms,
    })
}

// ── ADR-040: WASM Output Packet (magic 0xC511_0004) ───────────────────────────

/// Single WASM event (type + value).
#[derive(Debug, Clone, Serialize)]
struct WasmEvent {
    event_type: u8,
    value: f32,
}

/// Decoded WASM output packet from ESP32 Tier 3 runtime.
#[derive(Debug, Clone, Serialize)]
struct WasmOutputPacket {
    node_id: u8,
    module_id: u8,
    events: Vec<WasmEvent>,
}

/// Parse a WASM output packet (magic 0xC511_0004).
fn parse_wasm_output(buf: &[u8]) -> Option<WasmOutputPacket> {
    if buf.len() < 8 {
        return None;
    }
    let magic = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
    if magic != 0xC511_0004 {
        return None;
    }

    let node_id = buf[4];
    let module_id = buf[5];
    let event_count = u16::from_le_bytes([buf[6], buf[7]]) as usize;

    let mut events = Vec::with_capacity(event_count);
    let mut offset = 8;
    for _ in 0..event_count {
        if offset + 5 > buf.len() {
            break;
        }
        let event_type = buf[offset];
        let value = f32::from_le_bytes([
            buf[offset + 1], buf[offset + 2], buf[offset + 3], buf[offset + 4],
        ]);
        events.push(WasmEvent { event_type, value });
        offset += 5;
    }

    Some(WasmOutputPacket {
        node_id,
        module_id,
        events,
    })
}

// ── ESP32 UDP frame parser ───────────────────────────────────────────────────

fn parse_esp32_frame(buf: &[u8]) -> Option<Esp32Frame> {
    if buf.len() < 20 {
        return None;
    }

    let magic = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
    if magic != 0xC511_0001 {
        return None;
    }

    let node_id = buf[4];
    let n_antennas = buf[5];
    let n_subcarriers = buf[6];
    let freq_mhz = u32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]) as u16;
    let sequence = u32::from_le_bytes([buf[12], buf[13], buf[14], buf[15]]);
    let rssi = buf[16] as i8;
    let noise_floor = buf[17] as i8;

    let iq_start = 20;
    let n_pairs = n_antennas as usize * n_subcarriers as usize;
    let expected_len = iq_start + n_pairs * 2;

    if buf.len() < expected_len {
        return None;
    }

    let mut amplitudes = Vec::with_capacity(n_pairs);
    let mut phases = Vec::with_capacity(n_pairs);

    for k in 0..n_pairs {
        let i_val = buf[iq_start + k * 2] as i8 as f64;
        let q_val = buf[iq_start + k * 2 + 1] as i8 as f64;
        amplitudes.push((i_val * i_val + q_val * q_val).sqrt());
        phases.push(q_val.atan2(i_val));
    }

    Some(Esp32Frame {
        magic,
        node_id,
        n_antennas,
        n_subcarriers,
        freq_mhz,
        sequence,
        rssi,
        noise_floor,
        amplitudes,
        phases,
    })
}

#[cfg(test)]
mod esp32_frame_parser_tests {
    use super::parse_esp32_frame;

    #[test]
    fn reads_rssi_and_noise_floor_from_header_offsets() {
        let mut frame = vec![0; 22];
        frame[0..4].copy_from_slice(&0xC511_0001u32.to_le_bytes());
        frame[5] = 1;
        frame[6] = 1;
        frame[8..12].copy_from_slice(&2437u32.to_le_bytes());
        frame[12..16].copy_from_slice(&42u32.to_le_bytes());
        frame[16] = (-48i8) as u8;
        frame[17] = (-95i8) as u8;

        let parsed = parse_esp32_frame(&frame).expect("valid CSI frame");
        assert_eq!(parsed.freq_mhz, 2437);
        assert_eq!(parsed.sequence, 42);
        assert_eq!(parsed.rssi, -48);
        assert_eq!(parsed.noise_floor, -95);
    }
}

// ── Signal field generation ──────────────────────────────────────────────────

/// Generate a signal field that reflects where motion and signal changes are occurring.
///
/// Instead of a fixed-animation circle, this function uses the actual sensing data:
/// - `subcarrier_variances`: per-subcarrier variance computed from the frame history.
///   High-variance subcarriers indicate spatial directions where the signal is disrupted.
/// - `motion_score`: overall motion intensity [0, 1].
/// - `breathing_rate_hz`: estimated breathing rate in Hz; if > 0, adds a breathing ring.
/// - `signal_quality`: overall quality metric [0, 1] modulates field brightness.
///
/// The field grid is 20×20 cells representing a top-down view of the room.
/// Hotspots are derived from the subcarrier index (treated as an angular bin) so that
/// subcarriers with the highest variance produce peaks at the corresponding directions.
fn generate_signal_field(
    _mean_rssi: f64,
    motion_score: f64,
    breathing_rate_hz: f64,
    signal_quality: f64,
    subcarrier_variances: &[f64],
) -> SignalField {
    let grid = 20usize;
    let mut values = vec![0.0f64; grid * grid];
    let center = (grid as f64 - 1.0) / 2.0;

    // Normalise subcarrier variances to [0, 1].
    let max_var = subcarrier_variances.iter().cloned().fold(0.0f64, f64::max);
    let norm_factor = if max_var > 1e-9 { max_var } else { 1.0 };

    // For each cell, accumulate contributions from all subcarriers.
    // Each subcarrier k is assigned an angular direction proportional to its index
    // so that different subcarriers illuminate different regions of the room.
    let n_sub = subcarrier_variances.len().max(1);
    for (k, &var) in subcarrier_variances.iter().enumerate() {
        let weight = (var / norm_factor) * motion_score;
        if weight < 1e-6 {
            continue;
        }
        // Map subcarrier index to an angle across the full 2π sweep.
        let angle = (k as f64 / n_sub as f64) * 2.0 * std::f64::consts::PI;
        // Place the hotspot at a distance proportional to the weight, capped at 40% of
        // the grid radius so it stays within the room model.
        let radius = center * 0.8 * weight.sqrt();
        let hx = center + radius * angle.cos();
        let hz = center + radius * angle.sin();

        for z in 0..grid {
            for x in 0..grid {
                let dx = x as f64 - hx;
                let dz = z as f64 - hz;
                let dist2 = dx * dx + dz * dz;
                // Gaussian blob centred on the hotspot; spread scales with weight.
                let spread = (0.5 + weight * 2.0).max(0.5);
                values[z * grid + x] += weight * (-dist2 / (2.0 * spread * spread)).exp();
            }
        }
    }

    // Base radial attenuation from the router assumed at grid centre.
    for z in 0..grid {
        for x in 0..grid {
            let dx = x as f64 - center;
            let dz = z as f64 - center;
            let dist = (dx * dx + dz * dz).sqrt();
            let base = signal_quality * (-dist * 0.12).exp();
            values[z * grid + x] += base * 0.3;
        }
    }

    // Breathing ring: if a breathing rate was estimated add a faint annular highlight
    // at a radius corresponding to typical chest-wall displacement range.
    if breathing_rate_hz > 0.05 {
        let ring_r = center * 0.55;
        let ring_width = 1.8f64;
        for z in 0..grid {
            for x in 0..grid {
                let dx = x as f64 - center;
                let dz = z as f64 - center;
                let dist = (dx * dx + dz * dz).sqrt();
                let ring_val = 0.08 * (-(dist - ring_r).powi(2) / (2.0 * ring_width * ring_width)).exp();
                values[z * grid + x] += ring_val;
            }
        }
    }

    // Clamp and normalise to [0, 1].
    let field_max = values.iter().cloned().fold(0.0f64, f64::max);
    let scale = if field_max > 1e-9 { 1.0 / field_max } else { 1.0 };
    for v in &mut values {
        *v = (*v * scale).clamp(0.0, 1.0);
    }

    SignalField {
        grid_size: [grid, 1, grid],
        values,
    }
}

// ── Feature extraction from ESP32 frame ──────────────────────────────────────

/// Estimate breathing rate in Hz from the amplitude time series stored in `frame_history`.
///
/// Approach:
/// 1. Build a scalar time series by computing the mean amplitude of each historical frame.
/// 2. Run a peak-detection pass: count rising-edge zero-crossings of the de-meaned signal.
/// 3. Convert the crossing rate to Hz, clipped to the physiological range 0.1–0.5 Hz
///    (12–30 breaths/min).
///
/// For accuracy the function additionally applies a simple 3-tap Goertzel-style power
/// estimate at evenly-spaced candidate frequencies in the breathing band and returns
/// the candidate with the highest energy.
fn estimate_breathing_rate_hz(frame_history: &VecDeque<Vec<f64>>, sample_rate_hz: f64) -> f64 {
    let n = frame_history.len();
    if n < 6 {
        return 0.0;
    }

    // Build scalar time series: mean amplitude per frame.
    let series: Vec<f64> = frame_history.iter()
        .map(|amps| {
            if amps.is_empty() { 0.0 } else { amps.iter().sum::<f64>() / amps.len() as f64 }
        })
        .collect();

    let mean_s = series.iter().sum::<f64>() / n as f64;
    // De-mean.
    let detrended: Vec<f64> = series.iter().map(|x| x - mean_s).collect();

    // Goertzel power at candidate frequencies in the breathing band [0.1, 0.5] Hz.
    // We evaluate 9 candidate frequencies uniformly spaced in that band.
    let n_candidates = 9usize;
    let f_low = 0.1f64;
    let f_high = 0.5f64;
    let mut best_freq = 0.0f64;
    let mut best_power = 0.0f64;

    for i in 0..n_candidates {
        let freq = f_low + (f_high - f_low) * i as f64 / (n_candidates - 1).max(1) as f64;
        let omega = 2.0 * std::f64::consts::PI * freq / sample_rate_hz;
        let coeff = 2.0 * omega.cos();
        let mut s_prev2 = 0.0f64;
        let mut s_prev1 = 0.0f64;
        for &x in &detrended {
            let s = x + coeff * s_prev1 - s_prev2;
            s_prev2 = s_prev1;
            s_prev1 = s;
        }
        // Goertzel magnitude squared.
        let power = s_prev2 * s_prev2 + s_prev1 * s_prev1 - coeff * s_prev1 * s_prev2;
        if power > best_power {
            best_power = power;
            best_freq = freq;
        }
    }

    // Only report a breathing rate if the Goertzel energy is meaningfully above noise.
    // Threshold: power must exceed 10× the average power across all candidates.
    let avg_power = {
        let mut total = 0.0f64;
        for i in 0..n_candidates {
            let freq = f_low + (f_high - f_low) * i as f64 / (n_candidates - 1).max(1) as f64;
            let omega = 2.0 * std::f64::consts::PI * freq / sample_rate_hz;
            let coeff = 2.0 * omega.cos();
            let mut s_prev2 = 0.0f64;
            let mut s_prev1 = 0.0f64;
            for &x in &detrended {
                let s = x + coeff * s_prev1 - s_prev2;
                s_prev2 = s_prev1;
                s_prev1 = s;
            }
            total += s_prev2 * s_prev2 + s_prev1 * s_prev1 - coeff * s_prev1 * s_prev2;
        }
        total / n_candidates as f64
    };

    if best_power > avg_power * 3.0 {
        best_freq.clamp(f_low, f_high)
    } else {
        0.0
    }
}

/// Compute per-subcarrier variance across the sliding window of `frame_history`.
///
/// For each subcarrier index `k`, returns `Var[A_k]` over all stored frames.
/// This captures spatial signal variation; subcarriers whose amplitude fluctuates
/// heavily across time correspond to directions with motion.
fn compute_subcarrier_variances(frame_history: &VecDeque<Vec<f64>>, n_sub: usize) -> Vec<f64> {
    if frame_history.is_empty() || n_sub == 0 {
        return vec![0.0; n_sub];
    }

    let n_frames = frame_history.len() as f64;
    let mut means = vec![0.0f64; n_sub];
    let mut sq_means = vec![0.0f64; n_sub];

    for frame in frame_history.iter() {
        for k in 0..n_sub {
            let a = if k < frame.len() { frame[k] } else { 0.0 };
            means[k] += a;
            sq_means[k] += a * a;
        }
    }

    (0..n_sub)
        .map(|k| {
            let mean = means[k] / n_frames;
            let sq_mean = sq_means[k] / n_frames;
            (sq_mean - mean * mean).max(0.0)
        })
        .collect()
}

/// Extract features from the current ESP32 frame, enhanced with temporal context from
/// `frame_history`.
///
/// Improvements over the previous single-frame approach:
///
/// - **Variance**: computed as the mean of per-subcarrier temporal variance across the
///   sliding window, not just the intra-frame spatial variance.
/// - **Motion detection**: uses frame-to-frame temporal difference (mean L2 change
///   between the current frame and the previous frame) normalised by signal amplitude,
///   so that actual changes are detected rather than just a threshold on the current frame.
/// - **Breathing rate**: estimated via Goertzel filter bank on the 0.1–0.5 Hz band of
///   the amplitude time series.
/// - **Signal quality**: based on SNR estimate (RSSI – noise floor) and subcarrier
///   variance stability.
/// Returns (features, raw_classification, breathing_rate_hz, sub_variances, raw_motion_score).
fn extract_features_from_frame(
    frame: &Esp32Frame,
    frame_history: &VecDeque<Vec<f64>>,
    sample_rate_hz: f64,
) -> (FeatureInfo, ClassificationInfo, f64, Vec<f64>, f64) {
    let n_sub = frame.amplitudes.len().max(1);
    let n = n_sub as f64;
    let mean_amp: f64 = frame.amplitudes.iter().sum::<f64>() / n;
    let mean_rssi = frame.rssi as f64;

    // ── Intra-frame subcarrier variance (spatial spread across subcarriers) ──
    let intra_variance: f64 = frame.amplitudes.iter()
        .map(|a| (a - mean_amp).powi(2))
        .sum::<f64>() / n;

    // ── Temporal (sliding-window) per-subcarrier variance ──
    let sub_variances = compute_subcarrier_variances(frame_history, n_sub);
    let temporal_variance: f64 = if sub_variances.is_empty() {
        intra_variance
    } else {
        sub_variances.iter().sum::<f64>() / sub_variances.len() as f64
    };

    // Use the larger of intra-frame and temporal variance as the reported variance.
    let variance = intra_variance.max(temporal_variance);

    // ── Spectral power ──
    let spectral_power: f64 = frame.amplitudes.iter().map(|a| a * a).sum::<f64>() / n;

    // ── Motion band power (upper half of subcarriers, high spatial frequency) ──
    let half = frame.amplitudes.len() / 2;
    let motion_band_power = if half > 0 {
        frame.amplitudes[half..].iter()
            .map(|a| (a - mean_amp).powi(2))
            .sum::<f64>() / (frame.amplitudes.len() - half) as f64
    } else {
        0.0
    };

    // ── Breathing band power (lower half of subcarriers, low spatial frequency) ──
    let breathing_band_power = if half > 0 {
        frame.amplitudes[..half].iter()
            .map(|a| (a - mean_amp).powi(2))
            .sum::<f64>() / half as f64
    } else {
        0.0
    };

    // ── Dominant frequency via peak subcarrier index ──
    let peak_idx = frame.amplitudes.iter()
        .enumerate()
        .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(i, _)| i)
        .unwrap_or(0);
    let dominant_freq_hz = peak_idx as f64 * 0.05;

    // ── Change point detection (threshold-crossing count in current frame) ──
    let threshold = mean_amp * 1.2;
    let change_points = frame.amplitudes.windows(2)
        .filter(|w| (w[0] < threshold) != (w[1] < threshold))
        .count();

    // ── Motion score: sliding-window temporal difference ──
    // Compare current frame against the most recent historical frame.
    // The difference is normalised by the mean amplitude to be scale-invariant.
    let temporal_motion_score = if let Some(prev_frame) = frame_history.back() {
        let n_cmp = n_sub.min(prev_frame.len());
        if n_cmp > 0 {
            let diff_energy: f64 = (0..n_cmp)
                .map(|k| (frame.amplitudes[k] - prev_frame[k]).powi(2))
                .sum::<f64>() / n_cmp as f64;
            // Normalise by mean squared amplitude to get a dimensionless ratio.
            let ref_energy = mean_amp * mean_amp + 1e-9;
            (diff_energy / ref_energy).sqrt().clamp(0.0, 1.0)
        } else {
            0.0
        }
    } else {
        // No history yet — fall back to intra-frame variance-based estimate.
        (intra_variance / (mean_amp * mean_amp + 1e-9)).sqrt().clamp(0.0, 1.0)
    };

    // Blend temporal motion with variance-based motion for robustness.
    // Also factor in motion_band_power and change_points for ESP32 real-world sensitivity.
    let variance_motion = (temporal_variance / 10.0).clamp(0.0, 1.0);
    let mbp_motion = (motion_band_power / 25.0).clamp(0.0, 1.0);
    let cp_motion = (change_points as f64 / 15.0).clamp(0.0, 1.0);
    let motion_score = (temporal_motion_score * 0.4 + variance_motion * 0.2 + mbp_motion * 0.25 + cp_motion * 0.15).clamp(0.0, 1.0);

    // ── Signal quality metric ──
    // Based on estimated SNR (RSSI relative to noise floor) and subcarrier consistency.
    let snr_db = (frame.rssi as f64 - frame.noise_floor as f64).max(0.0);
    let snr_quality = (snr_db / 40.0).clamp(0.0, 1.0); // 40 dB → quality = 1.0
    // Penalise quality when temporal variance is very high (unstable signal).
    let stability = (1.0 - (temporal_variance / (mean_amp * mean_amp + 1e-9)).clamp(0.0, 1.0)).max(0.0);
    let signal_quality = (snr_quality * 0.6 + stability * 0.4).clamp(0.0, 1.0);

    // ── Breathing rate estimation ──
    let breathing_rate_hz = estimate_breathing_rate_hz(frame_history, sample_rate_hz);

    let features = FeatureInfo {
        mean_rssi,
        variance,
        motion_band_power,
        breathing_band_power,
        dominant_freq_hz,
        change_points,
        spectral_power,
    };

    // Return raw motion_score and signal_quality — classification is done by
    // `smooth_and_classify()` which has access to EMA state and hysteresis.
    let raw_classification = ClassificationInfo {
        motion_level: raw_classify(motion_score),
        presence: motion_score > 0.04,
        confidence: (0.4 + signal_quality * 0.3 + motion_score * 0.3).clamp(0.0, 1.0),
    };

    (features, raw_classification, breathing_rate_hz, sub_variances, motion_score)
}

/// Simple threshold classification (no smoothing) — used as the "raw" input.
fn raw_classify(score: f64) -> String {
    if score > 0.25 { "active".into() }
    else if score > 0.12 { "present_moving".into() }
    else if score > 0.04 { "present_still".into() }
    else { "absent".into() }
}

/// Debounce frames required before state transition (at ~10 FPS = ~0.4s).
const DEBOUNCE_FRAMES: u32 = 4;
/// EMA alpha for motion smoothing (~1s time constant at 10 FPS).
const MOTION_EMA_ALPHA: f64 = 0.15;
/// EMA alpha for slow-adapting baseline (~30s time constant at 10 FPS).
const BASELINE_EMA_ALPHA: f64 = 0.003;
/// Number of warm-up frames before baseline subtraction kicks in.
const BASELINE_WARMUP: u64 = 50;

/// Apply EMA smoothing, adaptive baseline subtraction, and hysteresis debounce
/// to the raw classification.  Mutates the smoothing state in `AppStateInner`.
fn smooth_and_classify(state: &mut AppStateInner, raw: &mut ClassificationInfo, raw_motion: f64) {
    // 1. Adaptive baseline: slowly track the "quiet room" floor.
    //    Only update baseline when raw score is below the current smoothed level
    //    (i.e. during calm periods) so walking doesn't inflate the baseline.
    state.baseline_frames += 1;
    if state.baseline_frames < BASELINE_WARMUP {
        // During warm-up, aggressively learn the baseline.
        state.baseline_motion = state.baseline_motion * 0.9 + raw_motion * 0.1;
    } else if raw_motion < state.smoothed_motion + 0.05 {
        state.baseline_motion = state.baseline_motion * (1.0 - BASELINE_EMA_ALPHA)
                              + raw_motion * BASELINE_EMA_ALPHA;
    }

    // 2. Subtract baseline and clamp.
    let adjusted = (raw_motion - state.baseline_motion * 0.7).max(0.0);

    // 3. EMA smooth the adjusted score.
    state.smoothed_motion = state.smoothed_motion * (1.0 - MOTION_EMA_ALPHA)
                          + adjusted * MOTION_EMA_ALPHA;
    let sm = state.smoothed_motion;

    // 4. Classify from smoothed score.
    let candidate = raw_classify(sm);

    // 5. Hysteresis debounce: require N consecutive frames agreeing on a new state.
    if candidate == state.current_motion_level {
        // Already in this state — reset debounce.
        state.debounce_counter = 0;
        state.debounce_candidate = candidate;
    } else if candidate == state.debounce_candidate {
        state.debounce_counter += 1;
        if state.debounce_counter >= DEBOUNCE_FRAMES {
            // Transition accepted.
            state.current_motion_level = candidate;
            state.debounce_counter = 0;
        }
    } else {
        // New candidate — restart counter.
        state.debounce_candidate = candidate;
        state.debounce_counter = 1;
    }

    // 6. Write the smoothed result back into the classification.
    raw.motion_level = state.current_motion_level.clone();
    raw.presence = sm > 0.03;
    raw.confidence = (0.4 + sm * 0.6).clamp(0.0, 1.0);
}

/// Size of the median filter window for vital signs outlier rejection.
const VITAL_MEDIAN_WINDOW: usize = 21;
/// EMA alpha for vital signs (~5s time constant at 10 FPS).
const VITAL_EMA_ALPHA: f64 = 0.02;
/// Maximum BPM jump per frame before a value is rejected as an outlier.
const HR_MAX_JUMP: f64 = 8.0;
const BR_MAX_JUMP: f64 = 2.0;
/// Minimum change from current smoothed value before EMA updates (dead-band).
/// Prevents micro-drift from creeping in.
const HR_DEAD_BAND: f64 = 2.0;
const BR_DEAD_BAND: f64 = 0.5;

/// Smooth vital signs using median-filter outlier rejection + EMA.
/// Mutates `state.smoothed_hr`, `state.smoothed_br`, etc.
/// Returns the smoothed VitalSigns to broadcast.
fn smooth_vitals(state: &mut AppStateInner, raw: &VitalSigns) -> VitalSigns {
    let raw_hr = raw.heart_rate_bpm.unwrap_or(0.0);
    let raw_br = raw.breathing_rate_bpm.unwrap_or(0.0);

    // -- Outlier rejection: skip values that jump too far from current EMA --
    let hr_ok = state.smoothed_hr < 1.0 || (raw_hr - state.smoothed_hr).abs() < HR_MAX_JUMP;
    let br_ok = state.smoothed_br < 1.0 || (raw_br - state.smoothed_br).abs() < BR_MAX_JUMP;

    // Push into buffer (only non-outlier values)
    if hr_ok && raw_hr > 0.0 {
        state.hr_buffer.push_back(raw_hr);
        if state.hr_buffer.len() > VITAL_MEDIAN_WINDOW { state.hr_buffer.pop_front(); }
    }
    if br_ok && raw_br > 0.0 {
        state.br_buffer.push_back(raw_br);
        if state.br_buffer.len() > VITAL_MEDIAN_WINDOW { state.br_buffer.pop_front(); }
    }

    // Compute trimmed mean: drop top/bottom 25% then average the middle 50%.
    // This is more stable than pure median and less noisy than raw mean.
    let trimmed_hr = trimmed_mean(&state.hr_buffer);
    let trimmed_br = trimmed_mean(&state.br_buffer);

    // EMA smooth with dead-band: only update if the trimmed mean differs
    // from the current smoothed value by more than the dead-band.
    // This prevents the display from constantly creeping by tiny amounts.
    if trimmed_hr > 0.0 {
        if state.smoothed_hr < 1.0 {
            state.smoothed_hr = trimmed_hr;
        } else if (trimmed_hr - state.smoothed_hr).abs() > HR_DEAD_BAND {
            state.smoothed_hr = state.smoothed_hr * (1.0 - VITAL_EMA_ALPHA)
                              + trimmed_hr * VITAL_EMA_ALPHA;
        }
        // else: within dead-band, hold current value
    }
    if trimmed_br > 0.0 {
        if state.smoothed_br < 1.0 {
            state.smoothed_br = trimmed_br;
        } else if (trimmed_br - state.smoothed_br).abs() > BR_DEAD_BAND {
            state.smoothed_br = state.smoothed_br * (1.0 - VITAL_EMA_ALPHA)
                              + trimmed_br * VITAL_EMA_ALPHA;
        }
    }

    // Smooth confidence
    state.smoothed_hr_conf = state.smoothed_hr_conf * 0.92 + raw.heartbeat_confidence * 0.08;
    state.smoothed_br_conf = state.smoothed_br_conf * 0.92 + raw.breathing_confidence * 0.08;

    VitalSigns {
        breathing_rate_bpm: if state.smoothed_br > 1.0 { Some(state.smoothed_br) } else { None },
        heart_rate_bpm: if state.smoothed_hr > 1.0 { Some(state.smoothed_hr) } else { None },
        breathing_confidence: state.smoothed_br_conf,
        heartbeat_confidence: state.smoothed_hr_conf,
        signal_quality: raw.signal_quality,
    }
}

/// Trimmed mean: sort, drop top/bottom 25%, average the middle 50%.
/// More robust than median (uses more data) and less noisy than raw mean.
fn trimmed_mean(buf: &VecDeque<f64>) -> f64 {
    if buf.is_empty() { return 0.0; }
    let mut sorted: Vec<f64> = buf.iter().copied().collect();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = sorted.len();
    let trim = n / 4; // drop 25% from each end
    let middle = &sorted[trim..n - trim.max(0)];
    if middle.is_empty() {
        sorted[n / 2] // fallback to median if too few samples
    } else {
        middle.iter().sum::<f64>() / middle.len() as f64
    }
}

// ── Windows WiFi RSSI collector ──────────────────────────────────────────────

/// Parse `netsh wlan show interfaces` output for RSSI and signal quality
fn parse_netsh_interfaces_output(output: &str) -> Option<(f64, f64, String)> {
    let mut rssi = None;
    let mut signal = None;
    let mut ssid = None;

    for line in output.lines() {
        let line = line.trim();
        if line.starts_with("Signal") {
            // "Signal                 : 89%"
            if let Some(pct) = line.split(':').nth(1) {
                let pct = pct.trim().trim_end_matches('%');
                if let Ok(v) = pct.parse::<f64>() {
                    signal = Some(v);
                    // Convert signal% to approximate dBm: -100 + (signal% * 0.6)
                    rssi = Some(-100.0 + v * 0.6);
                }
            }
        }
        if line.starts_with("SSID") && !line.starts_with("BSSID") {
            if let Some(s) = line.split(':').nth(1) {
                ssid = Some(s.trim().to_string());
            }
        }
    }

    match (rssi, signal, ssid) {
        (Some(r), Some(_s), Some(name)) => Some((r, _s, name)),
        (Some(r), Some(_s), None) => Some((r, _s, "Unknown".into())),
        _ => None,
    }
}

async fn windows_wifi_task(state: SharedState, tick_ms: u64) {
    let mut interval = tokio::time::interval(Duration::from_millis(tick_ms));
    let mut seq: u32 = 0;

    // ADR-022 Phase 3: Multi-BSSID pipeline state (kept across ticks)
    let mut registry = BssidRegistry::new(32, 30);
    let mut pipeline = WindowsWifiPipeline::new();

    info!(
        "Windows WiFi multi-BSSID pipeline active (tick={}ms, max_bssids=32)",
        tick_ms
    );

    loop {
        interval.tick().await;
        seq += 1;

        // ── Step 1: Run multi-BSSID scan via spawn_blocking ──────────
        // NetshBssidScanner is not Send, so we run `netsh` and parse
        // the output inside a blocking closure.
        let bssid_scan_result = tokio::task::spawn_blocking(|| {
            let output = std::process::Command::new("netsh")
                .args(["wlan", "show", "networks", "mode=bssid"])
                .output()
                .map_err(|e| format!("netsh bssid scan failed: {e}"))?;

            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                return Err(format!(
                    "netsh exited with {}: {}",
                    output.status,
                    stderr.trim()
                ));
            }

            let stdout = String::from_utf8_lossy(&output.stdout);
            parse_netsh_bssid_output(&stdout).map_err(|e| format!("parse error: {e}"))
        })
        .await;

        // Unwrap the JoinHandle result, then the inner Result.
        let observations = match bssid_scan_result {
            Ok(Ok(obs)) if !obs.is_empty() => obs,
            Ok(Ok(_empty)) => {
                debug!("Multi-BSSID scan returned 0 observations, falling back");
                windows_wifi_fallback_tick(&state, seq).await;
                continue;
            }
            Ok(Err(e)) => {
                warn!("Multi-BSSID scan error: {e}, falling back");
                windows_wifi_fallback_tick(&state, seq).await;
                continue;
            }
            Err(join_err) => {
                error!("spawn_blocking panicked: {join_err}");
                continue;
            }
        };

        let obs_count = observations.len();

        // Derive SSID from the first observation for the source label.
        let ssid = observations
            .first()
            .map(|o| o.ssid.clone())
            .unwrap_or_else(|| "Unknown".into());

        // ── Step 2: Feed observations into registry ──────────────────
        registry.update(&observations);
        let multi_ap_frame = registry.to_multi_ap_frame();

        // ── Step 3: Run enhanced pipeline ────────────────────────────
        let enhanced = pipeline.process(&multi_ap_frame);

        // ── Step 4: Build backward-compatible Esp32Frame ─────────────
        let first_rssi = observations
            .first()
            .map(|o| o.rssi_dbm)
            .unwrap_or(-80.0);
        let _first_signal_pct = observations
            .first()
            .map(|o| o.signal_pct)
            .unwrap_or(40.0);

        let frame = Esp32Frame {
            magic: 0xC511_0001,
            node_id: 0,
            n_antennas: 1,
            n_subcarriers: obs_count.min(255) as u8,
            freq_mhz: 2437,
            sequence: seq,
            rssi: first_rssi.clamp(-128.0, 127.0) as i8,
            noise_floor: -90,
            amplitudes: multi_ap_frame.amplitudes.clone(),
            phases: multi_ap_frame.phases.clone(),
        };

        // ── Step 4b: Update frame history and extract features ───────
        let mut s_write_pre = state.write().await;
        s_write_pre.frame_history.push_back(frame.amplitudes.clone());
        if s_write_pre.frame_history.len() > FRAME_HISTORY_CAPACITY {
            s_write_pre.frame_history.pop_front();
        }
        let sample_rate_hz = 1000.0 / tick_ms as f64;
        let (features, mut classification, breathing_rate_hz, sub_variances, raw_motion) =
            extract_features_from_frame(&frame, &s_write_pre.frame_history, sample_rate_hz);
        smooth_and_classify(&mut s_write_pre, &mut classification, raw_motion);
        drop(s_write_pre);

        // ── Step 5: Build enhanced fields from pipeline result ───────
        let enhanced_motion = Some(serde_json::json!({
            "score": enhanced.motion.score,
            "level": format!("{:?}", enhanced.motion.level),
            "contributing_bssids": enhanced.motion.contributing_bssids,
        }));

        let enhanced_breathing = enhanced.breathing.as_ref().map(|b| {
            serde_json::json!({
                "rate_bpm": b.rate_bpm,
                "confidence": b.confidence,
                "bssid_count": b.bssid_count,
            })
        });

        let posture_str = enhanced.posture.map(|p| format!("{p:?}"));
        let sig_quality_score = Some(enhanced.signal_quality.score);
        let verdict_str = Some(format!("{:?}", enhanced.verdict));
        let bssid_n = Some(enhanced.bssid_count);

        // ── Step 6: Update shared state ──────────────────────────────
        let mut s = state.write().await;
        s.source = format!("wifi:{ssid}");
        s.rssi_history.push_back(first_rssi);
        if s.rssi_history.len() > 60 {
            s.rssi_history.pop_front();
        }

        s.tick += 1;
        let tick = s.tick;

        let motion_score = if classification.motion_level == "active" {
            0.8
        } else if classification.motion_level == "present_still" {
            0.3
        } else {
            0.05
        };

        let raw_vitals = s.vital_detector.process_frame(&frame.amplitudes, &frame.phases);
        let vitals = smooth_vitals(&mut s, &raw_vitals);
        s.latest_vitals = vitals.clone();

        let feat_variance = features.variance;

        // Multi-person estimation with temporal smoothing (EMA α=0.15).
        let raw_score = compute_person_score(&features);
        s.smoothed_person_score = s.smoothed_person_score * 0.85 + raw_score * 0.15;
        let est_persons = if classification.presence {
            score_to_person_count(s.smoothed_person_score)
        } else {
            0
        };

        let mut update = SensingUpdate {
            msg_type: "sensing_update".to_string(),
            timestamp: chrono::Utc::now().timestamp_millis() as f64 / 1000.0,
            source: format!("wifi:{ssid}"),
            tick,
            nodes: vec![NodeInfo {
                node_id: 0,
                rssi_dbm: first_rssi,
                position: [0.0, 0.0, 0.0],
                amplitude: multi_ap_frame.amplitudes,
                subcarrier_count: obs_count,
                source_addr: None,
                packet_rate_hz: None,
                frames_received: None,
                online: Some(true),
            }],
            features,
            classification,
            signal_field: generate_signal_field(
                first_rssi, motion_score, breathing_rate_hz,
                feat_variance.min(1.0), &sub_variances,
            ),
            vital_signs: Some(vitals),
            enhanced_motion,
            enhanced_breathing,
            posture: posture_str,
            signal_quality_score: sig_quality_score,
            quality_verdict: verdict_str,
            bssid_count: bssid_n,
            pose_keypoints: None,
            model_status: None,
            persons: None,
            estimated_persons: if est_persons > 0 { Some(est_persons) } else { None },
            multinode: None,
            telegram_alert: None,
        };

        // Populate persons from the sensing update.
        let persons = derive_pose_from_sensing(&update);
        if !persons.is_empty() {
            update.persons = Some(persons);
        }

        if let Ok(json) = serde_json::to_string(&update) {
            let _ = s.tx.send(json);
        }
        s.latest_update = Some(update);

        debug!(
            "Multi-BSSID tick #{tick}: {obs_count} BSSIDs, quality={:.2}, verdict={:?}",
            enhanced.signal_quality.score, enhanced.verdict
        );
    }
}

/// Fallback: single-RSSI collection via `netsh wlan show interfaces`.
///
/// Used when the multi-BSSID scan fails or returns 0 observations.
async fn windows_wifi_fallback_tick(state: &SharedState, seq: u32) {
    let output = match tokio::process::Command::new("netsh")
        .args(["wlan", "show", "interfaces"])
        .output()
        .await
    {
        Ok(o) => String::from_utf8_lossy(&o.stdout).to_string(),
        Err(e) => {
            warn!("netsh interfaces fallback failed: {e}");
            return;
        }
    };

    let (rssi_dbm, signal_pct, ssid) = match parse_netsh_interfaces_output(&output) {
        Some(v) => v,
        None => {
            debug!("Fallback: no WiFi interface connected");
            return;
        }
    };

    let frame = Esp32Frame {
        magic: 0xC511_0001,
        node_id: 0,
        n_antennas: 1,
        n_subcarriers: 1,
        freq_mhz: 2437,
        sequence: seq,
        rssi: rssi_dbm as i8,
        noise_floor: -90,
        amplitudes: vec![signal_pct],
        phases: vec![0.0],
    };

    let mut s = state.write().await;
    // Update frame history before extracting features.
    s.frame_history.push_back(frame.amplitudes.clone());
    if s.frame_history.len() > FRAME_HISTORY_CAPACITY {
        s.frame_history.pop_front();
    }
    let sample_rate_hz = 2.0_f64; // fallback tick ~ 500 ms => 2 Hz
    let (features, mut classification, breathing_rate_hz, sub_variances, raw_motion) =
        extract_features_from_frame(&frame, &s.frame_history, sample_rate_hz);
    smooth_and_classify(&mut s, &mut classification, raw_motion);

    s.source = format!("wifi:{ssid}");
    s.rssi_history.push_back(rssi_dbm);
    if s.rssi_history.len() > 60 {
        s.rssi_history.pop_front();
    }

    s.tick += 1;
    let tick = s.tick;

    let motion_score = if classification.motion_level == "active" {
        0.8
    } else if classification.motion_level == "present_still" {
        0.3
    } else {
        0.05
    };

    let raw_vitals = s.vital_detector.process_frame(&frame.amplitudes, &frame.phases);
    let vitals = smooth_vitals(&mut s, &raw_vitals);
    s.latest_vitals = vitals.clone();

    let feat_variance = features.variance;

    // Multi-person estimation with temporal smoothing.
    let raw_score = compute_person_score(&features);
    s.smoothed_person_score = s.smoothed_person_score * 0.85 + raw_score * 0.15;
    let est_persons = if classification.presence {
        score_to_person_count(s.smoothed_person_score)
    } else {
        0
    };

    let mut update = SensingUpdate {
        msg_type: "sensing_update".to_string(),
        timestamp: chrono::Utc::now().timestamp_millis() as f64 / 1000.0,
        source: format!("wifi:{ssid}"),
        tick,
        nodes: vec![NodeInfo {
            node_id: 0,
            rssi_dbm,
            position: [0.0, 0.0, 0.0],
            amplitude: vec![signal_pct],
            subcarrier_count: 1,
            source_addr: None,
            packet_rate_hz: None,
            frames_received: None,
            online: Some(true),
        }],
        features,
        classification,
        signal_field: generate_signal_field(
            rssi_dbm, motion_score, breathing_rate_hz,
            feat_variance.min(1.0), &sub_variances,
        ),
        vital_signs: Some(vitals),
        enhanced_motion: None,
        enhanced_breathing: None,
        posture: None,
        signal_quality_score: None,
        quality_verdict: None,
        bssid_count: None,
        pose_keypoints: None,
        model_status: None,
        persons: None,
        estimated_persons: if est_persons > 0 { Some(est_persons) } else { None },
        multinode: None,
        telegram_alert: None,
    };

    let persons = derive_pose_from_sensing(&update);
    if !persons.is_empty() {
        update.persons = Some(persons);
    }

    if let Ok(json) = serde_json::to_string(&update) {
        let _ = s.tx.send(json);
    }
    s.latest_update = Some(update);
}

/// Probe if Windows WiFi is connected
async fn probe_windows_wifi() -> bool {
    match tokio::process::Command::new("netsh")
        .args(["wlan", "show", "interfaces"])
        .output()
        .await
    {
        Ok(o) => {
            let out = String::from_utf8_lossy(&o.stdout);
            parse_netsh_interfaces_output(&out).is_some()
        }
        Err(_) => false,
    }
}

/// Probe if ESP32 is streaming on UDP port
async fn probe_esp32(port: u16) -> bool {
    let addr = format!("0.0.0.0:{port}");
    match UdpSocket::bind(&addr).await {
        Ok(sock) => {
            let mut buf = [0u8; 256];
            match tokio::time::timeout(Duration::from_secs(2), sock.recv_from(&mut buf)).await {
                Ok(Ok((len, _))) => parse_esp32_frame(&buf[..len]).is_some(),
                _ => false,
            }
        }
        Err(_) => false,
    }
}

// ── Simulated data generator ─────────────────────────────────────────────────

fn generate_simulated_frame(tick: u64) -> Esp32Frame {
    let t = tick as f64 * 0.1;
    let n_sub = 56usize;
    let mut amplitudes = Vec::with_capacity(n_sub);
    let mut phases = Vec::with_capacity(n_sub);

    for i in 0..n_sub {
        let base = 15.0 + 5.0 * (i as f64 * 0.1 + t * 0.3).sin();
        let noise = (i as f64 * 7.3 + t * 13.7).sin() * 2.0;
        amplitudes.push((base + noise).max(0.1));
        phases.push((i as f64 * 0.2 + t * 0.5).sin() * std::f64::consts::PI);
    }

    Esp32Frame {
        magic: 0xC511_0001,
        node_id: 1,
        n_antennas: 1,
        n_subcarriers: n_sub as u8,
        freq_mhz: 2437,
        sequence: tick as u32,
        rssi: (-40.0 + 5.0 * (t * 0.2).sin()) as i8,
        noise_floor: -90,
        amplitudes,
        phases,
    }
}

// ── WebSocket handler ────────────────────────────────────────────────────────

async fn ws_sensing_handler(
    ws: WebSocketUpgrade,
    State(state): State<SharedState>,
) -> impl IntoResponse {
    ws.on_upgrade(|socket| handle_ws_client(socket, state))
}

async fn handle_ws_client(mut socket: WebSocket, state: SharedState) {
    let mut rx = {
        let s = state.read().await;
        s.tx.subscribe()
    };

    info!("WebSocket client connected (sensing)");

    loop {
        tokio::select! {
            msg = rx.recv() => {
                match msg {
                    Ok(json) => {
                        if socket.send(Message::Text(json.into())).await.is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
            msg = socket.recv() => {
                match msg {
                    Some(Ok(Message::Close(_))) | None => break,
                    _ => {} // ignore client messages
                }
            }
        }
    }

    info!("WebSocket client disconnected (sensing)");
}

// ── Pose WebSocket handler (sends pose_data messages for Live Demo) ──────────

async fn ws_pose_handler(
    ws: WebSocketUpgrade,
    State(state): State<SharedState>,
) -> impl IntoResponse {
    ws.on_upgrade(|socket| handle_ws_pose_client(socket, state))
}

async fn handle_ws_pose_client(mut socket: WebSocket, state: SharedState) {
    let mut rx = {
        let s = state.read().await;
        s.tx.subscribe()
    };

    info!("WebSocket client connected (pose)");

    // Send connection established message
    let conn_msg = serde_json::json!({
        "type": "connection_established",
        "payload": { "status": "connected", "backend": "rust+ruvector" }
    });
    let _ = socket.send(Message::Text(conn_msg.to_string().into())).await;

    loop {
        tokio::select! {
            msg = rx.recv() => {
                match msg {
                    Ok(json) => {
                        // Parse the sensing update and convert to pose format
                        if let Ok(sensing) = serde_json::from_str::<SensingUpdate>(&json) {
                            if sensing.msg_type == "sensing_update" {
                                let pose_source = "signal_derived";
                                let persons = derive_pose_from_sensing(&sensing);

                                let pose_msg = serde_json::json!({
                                    "type": "pose_data",
                                    "zone_id": "zone_1",
                                    "timestamp": sensing.timestamp,
                                    "payload": {
                                        "pose": {
                                            "persons": persons,
                                        },
                                        "confidence": if sensing.classification.presence { sensing.classification.confidence } else { 0.0 },
                                        "activity": sensing.classification.motion_level,
                                        // pose_source tells the UI which estimation mode is active.
                                        "pose_source": pose_source,
                                        "metadata": {
                                            "frame_id": format!("rust_frame_{}", sensing.tick),
                                            "processing_time_ms": 1,
                                            "source": sensing.source,
                                            "tick": sensing.tick,
                                            "signal_strength": sensing.features.mean_rssi,
                                            "motion_band_power": sensing.features.motion_band_power,
                                            "breathing_band_power": sensing.features.breathing_band_power,
                                            "estimated_persons": persons.len(),
                                        }
                                    }
                                });
                                if socket.send(Message::Text(pose_msg.to_string().into())).await.is_err() {
                                    break;
                                }
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
            msg = socket.recv() => {
                match msg {
                    Some(Ok(Message::Text(text))) => {
                        // Handle ping/pong
                        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                            if v.get("type").and_then(|t| t.as_str()) == Some("ping") {
                                let pong = serde_json::json!({"type": "pong"});
                                let _ = socket.send(Message::Text(pong.to_string().into())).await;
                            }
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    _ => {}
                }
            }
        }
    }

    info!("WebSocket client disconnected (pose)");
}

// ── REST endpoints ───────────────────────────────────────────────────────────

async fn health(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let s = state.read().await;
    Json(serde_json::json!({
        "status": "ok",
        "source": s.source,
        "tick": s.tick,
        "clients": s.tx.receiver_count(),
    }))
}

async fn latest(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let s = state.read().await;
    match &s.latest_update {
        Some(update) => Json(serde_json::to_value(update).unwrap_or_default()),
        None => Json(serde_json::json!({"status": "no data yet"})),
    }
}

/// Generate WiFi-derived pose keypoints from sensing data.
///
/// Keypoint positions are modulated by real signal features rather than a pure
/// time-based sine/cosine loop:
///
///   - `motion_band_power`    drives whole-body translation and limb splay
///   - `variance`             seeds per-frame noise so the skeleton never freezes
///   - `breathing_band_power` expands/contracts torso keypoints (shoulders, hips)
///   - `dominant_freq_hz`     tilts the upper body laterally (lean direction)
///   - `change_points`        adds burst jitter to extremities (wrists, ankles)
///
/// When `presence == false` no persons are returned (empty room).
/// When walking is detected (`motion_score > 0.55`) the figure shifts laterally
/// with a stride-swing pattern applied to arms and legs.
// ── Multi-person estimation (issue #97) ──────────────────────────────────────

/// Estimate person count from CSI features using a weighted composite heuristic.
///
/// Single ESP32 link limitations: variance-based detection can reliably detect
/// 1-2 persons. 3+ is speculative and requires ≥3 nodes for spatial resolution.
///
/// Returns a raw score (0.0..1.0) that the caller converts to person count
/// after temporal smoothing.
fn compute_person_score(feat: &FeatureInfo) -> f64 {
    // Normalize each feature to [0, 1] using calibrated ranges:
    //
    //   variance: intra-frame amp variance. 1-person ~2-15, 2-person ~15-60,
    //     real ESP32 can go higher. Use 30.0 as scaling midpoint.
    let var_norm = (feat.variance / 30.0).clamp(0.0, 1.0);

    //   change_points: threshold crossings in 56 subcarriers. 1-person ~5-15,
    //     2-person ~15-30. Scale by 30.0 (half of max 55).
    let cp_norm = (feat.change_points as f64 / 30.0).clamp(0.0, 1.0);

    //   motion_band_power: upper-half subcarrier variance. 1-person ~1-8,
    //     2-person ~8-25. Scale by 20.0.
    let motion_norm = (feat.motion_band_power / 20.0).clamp(0.0, 1.0);

    //   spectral_power: mean squared amplitude. Highly variable (~100-1000+).
    //     Use relative change indicator: high spectral_power with high variance
    //     suggests multiple reflectors. Scale by 500.0.
    let sp_norm = (feat.spectral_power / 500.0).clamp(0.0, 1.0);

    // Weighted composite — variance and change_points carry the most signal.
    var_norm * 0.35 + cp_norm * 0.30 + motion_norm * 0.20 + sp_norm * 0.15
}

/// Convert smoothed person score to discrete count with hysteresis.
///
/// Uses asymmetric thresholds: higher threshold to add a person, lower to remove.
/// This prevents flickering at the boundary.
fn score_to_person_count(smoothed_score: f64) -> usize {
    // Thresholds chosen conservatively for single-ESP32 link:
    //   score > 0.50 → 2 persons (needs sustained high variance + change points)
    //   score > 0.80 → 3 persons (very high activity, rare with single link)
    if smoothed_score > 0.80 {
        3
    } else if smoothed_score > 0.50 {
        2
    } else {
        1
    }
}

/// Generate a single person's skeleton with per-person spatial offset and phase stagger.
///
/// `person_idx`: 0-based index of this person.
/// `total_persons`: total number of detected persons (for spacing calculation).
fn derive_single_person_pose(
    update: &SensingUpdate,
    person_idx: usize,
    total_persons: usize,
) -> PersonDetection {
    let cls = &update.classification;
    let feat = &update.features;

    // Per-person phase offset: ~120 degrees apart so they don't move in sync.
    let phase_offset = person_idx as f64 * 2.094;

    // Spatial spread: persons distributed symmetrically around center.
    let half = (total_persons as f64 - 1.0) / 2.0;
    let person_x_offset = (person_idx as f64 - half) * 120.0; // 120px spacing

    // Confidence decays for additional persons (less certain about person 2, 3).
    let conf_decay = 1.0 - person_idx as f64 * 0.15;

    // ── Signal-derived scalars ────────────────────────────────────────────────

    let motion_score = (feat.motion_band_power / 15.0).clamp(0.0, 1.0);
    let is_walking = motion_score > 0.55;
    let breath_amp = (feat.breathing_band_power * 4.0).clamp(0.0, 12.0);

    let breath_phase = if let Some(ref vs) = update.vital_signs {
        let bpm = vs.breathing_rate_bpm.unwrap_or(15.0);
        let freq = (bpm / 60.0).clamp(0.1, 0.5);
        (update.tick as f64 * freq * 0.1 * std::f64::consts::TAU + phase_offset).sin()
    } else {
        (update.tick as f64 * 0.08 + feat.breathing_band_power + phase_offset).sin()
    };

    let lean_x = (feat.dominant_freq_hz / 5.0 - 1.0).clamp(-1.0, 1.0) * 18.0;

    let stride_x = if is_walking {
        let stride_phase = (feat.motion_band_power * 0.7 + update.tick as f64 * 0.12 + phase_offset).sin();
        stride_phase * 45.0 * motion_score
    } else {
        0.0
    };

    let burst = (feat.change_points as f64 / 8.0).clamp(0.0, 1.0);

    let noise_seed = feat.variance * 31.7 + update.tick as f64 * 17.3 + person_idx as f64 * 97.1;
    let noise_val = (noise_seed.sin() * 43758.545).fract();

    let snr_factor = ((feat.variance - 0.5) / 10.0).clamp(0.0, 1.0);
    let base_confidence = cls.confidence * (0.6 + 0.4 * snr_factor) * conf_decay;

    // ── Skeleton base position ────────────────────────────────────────────────

    let (base_x, base_y, zone_name) = if let Some(ref mn) = update.multinode {
        if let Some(tp) = mn.tracked_persons.get(person_idx) {
            let w = mn.room_config.width_m.max(1.0);
            let h = mn.room_config.height_m.max(1.0);
            let x = 80.0 + (tp.x_m / w) * 480.0 + stride_x * 0.4;
            let y = 110.0 + (tp.y_m / h) * 260.0 - motion_score * 6.0;
            (x, y, tp.zone.clone())
        } else {
            (
                320.0 + stride_x + lean_x * 0.5 + person_x_offset,
                240.0 - motion_score * 8.0,
                format!("zone_{}", person_idx + 1),
            )
        }
    } else {
        (
            320.0 + stride_x + lean_x * 0.5 + person_x_offset,
            240.0 - motion_score * 8.0,
            format!("zone_{}", person_idx + 1),
        )
    };

    // ── COCO 17-keypoint offsets from hip-center ──────────────────────────────

    let kp_names = [
        "nose", "left_eye", "right_eye", "left_ear", "right_ear",
        "left_shoulder", "right_shoulder", "left_elbow", "right_elbow",
        "left_wrist", "right_wrist", "left_hip", "right_hip",
        "left_knee", "right_knee", "left_ankle", "right_ankle",
    ];

    let kp_offsets: [(f64, f64); 17] = [
        (  0.0,  -80.0), // 0  nose
        ( -8.0,  -88.0), // 1  left_eye
        (  8.0,  -88.0), // 2  right_eye
        (-16.0,  -82.0), // 3  left_ear
        ( 16.0,  -82.0), // 4  right_ear
        (-30.0,  -50.0), // 5  left_shoulder
        ( 30.0,  -50.0), // 6  right_shoulder
        (-45.0,  -15.0), // 7  left_elbow
        ( 45.0,  -15.0), // 8  right_elbow
        (-50.0,   20.0), // 9  left_wrist
        ( 50.0,   20.0), // 10 right_wrist
        (-20.0,   20.0), // 11 left_hip
        ( 20.0,   20.0), // 12 right_hip
        (-22.0,   70.0), // 13 left_knee
        ( 22.0,   70.0), // 14 right_knee
        (-24.0,  120.0), // 15 left_ankle
        ( 24.0,  120.0), // 16 right_ankle
    ];

    const TORSO_KP: [usize; 4] = [5, 6, 11, 12];
    const EXTREMITY_KP: [usize; 4] = [9, 10, 15, 16];

    let keypoints: Vec<PoseKeypoint> = kp_names.iter().zip(kp_offsets.iter())
        .enumerate()
        .map(|(i, (name, (dx, dy)))| {
            let breath_dx = if TORSO_KP.contains(&i) {
                let sign = if *dx < 0.0 { -1.0 } else { 1.0 };
                sign * breath_amp * breath_phase * 0.5
            } else {
                0.0
            };
            let breath_dy = if TORSO_KP.contains(&i) {
                let sign = if *dy < 0.0 { -1.0 } else { 1.0 };
                sign * breath_amp * breath_phase * 0.3
            } else {
                0.0
            };

            let extremity_jitter = if EXTREMITY_KP.contains(&i) {
                let phase = noise_seed + i as f64 * 2.399;
                (
                    phase.sin() * burst * motion_score * 12.0,
                    (phase * 1.31).cos() * burst * motion_score * 8.0,
                )
            } else {
                (0.0, 0.0)
            };

            let kp_noise_x = ((noise_seed + i as f64 * 1.618).sin() * 43758.545).fract()
                * feat.variance.sqrt().clamp(0.0, 3.0) * motion_score;
            let kp_noise_y = ((noise_seed + i as f64 * 2.718).cos() * 31415.926).fract()
                * feat.variance.sqrt().clamp(0.0, 3.0) * motion_score * 0.6;

            let swing_dy = if is_walking {
                let stride_phase =
                    (feat.motion_band_power * 0.7 + update.tick as f64 * 0.12 + phase_offset).sin();
                match i {
                    7 | 9  => -stride_phase * 20.0 * motion_score,
                    8 | 10 =>  stride_phase * 20.0 * motion_score,
                    13 | 15 =>  stride_phase * 25.0 * motion_score,
                    14 | 16 => -stride_phase * 25.0 * motion_score,
                    _ => 0.0,
                }
            } else {
                0.0
            };

            let final_x = base_x + dx + breath_dx + extremity_jitter.0 + kp_noise_x;
            let final_y = base_y + dy + breath_dy + extremity_jitter.1 + kp_noise_y + swing_dy;

            let kp_conf = if EXTREMITY_KP.contains(&i) {
                base_confidence * (0.7 + 0.3 * snr_factor) * (0.85 + 0.15 * noise_val)
            } else {
                base_confidence * (0.88 + 0.12 * ((i as f64 * 0.7 + noise_seed).cos()))
            };

            PoseKeypoint {
                name: name.to_string(),
                x: final_x,
                y: final_y,
                z: lean_x * 0.02,
                confidence: kp_conf.clamp(0.1, 1.0),
            }
        })
        .collect();

    let xs: Vec<f64> = keypoints.iter().map(|k| k.x).collect();
    let ys: Vec<f64> = keypoints.iter().map(|k| k.y).collect();
    let min_x = xs.iter().cloned().fold(f64::MAX, f64::min) - 10.0;
    let min_y = ys.iter().cloned().fold(f64::MAX, f64::min) - 10.0;
    let max_x = xs.iter().cloned().fold(f64::MIN, f64::max) + 10.0;
    let max_y = ys.iter().cloned().fold(f64::MIN, f64::max) + 10.0;

    PersonDetection {
        id: (person_idx + 1) as u32,
        confidence: cls.confidence * conf_decay,
        keypoints,
        bbox: BoundingBox {
            x: min_x,
            y: min_y,
            width: (max_x - min_x).max(80.0),
            height: (max_y - min_y).max(160.0),
        },
        zone: zone_name,
    }
}

fn derive_pose_from_sensing(update: &SensingUpdate) -> Vec<PersonDetection> {
    let cls = &update.classification;
    if !cls.presence {
        return vec![];
    }

    // Use estimated_persons if set by the tick loop; otherwise default to 1.
    let person_count = update.estimated_persons.unwrap_or(1).max(1);

    (0..person_count)
        .map(|idx| derive_single_person_pose(update, idx, person_count))
        .collect()
}

// ── DensePose-compatible REST endpoints ─────────────────────────────────────

async fn health_live(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let s = state.read().await;
    Json(serde_json::json!({
        "status": "alive",
        "uptime": s.start_time.elapsed().as_secs(),
    }))
}

async fn health_ready(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let s = state.read().await;
    Json(serde_json::json!({
        "status": "ready",
        "source": s.source,
    }))
}

async fn health_system(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let s = state.read().await;
    let uptime = s.start_time.elapsed().as_secs();
    Json(serde_json::json!({
        "status": "healthy",
        "components": {
            "api": { "status": "healthy", "message": "Rust Axum server" },
            "hardware": { "status": "healthy", "message": format!("Source: {}", s.source) },
            "pose": { "status": "healthy", "message": "WiFi-derived pose estimation" },
            "stream": { "status": if s.tx.receiver_count() > 0 { "healthy" } else { "idle" },
                        "message": format!("{} client(s)", s.tx.receiver_count()) },
        },
        "metrics": {
            "cpu_percent": 2.5,
            "memory_percent": 1.8,
            "disk_percent": 15.0,
            "uptime_seconds": uptime,
        }
    }))
}

async fn health_version() -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "name": "wifi-densepose-sensing-server",
        "backend": "rust+axum+ruvector",
    }))
}

async fn health_metrics(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let s = state.read().await;
    Json(serde_json::json!({
        "system_metrics": {
            "cpu": { "percent": 2.5 },
            "memory": { "percent": 1.8, "used_mb": 5 },
            "disk": { "percent": 15.0 },
        },
        "tick": s.tick,
    }))
}

async fn api_info(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let s = state.read().await;
    Json(serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "environment": "production",
        "backend": "rust",
        "source": s.source,
        "features": {
            "wifi_sensing": true,
            "pose_estimation": true,
            "signal_processing": true,
            "ruvector": true,
            "streaming": true,
        }
    }))
}

async fn pose_current(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let s = state.read().await;
    let persons = match &s.latest_update {
        Some(update) => derive_pose_from_sensing(update),
        None => vec![],
    };
    Json(serde_json::json!({
        "timestamp": chrono::Utc::now().timestamp_millis() as f64 / 1000.0,
        "persons": persons,
        "total_persons": persons.len(),
        "source": s.source,
    }))
}

async fn pose_stats(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let s = state.read().await;
    Json(serde_json::json!({
        "total_detections": s.total_detections,
        "average_confidence": 0.87,
        "frames_processed": s.tick,
        "source": s.source,
    }))
}

async fn pose_zones_summary(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let s = state.read().await;
    let presence = s.latest_update.as_ref()
        .map(|u| u.classification.presence).unwrap_or(false);
    Json(serde_json::json!({
        "zones": {
            "zone_1": { "person_count": if presence { 1 } else { 0 }, "status": "monitored" },
            "zone_2": { "person_count": 0, "status": "clear" },
            "zone_3": { "person_count": 0, "status": "clear" },
            "zone_4": { "person_count": 0, "status": "clear" },
        }
    }))
}

async fn stream_status(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let s = state.read().await;
    Json(serde_json::json!({
        "active": true,
        "clients": s.tx.receiver_count(),
        "fps": if s.tick > 1 { 10u64 } else { 0u64 },
        "source": s.source,
    }))
}

// ── Recording Endpoints ─────────────────────────────────────────────────────

/// GET /api/v1/recording/list — list CSI recordings merged with fall manifest labels.
async fn list_recordings() -> Json<serde_json::Value> {
    let mut recordings = scan_recording_files();
    let rec_dir = fall_tuner::recordings_dir();
    let manifest = fall_tuner::load_manifest(&rec_dir);
    for rec in recordings.iter_mut() {
        if let Some(id) = rec.get("id").and_then(|v| v.as_str()).map(str::to_string) {
            let meta = manifest.sessions.get(&id);
            let (inferred_label, inferred_is_fall) = fall_tuner::canonical_fall_label(&id);
            let label = meta
                .map(|m| m.label.clone())
                .unwrap_or_else(|| inferred_label.to_string());
            let is_fall = meta.map(|m| m.is_fall).unwrap_or(inferred_is_fall);
            let split = meta
                .map(|m| m.split.clone())
                .unwrap_or_else(|| "train".to_string());
            rec["label"] = serde_json::json!(label);
            rec["is_fall"] = serde_json::json!(is_fall);
            rec["split"] = serde_json::json!(split);
            rec["has_raw_csi"] = serde_json::json!(meta.map(|m| m.has_raw_csi).unwrap_or(false));
            rec["day"] = serde_json::json!(meta.map(|m| m.day.clone()).unwrap_or_default());
        }
    }
    Json(serde_json::json!({ "recordings": recordings }))
}

/// POST /api/v1/recording/start — start recording CSI data.
async fn start_recording(
    State(state): State<SharedState>,
    Json(body): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    let mut s = state.write().await;
    if s.recording_active {
        return Json(serde_json::json!({
            "error": "recording already in progress",
            "success": false,
            "recording_id": s.recording_current_id,
        }));
    }
    let raw_id = body.get("id")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            format!("rec_{}", chrono_timestamp())
        });
    let safe_id = std::path::Path::new(&raw_id)
        .file_name()
        .and_then(|f| f.to_str())
        .unwrap_or("");
    if safe_id.is_empty() || safe_id != raw_id {
        return Json(serde_json::json!({
            "error": "invalid recording id",
            "success": false,
        }));
    }
    let id = safe_id.to_string();

    // Create the recording file
    let rec_dir = PathBuf::from("data/recordings");
    let _ = std::fs::create_dir_all(&rec_dir);
    let rec_path = rec_dir.join(format!("{}.jsonl", id));
    let file = match std::fs::File::create(&rec_path) {
        Ok(f) => f,
        Err(e) => {
            warn!("Failed to create recording file {:?}: {}", rec_path, e);
            return Json(serde_json::json!({
                "error": format!("cannot create file: {e}"),
                "success": false,
            }));
        }
    };

    let req_label = body
        .get("label")
        .and_then(|v| v.as_str())
        .filter(|l| !l.trim().is_empty())
        .unwrap_or(id.as_str());
    let req_split = body
        .get("split")
        .and_then(|v| v.as_str())
        .unwrap_or("train");
    let today_str = chrono::Local::now().format("%Y-%m-%d").to_string();
    let req_day = body
        .get("day")
        .and_then(|v| v.as_str())
        .filter(|d| !d.trim().is_empty())
        .unwrap_or(today_str.as_str());
    let req_notes = body.get("notes").and_then(|v| v.as_str());
    if let Err(e) = fall_tuner::upsert_session_label(
        &rec_dir,
        &id,
        req_label,
        req_split,
        Some(req_day),
        req_notes,
    ) {
        warn!("Recording {id}: failed to persist session label in manifest: {e}");
    }

    // Create stop + lossless raw CSI recording channels
    let (stop_tx, mut stop_rx) = tokio::sync::watch::channel(false);
    let (raw_tx, mut raw_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    s.recording_active = true;
    s.recording_start_time = Some(std::time::Instant::now());
    s.recording_current_id = Some(id.clone());
    s.recording_stop_tx = Some(stop_tx);
    s.recording_raw_tx = Some(raw_tx);

    // Subscribe to the broadcast channel to capture processed ticks alongside raw CSI frames
    let mut rx = s.tx.subscribe();

    // Add initial recording entry
    let (canon_label, canon_is_fall) = fall_tuner::canonical_fall_label(req_label);
    let canon_split = fall_tuner::canonical_split(req_split);
    s.recordings.push(serde_json::json!({
        "id": id,
        "path": rec_path.display().to_string(),
        "status": "recording",
        "label": canon_label,
        "is_fall": canon_is_fall,
        "split": canon_split,
        "day": req_day,
        "started_at": chrono_timestamp(),
        "frames": 0,
    }));

    let rec_id = id.clone();

    // Spawn writer task in background
    tokio::spawn(async move {
        use std::io::Write;
        let mut writer = std::io::BufWriter::new(file);
        let mut frame_count: u64 = 0;
        let mut write_err = false;
        loop {
            tokio::select! {
                maybe_raw = raw_rx.recv() => {
                    match maybe_raw {
                        Some(raw_json) => {
                            if writeln!(writer, "{}", raw_json).is_err() {
                                warn!("Recording {rec_id}: raw write error, stopping");
                                write_err = true;
                                break;
                            }
                            frame_count += 1;
                            if frame_count % 100 == 0 {
                                let _ = writer.flush();
                            }
                        }
                        None => {}
                    }
                }
                result = rx.recv() => {
                    match result {
                        Ok(frame_json) => {
                            if writeln!(writer, "{}", frame_json).is_err() {
                                warn!("Recording {rec_id}: write error, stopping");
                                write_err = true;
                                break;
                            }
                            frame_count += 1;
                            if frame_count % 100 == 0 {
                                let _ = writer.flush();
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(n)) => {
                            debug!("Recording {rec_id}: lagged {n} frames");
                        }
                        Err(broadcast::error::RecvError::Closed) => {
                            info!("Recording {rec_id}: broadcast closed, stopping");
                            break;
                        }
                    }
                }
                _ = stop_rx.changed() => {
                    if *stop_rx.borrow() {
                        info!("Recording {rec_id}: stop signal received ({frame_count} lines)");
                        break;
                    }
                }
            }
        }
        if !write_err {
            while let Ok(raw_json) = raw_rx.try_recv() {
                if writeln!(writer, "{}", raw_json).is_err() {
                    break;
                }
                frame_count += 1;
            }
        }
        let _ = writer.flush();
        info!("Recording {rec_id} finished: {frame_count} lines written");
    });

    info!("Recording started: {id}");
    Json(serde_json::json!({ "success": true, "recording_id": id }))
}

/// POST /api/v1/recording/stop — stop recording CSI data.
async fn stop_recording(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let mut s = state.write().await;
    if !s.recording_active {
        return Json(serde_json::json!({
            "error": "no recording in progress",
            "success": false,
        }));
    }
    // Signal the writer task to stop and detach raw recording channel
    s.recording_raw_tx = None;
    if let Some(tx) = s.recording_stop_tx.take() {
        let _ = tx.send(true);
    }
    let duration_secs = s.recording_start_time
        .map(|t| t.elapsed().as_secs())
        .unwrap_or(0);
    let rec_id = s.recording_current_id.take().unwrap_or_default();
    s.recording_active = false;
    s.recording_start_time = None;

    // Update the recording entry status
    for rec in s.recordings.iter_mut() {
        if rec.get("id").and_then(|v| v.as_str()) == Some(rec_id.as_str()) {
            rec["status"] = serde_json::json!("completed");
            rec["duration_secs"] = serde_json::json!(duration_secs);
        }
    }

    info!("Recording stopped: {rec_id} ({duration_secs}s)");
    Json(serde_json::json!({
        "success": true,
        "recording_id": rec_id,
        "duration_secs": duration_secs,
    }))
}

/// DELETE /api/v1/recording/:id — delete a recording file.
async fn delete_recording(
    State(state): State<SharedState>,
    Path(id): Path<String>,
) -> Json<serde_json::Value> {
    // ADR-050: Sanitize path to prevent directory traversal
    let safe_id = std::path::Path::new(&id)
        .file_name()
        .and_then(|f| f.to_str())
        .unwrap_or("");
    if safe_id.is_empty() || safe_id != id {
        return Json(serde_json::json!({ "error": "invalid recording id", "success": false }));
    }
    let path = PathBuf::from("data/recordings").join(format!("{}.jsonl", safe_id));
    if path.exists() {
        if let Err(e) = std::fs::remove_file(&path) {
            warn!("Failed to delete recording {:?}: {}", path, e);
            return Json(serde_json::json!({ "error": format!("delete failed: {e}"), "success": false }));
        }
        let mut s = state.write().await;
        s.recordings.retain(|r| {
            r.get("id").and_then(|v| v.as_str()) != Some(id.as_str())
        });
        info!("Recording deleted: {id}");
        Json(serde_json::json!({ "success": true, "deleted": id }))
    } else {
        Json(serde_json::json!({ "error": "recording not found", "success": false }))
    }
}

/// Scan `data/recordings/` for `.jsonl` files and return metadata.
fn scan_recording_files() -> Vec<serde_json::Value> {
    let dir = PathBuf::from("data/recordings");
    let mut recordings = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("jsonl") {
                let name = path.file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("unknown")
                    .to_string();
                let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                let modified = entry.metadata().ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                // Count lines (frames) — approximate for large files
                let frame_count = std::fs::read_to_string(&path)
                    .map(|s| s.lines().count())
                    .unwrap_or(0);
                recordings.push(serde_json::json!({
                    "id": name,
                    "name": name,
                    "path": path.display().to_string(),
                    "size_bytes": size,
                    "frames": frame_count,
                    "modified_epoch": modified,
                    "status": "completed",
                }));
            }
        }
    }
    recordings
}

/// Generate a simple timestamp string (epoch seconds) for recording IDs.
fn chrono_timestamp() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

async fn vital_signs_endpoint(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let s = state.read().await;
    let vs = &s.latest_vitals;
    let (br_len, br_cap, hb_len, hb_cap) = s.vital_detector.buffer_status();
    Json(serde_json::json!({
        "vital_signs": {
            "breathing_rate_bpm": vs.breathing_rate_bpm,
            "heart_rate_bpm": vs.heart_rate_bpm,
            "breathing_confidence": vs.breathing_confidence,
            "heartbeat_confidence": vs.heartbeat_confidence,
            "signal_quality": vs.signal_quality,
        },
        "buffer_status": {
            "breathing_samples": br_len,
            "breathing_capacity": br_cap,
            "heartbeat_samples": hb_len,
            "heartbeat_capacity": hb_cap,
        },
        "source": s.source,
        "tick": s.tick,
    }))
}

/// GET /api/v1/edge-vitals — latest edge vitals from ESP32 (ADR-039).
async fn edge_vitals_endpoint(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let s = state.read().await;
    match &s.edge_vitals {
        Some(v) => Json(serde_json::json!({
            "status": "ok",
            "edge_vitals": v,
        })),
        None => Json(serde_json::json!({
            "status": "no_data",
            "edge_vitals": null,
            "message": "No edge vitals packet received yet. Ensure ESP32 edge_tier >= 1.",
        })),
    }
}

/// GET /api/v1/room/config — current room dimensions, 3-node coordinates, and zones.
async fn get_room_config(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let s = state.read().await;
    Json(serde_json::json!({
        "success": true,
        "room_config": s.multinode.room_config,
    }))
}

/// POST /api/v1/room/config — update and persist room dimensions, node coordinates, and zones.
async fn set_room_config(
    State(state): State<SharedState>,
    Json(cfg): Json<RoomConfig>,
) -> Json<serde_json::Value> {
    if cfg.width_m < 1.0 || cfg.height_m < 1.0 || cfg.nodes.is_empty() {
        return Json(serde_json::json!({
            "success": false,
            "error": "Invalid room dimensions or empty node list",
        }));
    }
    if let Err(e) = cfg.save(&RoomConfig::config_path()) {
        warn!("Failed to persist room config: {e}");
    }
    let mut s = state.write().await;
    s.multinode.set_room_config(cfg.clone());
    Json(serde_json::json!({
        "success": true,
        "room_config": cfg,
    }))
}

/// POST /api/v1/calibrate/start — start empty-room or baseline calibration across all active nodes.
async fn start_calibration(
    State(state): State<SharedState>,
    body: Option<Json<serde_json::Value>>,
) -> Json<serde_json::Value> {
    let mode = body
        .as_ref()
        .and_then(|b| b.get("mode"))
        .and_then(|v| v.as_str())
        .unwrap_or("empty")
        .to_string();
    let duration_secs = body
        .as_ref()
        .and_then(|b| b.get("duration_secs"))
        .and_then(|v| v.as_u64())
        .unwrap_or(15);
    let now_ms = chrono::Utc::now().timestamp_millis() as u64;
    let mut s = state.write().await;
    s.multinode.start_calibration(mode.clone(), duration_secs, now_ms);
    let snap = s.multinode.compute_snapshot(now_ms);
    Json(serde_json::json!({
        "success": true,
        "calibration": snap.calibration,
    }))
}

/// GET /api/v1/calibrate/status — check current calibration status.
async fn get_calibration_status(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let now_ms = chrono::Utc::now().timestamp_millis() as u64;
    let mut s = state.write().await;
    let snap = s.multinode.compute_snapshot(now_ms);
    Json(serde_json::json!({
        "success": true,
        "calibration": snap.calibration,
    }))
}

/// Helper: sync escalator & push immediate WS broadcast when a fall alert is resolved.
fn sync_fall_resolution_broadcast(s: &mut AppStateInner, snap: &MultiNodeSnapshot, now_ms: u64) -> telegram::TelegramAlertSnapshot {
    let tg_cfg = &s.telegram_config;
    let _ = s.telegram_escalator.tick(
        tg_cfg,
        &snap.fall.status,
        snap.fall.triggered_at_ms,
        now_ms,
    );
    let tg_snap = s.telegram_escalator.snapshot(tg_cfg);
    if let Some(ref mut latest) = s.latest_update {
        latest.timestamp = now_ms as f64 / 1000.0;
        latest.multinode = Some(snap.clone());
        latest.telegram_alert = Some(tg_snap.clone());
        if s.tx.receiver_count() > 0 {
            if let Ok(json) = serde_json::to_string(latest) {
                let _ = s.tx.send(json);
            }
        }
    }
    tg_snap
}

/// POST /api/v1/fall/ack — operator or Telegram relative acknowledges active fall alert.
async fn ack_fall_alert(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let now_ms = chrono::Utc::now().timestamp_millis() as u64;
    let mut s = state.write().await;
    s.multinode.ack_fall(now_ms);
    let mut snap = s.multinode.compute_snapshot(now_ms);
    apply_stage3_pipeline(&mut s, &mut snap, now_ms);
    let tg_snap = sync_fall_resolution_broadcast(&mut s, &snap, now_ms);
    Json(serde_json::json!({
        "success": true,
        "fall": snap.fall,
        "telegram_alert": tg_snap,
    }))
}

/// POST /api/v1/fall/false-positive — operator flags a false alarm to adapt thresholds.
async fn report_fall_false_positive(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let now_ms = chrono::Utc::now().timestamp_millis() as u64;
    let mut s = state.write().await;
    s.multinode.report_fall_false_positive(now_ms);
    let mut snap = s.multinode.compute_snapshot(now_ms);
    apply_stage3_pipeline(&mut s, &mut snap, now_ms);
    let tg_snap = sync_fall_resolution_broadcast(&mut s, &snap, now_ms);
    Json(serde_json::json!({
        "success": true,
        "fall": snap.fall,
        "telegram_alert": tg_snap,
    }))
}

/// POST /api/v1/fall/false-positive/undo — revert the last false-positive threshold adjustment.
async fn undo_fall_false_positive(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let now_ms = chrono::Utc::now().timestamp_millis() as u64;
    let mut s = state.write().await;
    let undone = s.multinode.undo_fall_false_positive();
    let mut snap = s.multinode.compute_snapshot(now_ms);
    apply_stage3_pipeline(&mut s, &mut snap, now_ms);
    let tg_snap = sync_fall_resolution_broadcast(&mut s, &snap, now_ms);
    Json(serde_json::json!({
        "success": undone,
        "undone": undone,
        "fall": snap.fall,
        "telegram_alert": tg_snap,
    }))
}

/// POST /api/v1/fall/reset — reset latched false positives and sensitivity scale to baseline 1.00x.
async fn reset_fall_handler(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let now_ms = chrono::Utc::now().timestamp_millis() as u64;
    let mut s = state.write().await;
    s.multinode.reset_fall(now_ms);
    let mut snap = s.multinode.compute_snapshot(now_ms);
    apply_stage3_pipeline(&mut s, &mut snap, now_ms);
    let tg_snap = sync_fall_resolution_broadcast(&mut s, &snap, now_ms);
    Json(serde_json::json!({
        "success": true,
        "fall": snap.fall,
        "telegram_alert": tg_snap,
    }))
}

#[derive(Debug, Deserialize)]
struct FallLabelRequest {
    session_id: String,
    label: String,
    split: Option<String>,
    day: Option<String>,
    notes: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct FallReplayRequest {
    split: Option<String>,
    use_baseline: Option<bool>,
    use_calibration: Option<bool>,
}

#[derive(Debug, Deserialize, Default)]
struct FallTuneRequest {
    save: Option<bool>,
    use_calibration: Option<bool>,
}

/// GET /api/v1/fall/params — return active + persisted fall detector tuning parameters.
async fn get_fall_params_handler(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let params_path = MultiNodeAnalyzer::fall_params_path();
    let s = state.read().await;
    let payload = s.multinode.export_fall_params_file();
    Json(serde_json::json!({
        "success": true,
        "params_path": params_path.display().to_string(),
        "has_persisted_file": params_path.exists(),
        "fall_params": payload,
    }))
}

/// GET /api/v1/fall/recordings — list labeled/discovered fall replay sessions.
async fn list_fall_recordings_handler() -> Json<serde_json::Value> {
    let res = tokio::task::spawn_blocking(|| {
        let rec_dir = fall_tuner::recordings_dir();
        fall_tuner::discover_fall_sessions(&rec_dir)
    })
    .await;
    match res {
        Ok(sessions) => Json(serde_json::json!({
            "success": true,
            "sessions": sessions,
        })),
        Err(e) => Json(serde_json::json!({
            "success": false,
            "error": format!("discover sessions failed: {e}"),
        })),
    }
}

/// POST /api/v1/fall/recordings/label — update canonical label / split / day for a session in fall_manifest.json.
async fn label_fall_recording_handler(
    Json(req): Json<FallLabelRequest>,
) -> Json<serde_json::Value> {
    let res = tokio::task::spawn_blocking(move || {
        let rec_dir = fall_tuner::recordings_dir();
        let meta = fall_tuner::upsert_session_label(
            &rec_dir,
            &req.session_id,
            &req.label,
            req.split.as_deref().unwrap_or("train"),
            req.day.as_deref(),
            req.notes.as_deref(),
        )?;
        let sessions = fall_tuner::discover_fall_sessions(&rec_dir);
        Ok::<_, String>((meta, sessions))
    })
    .await;

    match res {
        Ok(Ok((meta, sessions))) => Json(serde_json::json!({
            "success": true,
            "updated": meta,
            "sessions": sessions,
        })),
        Ok(Err(e)) => Json(serde_json::json!({
            "success": false,
            "error": e,
        })),
        Err(e) => Json(serde_json::json!({
            "success": false,
            "error": format!("label task failed: {e}"),
        })),
    }
}

/// Shared helper: discover labeled recordings and parse replay events without duplicating filtering logic.
fn load_selected_fall_recordings(
    split_filter: Option<&str>,
) -> (Vec<fall_tuner::ParsedRecording>, Vec<String>) {
    let rec_dir = fall_tuner::recordings_dir();
    let filter_lc = split_filter
        .unwrap_or("all")
        .trim()
        .to_ascii_lowercase();
    let mut parsed = Vec::new();
    let mut warnings = Vec::new();
    for meta in fall_tuner::discover_fall_sessions(&rec_dir) {
        if meta.split == "ignore" {
            continue;
        }
        if !filter_lc.is_empty() && filter_lc != "all" && meta.split != filter_lc {
            continue;
        }
        match fall_tuner::load_recording_events(&meta) {
            Ok(rec) => parsed.push(rec),
            Err(e) => warnings.push(format!("{}: {}", meta.session_id, e)),
        }
    }
    (parsed, warnings)
}

/// POST /api/v1/fall/replay — replay labeled recordings through MultiNodeAnalyzer + FallEngine.
async fn replay_fall_recordings_handler(
    State(state): State<SharedState>,
    req: Option<Json<FallReplayRequest>>,
) -> Json<serde_json::Value> {
    let req = req.map(|j| j.0).unwrap_or_default();
    let use_baseline = req.use_baseline.unwrap_or(false);
    let use_calibration = req.use_calibration.unwrap_or(true);
    let split_filter = req.split.unwrap_or_else(|| "all".to_string());

    let params = {
        let s = state.read().await;
        if use_baseline {
            multinode::FallTuningParams::default()
        } else {
            s.multinode.export_fall_params_file().params
        }
    };

    let res = tokio::task::spawn_blocking(move || {
        let (parsed, warnings) = load_selected_fall_recordings(Some(&split_filter));
        let results: Vec<fall_tuner::FallReplaySessionResult> = parsed
            .iter()
            .map(|rec| fall_tuner::replay_recording_full(rec, &params, use_calibration))
            .collect();
        let metrics = fall_tuner::summarize_session_results(&split_filter, &results, &params);
        (params, metrics, results, warnings)
    })
    .await;

    match res {
        Ok((used_params, metrics, results, warnings)) => Json(serde_json::json!({
            "success": true,
            "use_baseline": use_baseline,
            "use_calibration": use_calibration,
            "params": used_params,
            "metrics": metrics,
            "results": results,
            "warnings": warnings,
        })),
        Err(e) => Json(serde_json::json!({
            "success": false,
            "error": format!("replay task failed: {e}"),
        })),
    }
}

/// POST /api/v1/fall/tune — optimize FallTuningParams on train split and hot-reload into live FallEngine.
async fn tune_fall_params_handler(
    State(state): State<SharedState>,
    req: Option<Json<FallTuneRequest>>,
) -> Json<serde_json::Value> {
    let req = req.map(|j| j.0).unwrap_or_default();
    let save_to_disk = req.save.unwrap_or(true);
    let use_calibration = req.use_calibration.unwrap_or(true);

    let (live_fp_count, live_rec_count) = {
        let s = state.read().await;
        let cur = s.multinode.export_fall_params_file();
        (cur.false_positives_logged, cur.auto_recovered_count)
    };

    let res = tokio::task::spawn_blocking(move || {
        let params_path = MultiNodeAnalyzer::fall_params_path();
        let save_target = if save_to_disk {
            Some(params_path.as_path())
        } else {
            None
        };
        let (parsed, mut warnings) = load_selected_fall_recordings(None);
        let baseline = multinode::FallTuningParams::default();
        let mut tune_res =
            fall_tuner::tune_fall_params(&parsed, &baseline, 300, use_calibration, save_target)?;
        tune_res.warnings.append(&mut warnings);
        let loaded_file = if save_to_disk {
            std::fs::read_to_string(&params_path)
                .ok()
                .and_then(|raw| serde_json::from_str::<multinode::FallParamsFile>(&raw).ok())
        } else {
            None
        };
        Ok::<_, String>((tune_res, loaded_file))
    })
    .await;

    match res {
        Ok(Ok((tune_res, maybe_file))) => {
            if let Some(mut params_file) = maybe_file {
                params_file.false_positives_logged =
                    params_file.false_positives_logged.max(live_fp_count);
                params_file.auto_recovered_count =
                    params_file.auto_recovered_count.max(live_rec_count);
                let mut s = state.write().await;
                s.multinode.apply_fall_params_file(&params_file);
                if save_to_disk {
                    let _ = s
                        .multinode
                        .save_fall_params_to_path(&MultiNodeAnalyzer::fall_params_path());
                }
            }
            Json(serde_json::json!({
                "success": true,
                "tune": tune_res,
            }))
        }
        Ok(Err(e)) => Json(serde_json::json!({
            "success": false,
            "error": e,
        })),
        Err(e) => Json(serde_json::json!({
            "success": false,
            "error": format!("tune task failed: {e}"),
        })),
    }
}

/// Execute `scripts/telegram_alert.py --send` or `--test` without holding `state` lock.
async fn run_telegram_script_once(
    script_path: PathBuf,
    server_url: String,
    cfg: telegram::TelegramConfig,
    mode_flag: &'static str,
) -> Result<Option<i64>, String> {
    let platform = cfg.normalized_platform();
    let token = cfg.resolved_token();
    let chat_id = cfg.resolved_chat_id();
    if platform == "telegram" && (token.is_empty() || chat_id.is_empty()) {
        return Err("Chưa nhập Bot Token Telegram hoặc ID Chat người nhận (vào Cấu hình Telegram trên web)".to_string());
    }
    if platform == "sms" && cfg.emergency_phone.trim().is_empty() {
        return Err("Chưa nhập số điện thoại người nhận SMS".to_string());
    }
    let mut cmd = tokio::process::Command::new("python3");
    cmd.arg(&script_path)
        .arg(mode_flag)
        .arg("--platform")
        .arg(&platform)
        .arg("--server")
        .arg(&server_url)
        .env("ALERT_PLATFORM", &platform)
        .env("TG_BOT_TOKEN", &token)
        .env("TG_CHAT_ID", &chat_id)
        .env("TG_PERSON_NAME", &cfg.person_name)
        .env("TG_EMERGENCY_PHONE", &cfg.emergency_phone)
        .env("TG_MAPS_URL", &cfg.maps_url);

    let out = cmd
        .output()
        .await
        .map_err(|e| format!("Không chạy được telegram_alert.py: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let msg = if err.is_empty() {
            format!("telegram_alert.py exit code {:?}", out.status.code())
        } else {
            err
        };
        return Err(msg);
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let msg_id = stdout
        .lines()
        .rev()
        .find_map(|line| serde_json::from_str::<serde_json::Value>(line.trim()).ok())
        .and_then(|v| v.get("message_id").and_then(|m| m.as_i64()));
    Ok(msg_id)
}

/// Supervise `scripts/telegram_alert.py --listen` (Telegram `getUpdates` Long Polling).
/// Automatically starts/restarts whenever enabled+configured so relatives tapping
/// "✅ Đã kiểm tra" on Telegram immediately trigger `/api/v1/fall/ack`.
async fn telegram_listener_supervisor_task(
    state: SharedState,
    mut reload_rx: tokio::sync::watch::Receiver<u64>,
) {
    let mut child: Option<tokio::process::Child> = None;

    loop {
        let (enabled_ready, script_path, server_url, cfg) = {
            let s = state.read().await;
            (
                s.telegram_config.enabled
                    && s.telegram_config.normalized_platform() == "telegram"
                    && s.telegram_config.is_configured(),
                s.telegram_script_path.clone(),
                s.telegram_server_url.clone(),
                s.telegram_config.clone(),
            )
        };

        // Reap any exited child process cleanly
        if let Some(ref mut ch) = child {
            match ch.try_wait() {
                Ok(Some(status)) => {
                    warn!("Telegram Long Polling process exited ({status:?}); cleaning up");
                    child = None;
                }
                Ok(None) => {}
                Err(e) => {
                    warn!("Failed waiting Telegram Long Polling process: {e}");
                    child = None;
                }
            }
        }

        if !enabled_ready {
            if let Some(mut ch) = child.take() {
                let _ = ch.kill().await;
                let _ = ch.wait().await;
                info!("Stopped Telegram Long Polling listener (disabled or unconfigured)");
            }
            {
                let mut s = state.write().await;
                s.telegram_escalator.listener_running = false;
            }
            if reload_rx.changed().await.is_err() {
                break;
            }
            continue;
        }

        if child.is_none() {
            if !script_path.exists() {
                warn!("Telegram script not found at {}", script_path.display());
            } else {
                let mut cmd = tokio::process::Command::new("python3");
                cmd.arg(&script_path)
                    .arg("--listen")
                    .arg("--server")
                    .arg(&server_url)
                    .env("TG_BOT_TOKEN", cfg.resolved_token())
                    .env("TG_CHAT_ID", cfg.resolved_chat_id())
                    .env("SAFEWAVE_SERVER_URL", &server_url)
                    .kill_on_drop(true);
                match cmd.spawn() {
                    Ok(spawned) => {
                        info!("Started Telegram getUpdates Long Polling listener ({})", script_path.display());
                        child = Some(spawned);
                    }
                    Err(e) => {
                        error!("Failed to spawn Telegram getUpdates listener: {e}");
                    }
                }
            }
        }

        {
            let mut s = state.write().await;
            s.telegram_escalator.listener_running = child.is_some();
        }

        tokio::select! {
            res = reload_rx.changed() => {
                if res.is_err() {
                    break;
                }
                if let Some(mut ch) = child.take() {
                    let _ = ch.kill().await;
                    let _ = ch.wait().await;
                }
            }
            _ = tokio::time::sleep(Duration::from_secs(3)) => {}
        }
    }
}

/// GET /api/v1/telegram/config — fetch masked Telegram escalation config + live status.
async fn get_telegram_config(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let s = state.read().await;
    Json(serde_json::json!({
        "success": true,
        "config": s.telegram_config.to_public(),
        "telegram_alert": s.telegram_escalator.snapshot(&s.telegram_config),
    }))
}

/// POST /api/v1/telegram/config — update BotFather token, Chat ID, 10/20/30s delay & restart listener.
async fn set_telegram_config(
    State(state): State<SharedState>,
    Json(req): Json<telegram::TelegramConfigUpdate>,
) -> Json<serde_json::Value> {
    let reload_tx = {
        let mut s = state.write().await;
        if let Some(en) = req.enabled {
            s.telegram_config.enabled = en;
        }
        if let Some(ref plat) = req.platform {
            s.telegram_config.platform = telegram::normalize_platform(plat);
        }
        if let Some(delay) = req.escalation_delay_secs {
            s.telegram_config.escalation_delay_secs = telegram::normalize_delay_secs(delay);
        }
        if let Some(ref tok) = req.bot_token {
            let trimmed = tok.trim();
            if !trimmed.is_empty() {
                s.telegram_config.bot_token = trimmed.to_string();
            }
        }
        if let Some(ref cid) = req.chat_id {
            s.telegram_config.chat_id = cid.trim().to_string();
        }
        if let Some(ref name) = req.person_name {
            let trimmed = name.trim();
            if !trimmed.is_empty() {
                s.telegram_config.person_name = trimmed.to_string();
            }
        }
        if let Some(ref phone) = req.emergency_phone {
            s.telegram_config.emergency_phone = phone.trim().to_string();
        }
        if let Some(ref maps) = req.maps_url {
            s.telegram_config.maps_url = maps.trim().to_string();
        }
        let _ = s.telegram_config.save_to_disk();
        s.telegram_reload_tx.clone()
    };

    let next_ver = reload_tx.borrow().wrapping_add(1);
    let _ = reload_tx.send(next_ver);

    let s = state.read().await;
    Json(serde_json::json!({
        "success": true,
        "config": s.telegram_config.to_public(),
        "telegram_alert": s.telegram_escalator.snapshot(&s.telegram_config),
    }))
}

/// POST /api/v1/telegram/test — immediately send a test Telegram alert with confirmation button.
async fn test_telegram_alert(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let (script_path, server_url, cfg) = {
        let s = state.read().await;
        (
            s.telegram_script_path.clone(),
            s.telegram_server_url.clone(),
            s.telegram_config.clone(),
        )
    };
    let res = run_telegram_script_once(script_path, server_url, cfg, "--test").await;
    let now_ms = chrono::Utc::now().timestamp_millis() as u64;
    let mut s = state.write().await;
    match res {
        Ok(msg_id) => {
            s.telegram_escalator.last_sent_ms = Some(now_ms);
            s.telegram_escalator.last_message_id = msg_id;
            s.telegram_escalator.last_error = None;
            Json(serde_json::json!({
                "success": true,
                "message_id": msg_id,
                "telegram_alert": s.telegram_escalator.snapshot(&s.telegram_config),
            }))
        }
        Err(err) => {
            s.telegram_escalator.last_error = Some(err.clone());
            Json(serde_json::json!({
                "success": false,
                "error": err,
                "telegram_alert": s.telegram_escalator.snapshot(&s.telegram_config),
            }))
        }
    }
}

/// Shared helper: extract Stage 3 features from synchronized tensor, optionally record
/// labeled samples during active collection, and apply Random Forest + Zone Classifier inference.
fn stage3_allows_count_override(
    physics_count: usize,
    ml_count: usize,
    eval_metrics: &stage3_ml::ClassificationMetrics,
) -> bool {
    if physics_count < 2 || ml_count >= 2 {
        return true;
    }
    eval_metrics
        .classes
        .iter()
        .enumerate()
        .any(|(idx, cls)| {
            cls.trim_end_matches('p')
                .parse::<usize>()
                .map_or(false, |n| n >= 2)
                && eval_metrics
                    .confusion_matrix
                    .get(idx)
                    .map_or(false, |row| row.iter().sum::<usize>() > 0)
        })
}

fn apply_stage3_pipeline(
    s: &mut AppStateInner,
    snap: &mut MultiNodeSnapshot,
    now_ms: u64,
) {
    let tensor = s.multinode.compute_synced_tensor(now_ms);
    let mut node_inputs = [stage3_ml::NodeFeatureInput::default(); 3];
    for (ni, nid) in [1u8, 2, 3].iter().enumerate() {
        if let Some(n) = snap.nodes.iter().find(|n| n.node_id == *nid) {
            node_inputs[ni] = stage3_ml::NodeFeatureInput {
                motion_score: n.motion_score,
                static_shift: n.static_shift,
                activity_score: n.activity_score,
                db_motion_energy: n.db_motion_energy,
                edge_motion_energy: n.edge_motion_energy as f64,
            };
        }
    }
    let feats = stage3_ml::extract_stage3_features(&tensor.tensor_norm, &node_inputs);

    if s.stage3_collector.active {
        if s.stage3_collector.is_finished() {
            s.stage3_collector.stop();
        } else if !s.stage3_collector.is_in_warmup()
            && now_ms.saturating_sub(s.stage3_collector.last_capture_ms) >= 250
        {
            s.stage3_collector.last_capture_ms = now_ms;
            if snap.stage1.all_three_nodes_online && tensor.synced_ratio_pct >= 50.0 {
                let sample = stage3_ml::Stage3Sample {
                    sample_id: format!(
                        "{}_{}",
                        s.stage3_collector.session_id,
                        s.stage3_collector.captured_count + 1
                    ),
                    session_id: s.stage3_collector.session_id.clone(),
                    recorded_at_ms: now_ms,
                    split: s.stage3_collector.split.clone(),
                    true_count: s.stage3_collector.true_count,
                    true_zone: s.stage3_collector.true_zone.clone(),
                    tensor_shape: tensor.shape,
                    synced_ratio_pct: tensor.synced_ratio_pct,
                    features: feats.clone(),
                };
                if stage3_ml::append_stage3_sample(
                    std::path::Path::new(stage3_ml::STAGE3_DATASET_PATH),
                    &sample,
                )
                    .is_ok()
                {
                    s.stage3_collector.captured_count += 1;
                    // Incremental in-memory stats update (avoids re-reading 400KB JSONL from disk on poll).
                    s.stage3_dataset_stats.total_samples += 1;
                    if sample.split == "test" {
                        s.stage3_dataset_stats.test_samples += 1;
                        *s.stage3_dataset_stats
                            .test_count_distribution
                            .entry(sample.true_count.to_string())
                            .or_insert(0) += 1;
                        *s.stage3_dataset_stats
                            .test_zone_distribution
                            .entry(sample.true_zone.clone())
                            .or_insert(0) += 1;
                    } else {
                        s.stage3_dataset_stats.train_samples += 1;
                        *s.stage3_dataset_stats
                            .count_distribution
                            .entry(sample.true_count.to_string())
                            .or_insert(0) += 1;
                        *s.stage3_dataset_stats
                            .zone_distribution
                            .entry(sample.true_zone.clone())
                            .or_insert(0) += 1;
                    }
                    let dc = s.stage3_dataset_stats.count_distribution.values().filter(|&&v| v >= 2).count();
                    let dz = s.stage3_dataset_stats.zone_distribution.values().filter(|&&v| v >= 2).count();
                    s.stage3_dataset_stats.ready_for_training =
                        s.stage3_dataset_stats.train_samples >= 12 && dc >= 2 && dz >= 2;
                }
            } else {
                s.stage3_collector.skipped_unsynced += 1;
            }
        }
    }

    if let Some(ref model) = s.stage3_model {
        let live = model.predict_live(&feats);
        let ml_mode = if model.count_gate_active && model.zone_gate_active {
            "ml_rf_zone"
        } else if model.count_gate_active || model.zone_gate_active {
            "ml_partial_gated"
        } else {
            "ml_shadow_rti_guard"
        };
        snap.stage3_ml = Stage3PredictionSummary {
            model_loaded: true,
            mode: ml_mode.to_string(),
            version: model.version.clone(),
            trained_at: model.trained_at.clone(),
            count_gate_active: model.count_gate_active,
            zone_gate_active: model.zone_gate_active,
            person_count: Some(live.person_count),
            count_confidence: live.count_confidence,
            count_probs: live.count_probs.clone(),
            zone_id: Some(live.zone_id.clone()),
            zone_name: Some(live.zone_name.clone()),
            zone_confidence: live.zone_confidence,
            zone_probs: live.zone_probs.clone(),
        };

        // Safety gate: only override person_count / position when the trained model
        // passed holdout validation (>=72% count acc & >=0.68 F1; >=70% zone acc).
        // Protect genuine calm seated occupancy: never let an ambiguous ML "0p" vote
        // erase calibrated body shift / breathing presence unless room metrics are truly empty or >= 92% certain.
        if model.count_gate_active && live.count_confidence >= 0.60 {
            let max_mot = snap.nodes.iter().filter(|n| n.online).map(|n| n.motion_score).fold(0.0_f64, f64::max);
            let max_shift = snap.nodes.iter().filter(|n| n.online).map(|n| n.static_shift).fold(0.0_f64, f64::max);
            let allow_zero = live.person_count > 0
                || !snap.presence
                || live.count_confidence >= 0.92
                || (max_mot < 0.015 && max_shift < 0.045);
            let allow_multi_override = stage3_allows_count_override(
                snap.person_count,
                live.person_count,
                &model.train_evaluation.count_metrics,
            );
            if allow_zero && allow_multi_override {
                snap.person_count = live.person_count;
                snap.person_count_confidence = live.count_confidence;
                snap.presence = live.person_count > 0;
                if live.person_count == 0 {
                    snap.tracked_persons.clear();
                }
            }
        }
        if model.zone_gate_active && snap.person_count == 1 && live.zone_confidence >= 0.65 && !snap.spatial_anchors.active {
            let best_rssi = snap
                .nodes
                .iter()
                .filter(|n| n.online && n.rssi_dbm < 0.0)
                .map(|n| n.rssi_dbm)
                .fold(f64::NEG_INFINITY, f64::max);
            let desk_calm_strong = best_rssi.is_finite()
                && snap.nodes.iter().any(|n| {
                    n.online
                        && n.node_id == 1
                        && n.rssi_dbm < 0.0
                        && (best_rssi - n.rssi_dbm) <= 3.0
                        && n.static_shift >= 0.10
                        && n.motion_score < 0.08
                })
                && snap.nodes.iter().any(|n| {
                    n.online && n.node_id == 2 && n.db_motion_energy < 0.20 && n.motion_score < 0.10
                })
                && snap.nodes.iter().any(|n| {
                    n.online
                        && n.node_id == 3
                        && n.rssi_dbm < 0.0
                        && (best_rssi - n.rssi_dbm) > 16.0
                        && n.edge_motion_energy < 4.5
                });
            if let Some(first) = snap.tracked_persons.first_mut() {
                let block_rear_fade_override =
                    live.zone_id == "rear" && first.y_m < 1.35 && desk_calm_strong;
                if !block_rear_fade_override {
                    first.zone = live.zone_name.clone();
                    if let Some((ax, ay)) = stage3_ml::zone_anchor_xy(&live.zone_id) {
                        first.x_m = (first.x_m * 0.85 + ax * 0.15).clamp(0.25, snap.room_config.width_m - 0.25);
                        first.y_m = (first.y_m * 0.85 + ay * 0.15).clamp(0.25, snap.room_config.height_m - 0.25);
                    }
                }
            }
        }
    } else {
        snap.stage3_ml.mode = "heuristic_wait_train".to_string();
    }
}

/// GET /api/v1/multinode/status — full multi-node fusion snapshot.
async fn multinode_status(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let now_ms = chrono::Utc::now().timestamp_millis() as u64;
    let mut s = state.write().await;
    let mut snap = s.multinode.compute_snapshot(now_ms);
    apply_stage3_pipeline(&mut s, &mut snap, now_ms);
    let tg_snap = s.telegram_escalator.snapshot(&s.telegram_config);
    Json(serde_json::json!({
        "success": true,
        "multinode": snap,
        "telegram_alert": tg_snap,
    }))
}

/// GET /api/v1/multinode/tensor — Stage 2 synchronized & normalized `[20, 3, 64]` CSI tensor.
async fn multinode_tensor(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let now_ms = chrono::Utc::now().timestamp_millis() as u64;
    let s = state.read().await;
    let tensor = s.multinode.compute_synced_tensor(now_ms);
    Json(serde_json::json!({
        "success": true,
        "tensor": tensor,
    }))
}

#[derive(Debug, Deserialize)]
struct AnchorCaptureRequest {
    node_id: u8,
    #[serde(default)]
    warmup_secs: Option<u64>,
    #[serde(default)]
    duration_secs: Option<u64>,
}

/// GET /api/v1/anchors/status — inspect captured 3-vertex spatial anchor fingerprints.
async fn anchors_status_handler(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let now_ms = chrono::Utc::now().timestamp_millis() as u64;
    let s = state.read().await;
    Json(serde_json::json!({
        "success": true,
        "spatial_anchors": s.multinode.anchor_status(now_ms),
    }))
}

/// POST /api/v1/anchors/capture — record a vertex RF fingerprint (e.g. sitting at Node 1, Node 2, or Node 3).
async fn anchors_capture_handler(
    State(state): State<SharedState>,
    Json(req): Json<AnchorCaptureRequest>,
) -> Json<serde_json::Value> {
    if !(1..=3).contains(&req.node_id) {
        return Json(serde_json::json!({
            "success": false,
            "error": "node_id phải nằm trong khoảng 1..=3",
        }));
    }
    let default_warmup = if req.node_id == 1 { 0 } else { 4 };
    let warmup_secs = req.warmup_secs.unwrap_or(default_warmup).min(15);
    let duration_secs = req.duration_secs.unwrap_or(5).clamp(2, 30);
    let now_ms = chrono::Utc::now().timestamp_millis() as u64;
    let mut s = state.write().await;
    s.multinode.start_anchor_capture(req.node_id, warmup_secs, duration_secs, now_ms);
    let status = s.multinode.anchor_status(now_ms);
    Json(serde_json::json!({
        "success": true,
        "spatial_anchors": status,
    }))
}

/// POST /api/v1/anchors/clear — clear learned 3-vertex spatial anchors and return to pure RTI weights.
async fn anchors_clear_handler(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let now_ms = chrono::Utc::now().timestamp_millis() as u64;
    let mut s = state.write().await;
    s.multinode.clear_spatial_anchors();
    Json(serde_json::json!({
        "success": true,
        "spatial_anchors": s.multinode.anchor_status(now_ms),
    }))
}

/// GET /api/v1/stage3/status — Stage 3 collector status, cached dataset counts, and trained model summary.
async fn stage3_status_handler(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let mut s = state.write().await;
    if s.stage3_collector.active && s.stage3_collector.is_finished() {
        s.stage3_collector.stop();
    }
    let dataset_stats = s.stage3_dataset_stats.clone();
    let collector = s.stage3_collector.status();
    let model_info = s.stage3_model.as_ref().map(|m| {
        serde_json::json!({
            "loaded": true,
            "version": m.version,
            "trained_at": m.trained_at,
            "train_sample_count": m.train_sample_count,
            "count_gate_active": m.count_gate_active,
            "zone_gate_active": m.zone_gate_active,
            "train_evaluation": m.train_evaluation,
            "holdout_evaluation": m.holdout_evaluation,
            "top_count_features": m.top_count_features,
            "top_zone_features": m.top_zone_features,
        })
    });
    Json(serde_json::json!({
        "success": true,
        "collector": collector,
        "dataset": dataset_stats,
        "model": model_info,
    }))
}

/// POST /api/v1/stage3/collect/start — begin collecting synchronized labeled tensors for Stage 3.
async fn stage3_collect_start(
    State(state): State<SharedState>,
    Json(body): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    let true_count = body
        .get("true_count")
        .and_then(|v| v.as_u64())
        .unwrap_or(1)
        .min(3) as usize;
    let true_zone = body
        .get("true_zone")
        .and_then(|v| v.as_str())
        .unwrap_or(if true_count == 0 { "empty" } else { "center" })
        .to_string();
    let split = body
        .get("split")
        .and_then(|v| v.as_str())
        .unwrap_or("train")
        .to_string();
    let warmup_secs = body
        .get("warmup_secs")
        .and_then(|v| v.as_u64())
        .unwrap_or(5);
    let duration_secs = body
        .get("duration_secs")
        .and_then(|v| v.as_u64())
        .unwrap_or(10);
    let session_id = body
        .get("session_id")
        .and_then(|v| v.as_str())
        .map(|v| v.to_string())
        .unwrap_or_else(|| {
            format!(
                "s3_{}_{}p_{}_{}",
                split,
                true_count,
                stage3_ml::canonical_zone_id(&true_zone),
                chrono_timestamp()
            )
        });

    let mut s = state.write().await;
    s.stage3_collector
        .start(session_id, split, true_count, true_zone, warmup_secs, duration_secs);
    let status = s.stage3_collector.status();
    Json(serde_json::json!({
        "success": true,
        "collector": status,
    }))
}

/// POST /api/v1/stage3/collect/stop — stop active Stage 3 collection early.
async fn stage3_collect_stop(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let mut s = state.write().await;
    s.stage3_collector.stop();
    let samples = stage3_ml::load_stage3_samples(std::path::Path::new(stage3_ml::STAGE3_DATASET_PATH))
        .unwrap_or_default();
    s.stage3_dataset_stats = stage3_ml::compute_dataset_stats(&samples);
    let status = s.stage3_collector.status();
    Json(serde_json::json!({
        "success": true,
        "collector": status,
    }))
}

/// POST /api/v1/stage3/collect/clear — remove collected samples (all or by session_id).
async fn stage3_collect_clear(
    State(state): State<SharedState>,
    Json(body): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    let mut s = state.write().await;
    let sid = body.get("session_id").and_then(|v| v.as_str());
    match stage3_ml::clear_stage3_samples(std::path::Path::new(stage3_ml::STAGE3_DATASET_PATH), sid) {
        Ok(removed) => {
            let samples = stage3_ml::load_stage3_samples(std::path::Path::new(stage3_ml::STAGE3_DATASET_PATH))
                .unwrap_or_default();
            s.stage3_dataset_stats = stage3_ml::compute_dataset_stats(&samples);
            Json(serde_json::json!({ "success": true, "removed": removed }))
        }
        Err(e) => Json(serde_json::json!({ "success": false, "error": e.to_string() })),
    }
}

/// POST /api/v1/stage3/train — train Random Forest (0..3) & Zone Classifier and hot-load into server.
async fn stage3_train_handler(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let samples = match stage3_ml::load_stage3_samples(std::path::Path::new(stage3_ml::STAGE3_DATASET_PATH)) {
        Ok(v) => v,
        Err(e) => {
            return Json(serde_json::json!({
                "success": false,
                "error": format!("Không đọc được dataset: {e}"),
            }));
        }
    };
    let trained_at = chrono::Utc::now().to_rfc3339();
    let bundle = match stage3_ml::Stage3ModelBundle::train_from_samples(&samples, trained_at) {
        Ok(b) => b,
        Err(e) => {
            return Json(serde_json::json!({
                "success": false,
                "error": e,
            }));
        }
    };
    if let Err(e) = bundle.save_to_file(std::path::Path::new(stage3_ml::STAGE3_MODEL_PATH)) {
        warn!("Failed to persist Stage 3 model bundle: {e}");
    }
    let summary = serde_json::json!({
        "version": bundle.version,
        "trained_at": bundle.trained_at,
        "train_sample_count": bundle.train_sample_count,
        "count_gate_active": bundle.count_gate_active,
        "zone_gate_active": bundle.zone_gate_active,
        "train_evaluation": bundle.train_evaluation,
        "holdout_evaluation": bundle.holdout_evaluation,
        "top_count_features": bundle.top_count_features,
        "top_zone_features": bundle.top_zone_features,
    });
    let mut s = state.write().await;
    s.stage3_dataset_stats = stage3_ml::compute_dataset_stats(&samples);
    s.stage3_model = Some(bundle);
    Json(serde_json::json!({
        "success": true,
        "report": summary,
    }))
}

/// POST /api/v1/stage3/evaluate — evaluate loaded Stage 3 models on independent test sessions.
async fn stage3_evaluate_handler(
    State(state): State<SharedState>,
    Json(body): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    let only_test = body
        .get("only_test_split")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let samples = stage3_ml::load_stage3_samples(std::path::Path::new(stage3_ml::STAGE3_DATASET_PATH))
        .unwrap_or_default();
    let s = state.read().await;
    let Some(ref model) = s.stage3_model else {
        return Json(serde_json::json!({
            "success": false,
            "error": "Chưa có mô hình Random Forest + Zone Classifier nào được huấn luyện.",
        }));
    };
    match model.evaluate_samples(&samples, only_test) {
        Ok(report) => Json(serde_json::json!({ "success": true, "report": report })),
        Err(e) => Json(serde_json::json!({ "success": false, "error": e })),
    }
}

/// GET /api/v1/wasm-events — latest WASM events from ESP32 (ADR-040).
async fn wasm_events_endpoint(State(state): State<SharedState>) -> Json<serde_json::Value> {
    let s = state.read().await;
    match &s.latest_wasm_events {
        Some(w) => Json(serde_json::json!({
            "status": "ok",
            "wasm_events": w,
        })),
        None => Json(serde_json::json!({
            "status": "no_data",
            "wasm_events": null,
            "message": "No WASM output packet received yet. Upload and start a .wasm module on the ESP32.",
        })),
    }
}

async fn info_page() -> Html<String> {
    Html(
        "<!DOCTYPE html><html lang=\"vi\"><head>\
         <meta charset=\"UTF-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\">\
         <title>SafeWave WiFi-CSI Sensing Server</title>\
         <style>body{font-family:system-ui,-apple-system,sans-serif;background:#06101d;color:#f3f8ff;padding:20px;line-height:1.5}a{color:#72beff}</style>\
         </head><body>\
         <h1>SafeWave WiFi-CSI Sensing Server</h1>\
         <p>Rust + Axum Multi-Node Runtime</p>\
         <ul>\
         <li><a href='/ui/live-focus.html'>/ui/live-focus.html</a> — SafeWave Realtime Focus UI</li>\
         <li><a href='/health'>/health</a> — Server health</li>\
         <li><a href='/api/v1/multinode/status'>/api/v1/multinode/status</a> — Multi-node RTI &amp; fall status</li>\
         <li><a href='/api/v1/sensing/latest'>/api/v1/sensing/latest</a> — Latest sensing data</li>\
         <li><a href='/api/v1/vital-signs'>/api/v1/vital-signs</a> — Vital sign estimates (HR/RR)</li>\
         </ul>\
         </body></html>".to_string()
    )
}

// ── UDP receiver task ────────────────────────────────────────────────────────

async fn udp_receiver_task(state: SharedState, udp_port: u16) {
    let addr = format!("0.0.0.0:{udp_port}");
    let socket = match UdpSocket::bind(&addr).await {
        Ok(s) => {
            info!("UDP listening on {addr} for ESP32 CSI frames");
            s
        }
        Err(e) => {
            error!("Failed to bind UDP {addr}: {e}");
            return;
        }
    };

    let mut buf = [0u8; 2048];
    loop {
        match socket.recv_from(&mut buf).await {
            Ok((len, src)) => {
                // ADR-039: Try edge vitals packet first (magic 0xC511_0002).
                if let Some(vitals) = parse_esp32_vitals(&buf[..len]) {
                    debug!("ESP32 vitals from {src}: node={} br={:.1} hr={:.1} pres={}",
                           vitals.node_id, vitals.breathing_rate_bpm,
                           vitals.heartrate_bpm, vitals.presence);
                    let now_ms = chrono::Utc::now().timestamp_millis() as u64;
                    let mut s = state.write().await;
                    let info = EdgeVitalsInfo {
                        node_id: vitals.node_id,
                        presence: vitals.presence,
                        fall_detected: vitals.fall_detected,
                        motion: vitals.motion,
                        breathing_rate_bpm: vitals.breathing_rate_bpm,
                        heartrate_bpm: vitals.heartrate_bpm,
                        rssi: vitals.rssi,
                        n_persons: vitals.n_persons,
                        motion_energy: vitals.motion_energy,
                        presence_score: vitals.presence_score,
                        timestamp_ms: vitals.timestamp_ms,
                        received_at_ms: now_ms,
                    };
                    if let Some(ref raw_tx) = s.recording_raw_tx {
                        if let Ok(line) = serde_json::to_string(&serde_json::json!({
                            "type": "edge_vitals",
                            "ts_ms": now_ms,
                            "ip": src.ip().to_string(),
                            "source_addr": src.to_string(),
                            "node_id": info.node_id,
                            "presence": info.presence,
                            "fall_detected": info.fall_detected,
                            "motion": info.motion,
                            "breathing_rate_bpm": info.breathing_rate_bpm,
                            "heartrate_bpm": info.heartrate_bpm,
                            "rssi": info.rssi,
                            "n_persons": info.n_persons,
                            "motion_energy": info.motion_energy,
                            "presence_score": info.presence_score,
                            "timestamp_ms": info.timestamp_ms,
                        })) {
                            let _ = raw_tx.send(line);
                        }
                    }
                    s.multinode.ingest_edge_vitals(
                        src.ip().to_string(),
                        src.to_string(),
                        info,
                    );
                    s.edge_vitals = Some(vitals);
                    continue;
                }

                // ADR-040: Try WASM output packet (magic 0xC511_0004).
                if let Some(wasm_output) = parse_wasm_output(&buf[..len]) {
                    debug!("WASM output from {src}: node={} module={} events={}",
                           wasm_output.node_id, wasm_output.module_id,
                           wasm_output.events.len());
                    let mut s = state.write().await;
                    // Broadcast WASM events via WebSocket.
                    if let Ok(json) = serde_json::to_string(&serde_json::json!({
                        "type": "wasm_event",
                        "node_id": wasm_output.node_id,
                        "module_id": wasm_output.module_id,
                        "events": wasm_output.events,
                    })) {
                        let _ = s.tx.send(json);
                    }
                    s.latest_wasm_events = Some(wasm_output);
                    continue;
                }

                if let Some(frame) = parse_esp32_frame(&buf[..len]) {
                    debug!("ESP32 frame from {src}: node={}, subs={}, seq={}",
                           frame.node_id, frame.n_subcarriers, frame.sequence);

                    let now_ms = chrono::Utc::now().timestamp_millis() as u64;
                    let mut s = state.write().await;
                    s.source = "esp32".to_string();

                    // Capture raw CSI frame (amplitude + phase + sequence) when session recording is active.
                    if let Some(ref raw_tx) = s.recording_raw_tx {
                        if let Ok(line) = serde_json::to_string(&serde_json::json!({
                            "type": "raw_csi_frame",
                            "ts_ms": now_ms,
                            "ip": src.ip().to_string(),
                            "source_addr": src.to_string(),
                            "node_id": frame.node_id,
                            "rssi": frame.rssi,
                            "noise_floor": frame.noise_floor,
                            "amplitudes": frame.amplitudes,
                            "phases": frame.phases,
                            "sequence": frame.sequence,
                        })) {
                            let _ = raw_tx.send(line);
                        }
                    }

                    // Feed isolated per-node runtime pipeline (with sequence tracking for packet loss).
                    s.multinode.ingest_csi_frame_with_seq(
                        src.ip().to_string(),
                        src.to_string(),
                        frame.node_id,
                        frame.rssi,
                        frame.noise_floor,
                        &frame.amplitudes,
                        &frame.phases,
                        Some(frame.sequence),
                        now_ms,
                    );
                    s.frame_history.push_back(frame.amplitudes.clone());
                    if s.frame_history.len() > FRAME_HISTORY_CAPACITY {
                        s.frame_history.pop_front();
                    }

                    // Only build an immediate initial SensingUpdate before the first 10 Hz tick;
                    // steady-state snapshots, ML inference, and WebSocket broadcasts run at 10 Hz
                    // inside broadcast_tick_task to keep server CPU and browser rendering smooth.
                    if s.latest_update.is_none() {
                        let mut snap = s.multinode.compute_snapshot(now_ms);
                        apply_stage3_pipeline(&mut s, &mut snap, now_ms);
                        let (mut features, mut classification, breathing_rate_hz, sub_variances, _) =
                            extract_features_from_frame(&frame, &s.frame_history, 10.0);
                        classification.presence = snap.presence;
                        classification.motion_level = snap.motion_level.clone();
                        classification.confidence = snap.confidence;
                        let vitals = snap.combined_vitals.clone();
                        s.latest_vitals = vitals.clone();
                        let update = SensingUpdate {
                            msg_type: "sensing_update".to_string(),
                            timestamp: now_ms as f64 / 1000.0,
                            source: "esp32".to_string(),
                            tick: s.tick,
                            nodes: snap
                                .nodes
                                .iter()
                                .filter(|n| n.online)
                                .map(|n| NodeInfo {
                                    node_id: n.node_id,
                                    rssi_dbm: n.rssi_dbm,
                                    position: n.position,
                                    amplitude: n.amplitude.clone(),
                                    subcarrier_count: n.subcarrier_count,
                                    source_addr: Some(n.source_addr.clone()),
                                    packet_rate_hz: Some(n.packet_rate_hz),
                                    frames_received: Some(n.frames_received),
                                    online: Some(n.online),
                                })
                                .collect(),
                            features: features.clone(),
                            classification,
                            signal_field: generate_signal_field(
                                features.mean_rssi, 0.1, breathing_rate_hz,
                                features.variance.min(1.0), &sub_variances,
                            ),
                            vital_signs: Some(vitals),
                            enhanced_motion: None,
                            enhanced_breathing: None,
                            posture: snap.tracked_persons.first().map(|p| p.posture_state.clone()),
                            signal_quality_score: None,
                            quality_verdict: None,
                            bssid_count: Some(snap.active_node_count),
                            pose_keypoints: None,
                            model_status: None,
                            persons: None,
                            estimated_persons: if snap.person_count > 0 { Some(snap.person_count) } else { None },
                            multinode: Some(snap),
                            telegram_alert: None,
                        };
                        s.latest_update = Some(update);
                    }
                }
            }
            Err(e) => {
                warn!("UDP recv error: {e}");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
}

// ── Simulated data task ──────────────────────────────────────────────────────

async fn simulated_data_task(state: SharedState, tick_ms: u64) {
    let mut interval = tokio::time::interval(Duration::from_millis(tick_ms));
    info!("Simulated data source active (tick={}ms)", tick_ms);

    loop {
        interval.tick().await;

        let mut s = state.write().await;
        s.tick += 1;
        let tick = s.tick;

        let frame = generate_simulated_frame(tick);

        // Append current amplitudes to history before feature extraction.
        s.frame_history.push_back(frame.amplitudes.clone());
        if s.frame_history.len() > FRAME_HISTORY_CAPACITY {
            s.frame_history.pop_front();
        }

        let sample_rate_hz = 1000.0 / tick_ms as f64;
        let (features, mut classification, breathing_rate_hz, sub_variances, raw_motion) =
            extract_features_from_frame(&frame, &s.frame_history, sample_rate_hz);
        smooth_and_classify(&mut s, &mut classification, raw_motion);

        s.rssi_history.push_back(features.mean_rssi);
        if s.rssi_history.len() > 60 {
            s.rssi_history.pop_front();
        }

        let motion_score = if classification.motion_level == "active" { 0.8 }
            else if classification.motion_level == "present_still" { 0.3 }
            else { 0.05 };

        let raw_vitals = s.vital_detector.process_frame(
            &frame.amplitudes,
            &frame.phases,
        );
        let vitals = smooth_vitals(&mut s, &raw_vitals);
        s.latest_vitals = vitals.clone();

        let frame_amplitudes = frame.amplitudes.clone();
        let frame_n_sub = frame.n_subcarriers;

        // Multi-person estimation with temporal smoothing.
        let raw_score = compute_person_score(&features);
        s.smoothed_person_score = s.smoothed_person_score * 0.85 + raw_score * 0.15;
        let est_persons = if classification.presence {
            score_to_person_count(s.smoothed_person_score)
        } else {
            0
        };

        let mut update = SensingUpdate {
            msg_type: "sensing_update".to_string(),
            timestamp: chrono::Utc::now().timestamp_millis() as f64 / 1000.0,
            source: "simulated".to_string(),
            tick,
            nodes: vec![NodeInfo {
                node_id: 1,
                rssi_dbm: features.mean_rssi,
                position: [2.0, 0.0, 1.5],
                amplitude: frame_amplitudes,
                subcarrier_count: frame_n_sub as usize,
                source_addr: None,
                packet_rate_hz: None,
                frames_received: None,
                online: Some(true),
            }],
            features: features.clone(),
            classification,
            signal_field: generate_signal_field(
                features.mean_rssi, motion_score, breathing_rate_hz,
                features.variance.min(1.0), &sub_variances,
            ),
            vital_signs: Some(vitals),
            enhanced_motion: None,
            enhanced_breathing: None,
            posture: None,
            signal_quality_score: None,
            quality_verdict: None,
            bssid_count: None,
            pose_keypoints: None,
            model_status: None,
            persons: None,
            estimated_persons: if est_persons > 0 { Some(est_persons) } else { None },
            multinode: None,
            telegram_alert: None,
        };

        // Populate persons from the sensing update.
        let persons = derive_pose_from_sensing(&update);
        if !persons.is_empty() {
            update.persons = Some(persons);
        }

        if update.classification.presence {
            s.total_detections += 1;
        }
        if let Ok(json) = serde_json::to_string(&update) {
            let _ = s.tx.send(json);
        }
        s.latest_update = Some(update);
    }
}

// ── Broadcast tick task (for ESP32 mode, sends buffered state) ───────────────

async fn broadcast_tick_task(state: SharedState, tick_ms: u64) {
    let mut interval = tokio::time::interval(Duration::from_millis(tick_ms));

    loop {
        interval.tick().await;
        let now_ms = chrono::Utc::now().timestamp_millis() as u64;
        let mut s = state.write().await;
        if s.latest_update.is_none() {
            continue;
        }
        let mut snap = s.multinode.compute_snapshot(now_ms);
        apply_stage3_pipeline(&mut s, &mut snap, now_ms);
        s.tick += 1;
        let tick = s.tick;
        let vitals = snap.combined_vitals.clone();
        s.latest_vitals = vitals.clone();
        let online_rssi: Vec<f64> = snap
            .nodes
            .iter()
            .filter(|n| n.online && n.rssi_dbm < 0.0)
            .map(|n| n.rssi_dbm)
            .collect();
        let mean_rssi = if !online_rssi.is_empty() {
            online_rssi.iter().sum::<f64>() / online_rssi.len() as f64
        } else {
            -55.0
        };
        s.rssi_history.push_back(mean_rssi);
        if s.rssi_history.len() > 60 {
            s.rssi_history.pop_front();
        }
        if snap.presence {
            s.total_detections += 1;
        }
        let mut dispatch_args: Option<(telegram::TelegramDispatchJob, PathBuf, String, telegram::TelegramConfig)> = None;
        let inner = &mut *s;
        if let Some(mut update) = inner.latest_update.clone() {
            let mut snap_mut = snap;
            if let Some(job) = inner.telegram_escalator.tick(
                &inner.telegram_config,
                &snap_mut.fall.status,
                snap_mut.fall.triggered_at_ms,
                now_ms,
            ) {
                dispatch_args = Some((
                    job,
                    inner.telegram_script_path.clone(),
                    inner.telegram_server_url.clone(),
                    inner.telegram_config.clone(),
                ));
            }
            let tg_snap = inner.telegram_escalator.snapshot(&inner.telegram_config);

            update.tick = tick;
            update.timestamp = now_ms as f64 / 1000.0;
            update.features.mean_rssi = mean_rssi;
            update.vital_signs = Some(vitals);
            update.classification.presence = snap_mut.presence;
            update.classification.motion_level = snap_mut.motion_level.clone();
            update.classification.confidence = snap_mut.confidence;
            update.posture = snap_mut.tracked_persons.first().map(|p| p.posture_state.clone());
            update.estimated_persons = if snap_mut.person_count > 0 {
                Some(snap_mut.person_count)
            } else {
                None
            };
            update.bssid_count = Some(snap_mut.active_node_count);
            update.signal_field.values.clear();
            update.nodes = snap_mut
                .nodes
                .iter()
                .filter(|n| n.online)
                .map(|n| NodeInfo {
                    node_id: n.node_id,
                    rssi_dbm: n.rssi_dbm,
                    position: n.position,
                    amplitude: Vec::new(),
                    subcarrier_count: n.subcarrier_count,
                    source_addr: Some(n.source_addr.clone()),
                    packet_rate_hz: Some(n.packet_rate_hz),
                    frames_received: Some(n.frames_received),
                    online: Some(n.online),
                })
                .collect();
            for n in &mut snap_mut.nodes {
                n.amplitude.clear();
            }
            update.multinode = Some(snap_mut);
            update.telegram_alert = Some(tg_snap);
            if inner.tx.receiver_count() > 0 {
                if let Ok(json) = serde_json::to_string(&update) {
                    let _ = inner.tx.send(json);
                }
            }
            inner.latest_update = Some(update);
        }
        drop(s);

        if let Some((job, script_path, server_url, cfg)) = dispatch_args {
            let state_clone = state.clone();
            tokio::spawn(async move {
                info!("Escalating unacknowledged fall alert to Telegram (epoch={})", job.alert_epoch_ms);
                let res = run_telegram_script_once(script_path, server_url, cfg, "--send").await;
                let done_ms = chrono::Utc::now().timestamp_millis() as u64;
                if let Err(ref e) = res {
                    warn!("Telegram escalation failed: {e}");
                } else {
                    info!("Telegram fall alert delivered: {:?}", res);
                }
                let mut s = state_clone.write().await;
                s.telegram_escalator.finish_dispatch(job.alert_epoch_ms, done_ms, res);
            });
        }
    }
}

// ── Main ─────────────────────────────────────────────────────────────────────

#[tokio::main]
async fn main() {
    // Initialize tracing
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,tower_http=debug".into()),
        )
        .init();

    let args = Args::parse();

    // Handle --benchmark mode: run vital sign benchmark and exit
    if args.benchmark {
        eprintln!("Running vital sign detection benchmark (1000 frames)...");
        let (total, per_frame) = vital_signs::run_benchmark(1000);
        eprintln!();
        eprintln!("Summary: {} total, {} per frame",
            format!("{total:?}"), format!("{per_frame:?}"));
        return;
    }

    info!("SafeWave Sensing Server (Rust + Axum)");
    info!("  HTTP:      http://localhost:{}", args.http_port);
    info!("  WebSocket: ws://localhost:{}/ws/sensing", args.ws_port);
    info!("  UDP:       0.0.0.0:{} (ESP32 CSI)", args.udp_port);
    info!("  UI path:   {}", args.ui_path.display());
    info!("  Source:    {}", args.source);

    // Auto-detect data source
    let source = match args.source.as_str() {
        "auto" => {
            info!("Auto-detecting data source...");
            if probe_esp32(args.udp_port).await {
                info!("  ESP32 CSI detected on UDP :{}", args.udp_port);
                "esp32"
            } else if probe_windows_wifi().await {
                info!("  Windows WiFi detected");
                "wifi"
            } else {
                info!("  No hardware detected, using simulation");
                "simulate"
            }
        }
        other => other,
    };

    info!("Data source: {source}");

    // Shared state
    // Vital sign sample rate derives from tick interval (e.g. 500ms tick => 2 Hz)
    let vital_sample_rate = 1000.0 / args.tick_ms as f64;
    info!("Vital sign detector sample rate: {vital_sample_rate:.1} Hz");

    // Ensure data directories exist for models and recordings
    let _ = std::fs::create_dir_all("data/models");
    let _ = std::fs::create_dir_all("data/recordings");

    let initial_recordings = scan_recording_files();
    info!("Discovered {} recording files", initial_recordings.len());

    let (telegram_reload_tx, telegram_reload_rx) = tokio::sync::watch::channel(0u64);
    let initial_telegram_cfg = telegram::TelegramConfig::load_or_default();
    let telegram_script_path = telegram::resolve_telegram_script_path(&args.ui_path);
    let telegram_server_url = format!("http://127.0.0.1:{}", args.http_port);

    let (tx, _) = broadcast::channel::<String>(256);
    let state: SharedState = Arc::new(RwLock::new(AppStateInner {
        latest_update: None,
        rssi_history: VecDeque::new(),
        frame_history: VecDeque::new(),
        tick: 0,
        source: source.into(),
        tx,
        total_detections: 0,
        start_time: std::time::Instant::now(),
        vital_detector: VitalSignDetector::new(vital_sample_rate),
        latest_vitals: VitalSigns::default(),
        smoothed_person_score: 0.0,
        smoothed_motion: 0.0,
        current_motion_level: "absent".to_string(),
        debounce_counter: 0,
        debounce_candidate: "absent".to_string(),
        baseline_motion: 0.0,
        baseline_frames: 0,
        smoothed_hr: 0.0,
        smoothed_br: 0.0,
        smoothed_hr_conf: 0.0,
        smoothed_br_conf: 0.0,
        hr_buffer: VecDeque::with_capacity(8),
        br_buffer: VecDeque::with_capacity(8),
        edge_vitals: None,
        latest_wasm_events: None,
        // Recording
        recordings: initial_recordings,
        recording_active: false,
        recording_start_time: None,
        recording_current_id: None,
        recording_stop_tx: None,
        recording_raw_tx: None,
        stage3_collector: stage3_ml::Stage3Collector::default(),
        stage3_dataset_stats: stage3_ml::compute_dataset_stats(
            &stage3_ml::load_stage3_samples(std::path::Path::new(stage3_ml::STAGE3_DATASET_PATH))
                .unwrap_or_default(),
        ),
        stage3_model: stage3_ml::Stage3ModelBundle::load_from_file(std::path::Path::new(stage3_ml::STAGE3_MODEL_PATH)).ok().map(|m| {
            info!("Loaded Stage 3 RF + Zone bundle ({}, {} train samples)", m.version, m.train_sample_count);
            m
        }),
        multinode: MultiNodeAnalyzer::new_with_persistence(RoomConfig::load_or_default()),
        telegram_config: initial_telegram_cfg,
        telegram_escalator: telegram::TelegramEscalator::new(),
        telegram_script_path,
        telegram_server_url,
        telegram_reload_tx,
    }));

    // Start managed Telegram Long Polling listener supervisor
    tokio::spawn(telegram_listener_supervisor_task(state.clone(), telegram_reload_rx));

    // Start background tasks based on source
    match source {
        "esp32" => {
            tokio::spawn(udp_receiver_task(state.clone(), args.udp_port));
            tokio::spawn(broadcast_tick_task(state.clone(), args.tick_ms));
        }
        "wifi" => {
            tokio::spawn(windows_wifi_task(state.clone(), args.tick_ms));
        }
        _ => {
            tokio::spawn(simulated_data_task(state.clone(), args.tick_ms));
        }
    }

    // ADR-050: Parse bind address once, use for all listeners
    let bind_ip: std::net::IpAddr = args.bind_addr.parse()
        .expect("Invalid --bind-addr (use 127.0.0.1 or 0.0.0.0)");

    // WebSocket server on dedicated port (8765)
    let ws_state = state.clone();
    let ws_app = Router::new()
        .route("/ws/sensing", get(ws_sensing_handler))
        .route("/health", get(health))
        .with_state(ws_state);

    let ws_addr = SocketAddr::from((bind_ip, args.ws_port));
    let ws_listener = tokio::net::TcpListener::bind(ws_addr).await
        .expect("Failed to bind WebSocket port");
    info!("WebSocket server listening on {ws_addr}");

    tokio::spawn(async move {
        axum::serve(ws_listener, ws_app).await.unwrap();
    });

    // HTTP server (serves UI + full DensePose-compatible REST API)
    let ui_path = args.ui_path.clone();
    let http_app_api = Router::new()
        .route("/info", get(info_page))
        // Health endpoints (DensePose-compatible)
        .route("/health", get(health))
        .route("/health/health", get(health_system))
        .route("/health/live", get(health_live))
        .route("/health/ready", get(health_ready))
        .route("/health/version", get(health_version))
        .route("/health/metrics", get(health_metrics))
        // API info
        .route("/api/v1/info", get(api_info))
        .route("/api/v1/status", get(health_ready))
        .route("/api/v1/metrics", get(health_metrics))
        // Sensing endpoints
        .route("/api/v1/sensing/latest", get(latest))
        // Vital sign endpoints
        .route("/api/v1/vital-signs", get(vital_signs_endpoint))
        .route("/api/v1/edge-vitals", get(edge_vitals_endpoint))
        .route("/api/v1/wasm-events", get(wasm_events_endpoint))
        // Multi-node RTI, room layout, calibration & fall control endpoints
        .route("/api/v1/room/config", get(get_room_config).post(set_room_config))
        .route("/api/v1/calibrate/start", post(start_calibration))
        .route("/api/v1/calibrate/status", get(get_calibration_status))
        .route("/api/v1/fall/ack", post(ack_fall_alert))
        .route("/api/v1/fall/false-positive", post(report_fall_false_positive))
        .route("/api/v1/fall/false-positive/undo", post(undo_fall_false_positive))
        .route("/api/v1/fall/reset", post(reset_fall_handler))
        .route("/api/v1/fall/params", get(get_fall_params_handler))
        .route("/api/v1/fall/recordings", get(list_fall_recordings_handler))
        .route("/api/v1/fall/recordings/label", post(label_fall_recording_handler))
        .route("/api/v1/fall/replay", post(replay_fall_recordings_handler))
        .route("/api/v1/fall/tune", post(tune_fall_params_handler))
        .route("/api/v1/telegram/config", get(get_telegram_config).post(set_telegram_config))
        .route("/api/v1/telegram/test", post(test_telegram_alert))
        .route("/api/v1/multinode/status", get(multinode_status))
        .route("/api/v1/multinode/tensor", get(multinode_tensor))
        .route("/api/v1/anchors/status", get(anchors_status_handler))
        .route("/api/v1/anchors/capture", post(anchors_capture_handler))
        .route("/api/v1/anchors/clear", post(anchors_clear_handler))
        // Stage 3 ML (synchronized data collection, Random Forest & Zone Classifier)
        .route("/api/v1/stage3/status", get(stage3_status_handler))
        .route("/api/v1/stage3/collect/start", post(stage3_collect_start))
        .route("/api/v1/stage3/collect/stop", post(stage3_collect_stop))
        .route("/api/v1/stage3/collect/clear", post(stage3_collect_clear))
        .route("/api/v1/stage3/train", post(stage3_train_handler))
        .route("/api/v1/stage3/evaluate", post(stage3_evaluate_handler))
        // Pose endpoints (WiFi-derived)
        .route("/api/v1/pose/current", get(pose_current))
        .route("/api/v1/pose/stats", get(pose_stats))
        .route("/api/v1/pose/zones/summary", get(pose_zones_summary))
        // Stream endpoints
        .route("/api/v1/stream/status", get(stream_status))
        .route("/api/v1/stream/pose", get(ws_pose_handler))
        // Sensing WebSocket on the HTTP port so the UI can reach it without a second port
        .route("/ws/sensing", get(ws_sensing_handler))
        // Recording endpoints
        .route("/api/v1/recording/list", get(list_recordings))
        .route("/api/v1/recording/start", post(start_recording))
        .route("/api/v1/recording/stop", post(stop_recording))
        .route("/api/v1/recording/{id}", delete(delete_recording));
    // Redirect legacy UI paths to SafeWave Realtime Focus UI & serve static UI files
    let http_app = attach_ui_routes(http_app_api, &ui_path)
        .layer(SetResponseHeaderLayer::overriding(
            axum::http::header::CACHE_CONTROL,
            HeaderValue::from_static("no-cache, no-store, must-revalidate"),
        ))
        .with_state(state.clone());

    let http_addr = SocketAddr::from((bind_ip, args.http_port));
    let http_listener = tokio::net::TcpListener::bind(http_addr).await
        .expect("Failed to bind HTTP port");
    info!("HTTP server listening on {http_addr}");
    info!("Open http://localhost:{}/ui/live-focus.html in your browser", args.http_port);
    if bind_ip.is_unspecified() {
        if let Ok(sock) = std::net::UdpSocket::bind("0.0.0.0:0") {
            if sock.connect("8.8.8.8:80").is_ok() {
                if let Ok(local) = sock.local_addr() {
                    if local.ip().is_ipv4() && !local.ip().is_loopback() {
                        info!("Open http://{}:{}/ui/live-focus.html on mobile/LAN", local.ip(), args.http_port);
                    }
                }
            }
        }
    }

    // Run the HTTP server with graceful shutdown support
    let server = axum::serve(http_listener, http_app)
        .with_graceful_shutdown(async {
            tokio::signal::ctrl_c()
                .await
                .expect("failed to install CTRL+C handler");
            info!("Shutdown signal received");
        });

    server.await.unwrap();

    info!("Server shut down cleanly");
}

/// Mount SafeWave UI redirects (`/`, `/ui`, `/ui/`, `/ui/index.html`) and static files without
/// colliding with Axum 0.7's `nest_service` route table.
fn attach_ui_routes<S>(router: Router<S>, ui_path: &std::path::Path) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    let redirect_live_focus = || async { Redirect::temporary("/ui/live-focus.html") };
    let ui_nested = Router::new()
        .route("/", get(redirect_live_focus))
        .route("/index.html", get(redirect_live_focus))
        .fallback_service(ServeDir::new(ui_path));

    router
        .route("/", get(redirect_live_focus))
        .route("/ui/", get(redirect_live_focus))
        .nest("/ui", ui_nested)
}

#[cfg(test)]
mod stage3_gate_tests {
    use super::stage3_allows_count_override;
    use crate::stage3_ml::ClassificationMetrics;

    fn mk_metrics(classes: &[&str], cm: Vec<Vec<usize>>) -> ClassificationMetrics {
        ClassificationMetrics {
            total: cm.iter().flatten().sum(),
            accuracy: 0.9,
            macro_f1: 0.9,
            classes: classes.iter().map(|s| (*s).to_string()).collect(),
            per_class_precision: vec![0.9; classes.len()],
            per_class_recall: vec![0.9; classes.len()],
            per_class_f1: vec![0.9; classes.len()],
            confusion_matrix: cm,
        }
    }

    #[test]
    fn binary_stage3_rf_preserves_physics_two_person_count() {
        let binary_cm = mk_metrics(
            &["0", "1", "2", "3"],
            vec![vec![65, 0, 0, 0], vec![0, 137, 0, 0], vec![0, 0, 0, 0], vec![0, 0, 0, 0]],
        );
        assert!(!stage3_allows_count_override(2, 1, &binary_cm));
        assert!(stage3_allows_count_override(1, 0, &binary_cm));
        assert!(stage3_allows_count_override(1, 1, &binary_cm));

        let multi_cm = mk_metrics(
            &["0", "1", "2", "3"],
            vec![vec![40, 0, 0, 0], vec![0, 80, 0, 0], vec![0, 2, 30, 0], vec![0, 0, 0, 0]],
        );
        assert!(stage3_allows_count_override(2, 1, &multi_cm));
    }
}

#[cfg(test)]
mod ui_route_tests {
    use super::attach_ui_routes;
    use axum::Router;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn http_get(addr: std::net::SocketAddr, path: &str) -> String {
        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        let req = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
        stream.write_all(req.as_bytes()).await.unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).await.unwrap();
        resp
    }

    #[tokio::test]
    async fn ui_redirects_and_static_live_focus_serve_without_conflict() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("live-focus.html"), "<h1>SafeWave Live</h1>").unwrap();

        let app: Router<()> = attach_ui_routes(Router::new(), tmp.path());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        for redirect_path in ["/", "/ui", "/ui/", "/ui/index.html"] {
            let resp = http_get(addr, redirect_path).await;
            assert!(
                resp.starts_with("HTTP/1.1 307"),
                "Expected 307 for {redirect_path}, got: {resp}"
            );
            assert!(
                resp.to_ascii_lowercase().contains("location: /ui/live-focus.html"),
                "Expected redirect location for {redirect_path}, got: {resp}"
            );
        }

        let live = http_get(addr, "/ui/live-focus.html").await;
        assert!(live.starts_with("HTTP/1.1 200"), "Expected 200 for live-focus.html, got: {live}");
        assert!(live.contains("SafeWave Live"));

        let missing = http_get(addr, "/ui/missing.html").await;
        assert!(missing.starts_with("HTTP/1.1 404"), "Expected 404 for missing file, got: {missing}");

        handle.abort();
    }

    #[test]
    fn raw_csi_recording_jsonl_schema_parses_into_replay_events() {
        let dir = tempfile::tempdir().unwrap();
        let rec_path = dir.path().join("train_plop_sit_sample.jsonl");
        let lines = [
            serde_json::json!({
                "type": "raw_csi_frame",
                "ts_ms": 1_000_u64,
                "ip": "192.168.110.19",
                "source_addr": "192.168.110.19:5005",
                "node_id": 1,
                "rssi": -39,
                "noise_floor": -95,
                "amplitudes": vec![24.0_f64; 64],
                "phases": vec![0.1_f64; 64],
                "sequence": 12u32,
            })
            .to_string(),
            serde_json::json!({
                "type": "edge_vitals",
                "ts_ms": 1_050_u64,
                "ip": "192.168.110.19",
                "source_addr": "192.168.110.19:5005",
                "node_id": 1,
                "presence": true,
                "fall_detected": false,
                "motion": true,
                "breathing_rate_bpm": 15.0,
                "heartrate_bpm": 72.0,
                "rssi": -39,
                "n_persons": 1,
                "motion_energy": 6.5,
                "presence_score": 0.9,
                "timestamp_ms": 1_050_u32,
            })
            .to_string(),
        ];
        std::fs::write(&rec_path, format!("{}\n{}\n", lines[0], lines[1])).unwrap();
        let meta = crate::fall_tuner::upsert_session_label(
            dir.path(),
            "train_plop_sit_sample",
            "plop_sit",
            "test",
            Some("2026-12-08"),
            Some("ngoi phich"),
        )
        .unwrap();
        assert_eq!(meta.label, "plop_sit");
        assert!(!meta.is_fall);
        assert_eq!(meta.split, "test");

        let parsed = crate::fall_tuner::load_recording_events(&meta).expect("parse raw_csi recording");
        assert_eq!(parsed.replay_mode, "raw_csi");
        assert_eq!(parsed.events.len(), 2);
    }
}
