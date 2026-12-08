//! Multi-node WiFi CSI fusion, 2D RTI localization, person counting,
//! and 3-phase soft-fused fall detection for 1-3+ ESP32-S3 nodes.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::vital_signs::{VitalSignDetector, VitalSigns};

/// Maximum frames retained per node for temporal & spectral analysis.
const NODE_FRAME_HISTORY_CAP: usize = 80;
/// Active timeout for considering a node online (10 seconds).
pub const NODE_ACTIVE_WINDOW_MS: u64 = 10_000;
/// Stale timeout for pruning disconnected nodes (60 seconds).
const NODE_STALE_PRUNE_MS: u64 = 60_000;
/// 2D Radio Tomographic / perturbation grid resolution.
pub const RTI_GRID_W: usize = 16;
pub const RTI_GRID_H: usize = 16;

// ── Room & Node Geometry Configuration ───────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodePlacement {
    pub node_id: u8,
    pub label: String,
    pub x_m: f64,
    pub y_m: f64,
    pub z_m: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomZone {
    pub id: String,
    pub name: String,
    pub x_min: f64,
    pub y_min: f64,
    pub x_max: f64,
    pub y_max: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomConfig {
    pub width_m: f64,
    pub height_m: f64,
    pub nodes: Vec<NodePlacement>,
    pub zones: Vec<RoomZone>,
}

impl Default for RoomConfig {
    fn default() -> Self {
        Self {
            width_m: 5.0,
            height_m: 4.0,
            nodes: vec![
                NodePlacement {
                    node_id: 1,
                    label: "Node 1 (Máy tính)".into(),
                    x_m: 2.5,
                    y_m: 0.4,
                    z_m: 1.2,
                },
                NodePlacement {
                    node_id: 2,
                    label: "Node 2 (Trái)".into(),
                    x_m: 0.6,
                    y_m: 3.4,
                    z_m: 1.2,
                },
                NodePlacement {
                    node_id: 3,
                    label: "Node 3 (Phải)".into(),
                    x_m: 4.4,
                    y_m: 3.4,
                    z_m: 1.2,
                },
            ],
            zones: vec![
                RoomZone {
                    id: "desk".into(),
                    name: "Khu bàn máy".into(),
                    x_min: 1.0,
                    y_min: 0.0,
                    x_max: 4.0,
                    y_max: 1.6,
                },
                RoomZone {
                    id: "center".into(),
                    name: "Trung tâm phòng".into(),
                    x_min: 1.0,
                    y_min: 1.6,
                    x_max: 4.0,
                    y_max: 3.0,
                },
                RoomZone {
                    id: "rear".into(),
                    name: "Khu phía sau".into(),
                    x_min: 0.0,
                    y_min: 3.0,
                    x_max: 5.0,
                    y_max: 4.0,
                },
            ],
        }
    }
}

impl RoomConfig {
    pub fn config_path() -> PathBuf {
        PathBuf::from("data/room_config.json")
    }

    pub fn load_or_default() -> Self {
        let path = Self::config_path();
        if let Ok(raw) = std::fs::read_to_string(&path) {
            if let Ok(cfg) = serde_json::from_str::<RoomConfig>(&raw) {
                if cfg.width_m > 0.5 && cfg.height_m > 0.5 && !cfg.nodes.is_empty() {
                    return cfg;
                }
            }
        }
        Self::default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        std::fs::write(path, json)
    }

    pub fn node_coords(&self, node_id: u8) -> [f64; 3] {
        if let Some(n) = self.nodes.iter().find(|n| n.node_id == node_id) {
            [n.x_m, n.y_m, n.z_m]
        } else {
            let angle = (node_id as f64) * 2.094;
            [
                (self.width_m * 0.5 + self.width_m * 0.35 * angle.cos())
                    .clamp(0.2, self.width_m - 0.2),
                (self.height_m * 0.5 + self.height_m * 0.35 * angle.sin())
                    .clamp(0.2, self.height_m - 0.2),
                1.2,
            ]
        }
    }

    pub fn zone_for_point(&self, x: f64, y: f64) -> String {
        for z in &self.zones {
            if x >= z.x_min && x <= z.x_max && y >= z.y_min && y <= z.y_max {
                return z.name.clone();
            }
        }
        "Trong vùng giám sát".into()
    }
}

// ── Per-Node State ───────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EdgeVitalsInfo {
    pub node_id: u8,
    pub presence: bool,
    pub fall_detected: bool,
    pub motion: bool,
    pub breathing_rate_bpm: f64,
    pub heartrate_bpm: f64,
    pub rssi: i8,
    pub n_persons: u8,
    pub motion_energy: f32,
    pub presence_score: f32,
    pub timestamp_ms: u32,
    pub received_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodeHealthSummary {
    pub node_id: u8,
    pub source_addr: String,
    pub position: [f64; 3],
    pub rssi_dbm: f64,
    pub noise_floor_dbm: f64,
    pub snr_db: f64,
    pub packet_rate_hz: f64,
    pub frames_received: u64,
    pub last_seen_ms: u64,
    pub age_ms: u64,
    pub online: bool,
    pub motion_score: f64,
    pub static_shift: f64,
    pub activity_score: f64,
    pub subcarrier_count: usize,
    pub amplitude: Vec<f64>,
    pub edge_fall_flag: bool,
    pub edge_motion_energy: f32,
    #[serde(default)]
    pub db_motion_energy: f64,
    #[serde(default)]
    pub last_sequence: u32,
    #[serde(default)]
    pub packets_lost_total: u64,
    #[serde(default)]
    pub packet_loss_pct: f64,
    #[serde(default)]
    pub inter_arrival_jitter_ms: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Stage1QualitySummary {
    pub expected_nodes: usize,
    pub online_node_ids: Vec<u8>,
    pub all_three_nodes_online: bool,
    pub total_packet_rate_hz: f64,
    pub mean_packet_loss_pct: f64,
    pub max_packet_loss_pct: f64,
    pub total_packets_lost: u64,
    pub max_jitter_ms: f64,
    pub stable_session: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Stage2SyncSummary {
    pub node_ids: [u8; 3],
    pub shape: [usize; 3],
    pub dt_ms: u64,
    pub sync_tolerance_ms: u64,
    pub max_sync_skew_ms: u64,
    pub complete_steps: usize,
    pub synced_ratio_pct: f64,
    pub node_timestamps_ms: [u64; 3],
    pub preprocessing: String,
    pub latest_denoised_amp: Vec<Vec<f64>>,
    pub latest_denoised_norm: Vec<Vec<f64>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Stage3PredictionSummary {
    pub model_loaded: bool,
    pub mode: String,
    pub version: String,
    pub trained_at: String,
    #[serde(default)]
    pub count_gate_active: bool,
    #[serde(default)]
    pub zone_gate_active: bool,
    pub person_count: Option<usize>,
    pub count_confidence: f64,
    pub count_probs: Vec<f64>,
    pub zone_id: Option<String>,
    pub zone_name: Option<String>,
    pub zone_confidence: f64,
    pub zone_probs: Vec<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpatialAnchor {
    pub node_id: u8,
    pub features: Vec<f64>,
    pub sample_count: usize,
    pub updated_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SpatialAnchorStatus {
    pub anchored_node_ids: Vec<u8>,
    pub active: bool,
    pub capturing: bool,
    pub target_node_id: Option<u8>,
    pub in_warmup: bool,
    pub remaining_secs: f64,
    pub samples_collected: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct PersistedAnchors {
    version: u32,
    anchors: HashMap<u8, SpatialAnchor>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncedCsiTensor {
    pub node_ids: [u8; 3],
    pub shape: [usize; 3],
    pub dt_ms: u64,
    pub sync_tolerance_ms: u64,
    pub timestamps_ms: Vec<u64>,
    pub max_sync_skew_ms: u64,
    pub complete_steps: usize,
    pub synced_ratio_pct: f64,
    pub preprocessing: String,
    /// Synchronized, denoised, per-node Z-score normalized CSI tensor `[T][3][64]`.
    pub tensor_norm: Vec<Vec<Vec<f64>>>,
    /// Latest denoised log-amplitude curves per node `[3][64]` for inspection.
    pub latest_denoised_amp: Vec<Vec<f64>>,
    pub stage1: Stage1QualitySummary,
}

const SUBSTREAM_MAX_PER_NODE: usize = 8;
const SUBSTREAM_HISTORY_CAP: usize = 40;
const SUBSTREAM_L2_CLUSTER_MAX: f64 = 0.32;
const HAMPEL_WIN: usize = 5;
const HP_LOG_WIN: usize = 8;
const SEQ_LOSS_WINDOW_CAP: usize = 120;
const SYNC_TENSOR_STEPS: usize = 20;
const SYNC_GRID_DT_MS: u64 = 100;
const SYNC_TOLERANCE_MS: u64 = 180;
const SYNC_SUBCARRIERS: usize = 64;
const DENOISED_HISTORY_CAP: usize = 48;

#[derive(Debug, Clone)]
pub struct DenoisedSample {
    pub ts_ms: u64,
    pub amp: Vec<f64>,
    pub norm: Vec<f64>,
}

/// Hardware AGC Fault Guard ported from SG_106B07 (dual_link.py):
/// rejects common-mode ESP32 gain jumps (|mean_lr| >= 0.69 && std_lr <= 0.35)
/// where all carriers scale uniformly, while preserving frequency-selective human motion.
struct AgcFaultGuard {
    prev_good: Option<Vec<f64>>,
    held: u8,
}

impl AgcFaultGuard {
    fn new() -> Self {
        Self {
            prev_good: None,
            held: 0,
        }
    }

    fn filter<'a>(&mut self, raw: &'a [f64], buf: &'a mut Vec<f64>) -> &'a [f64] {
        let Some(ref prev) = self.prev_good else {
            self.prev_good = Some(raw.to_vec());
            return raw;
        };
        if prev.len() != raw.len() || raw.len() < 12 {
            self.prev_good = Some(raw.to_vec());
            self.held = 0;
            return raw;
        }
        let mut sorted = prev.clone();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let p40 = sorted[(sorted.len() * 2) / 5].max(1e-3);

        let mut lrs = Vec::with_capacity(raw.len());
        for (&cur, &prv) in raw.iter().zip(prev.iter()) {
            if prv > p40 {
                lrs.push(((cur + 1e-6) / (prv + 1e-6)).ln());
            }
        }
        if lrs.len() < 8 {
            self.prev_good = Some(raw.to_vec());
            return raw;
        }
        let n = lrs.len() as f64;
        let mean = lrs.iter().sum::<f64>() / n;
        let var = lrs.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n;
        let std = var.sqrt();
        let is_glitch = mean.abs() >= 0.69 && std <= 0.35;
        if is_glitch && self.held < 3 {
            self.held += 1;
            buf.clear();
            buf.extend_from_slice(prev);
            return buf.as_slice();
        }
        self.held = 0;
        self.prev_good = Some(raw.to_vec());
        raw
    }
}

fn hampel_median_last(ring: &VecDeque<Vec<f64>>, k: usize) -> f64 {
    let mut vals: Vec<f64> = ring.iter().filter_map(|r| r.get(k).copied()).collect();
    if vals.is_empty() {
        return 0.0;
    }
    let cur = *vals.last().unwrap();
    if vals.len() < 3 {
        return cur;
    }
    vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let med = vals[vals.len() / 2];
    let mut abs_dev: Vec<f64> = vals.iter().map(|v| (v - med).abs()).collect();
    abs_dev.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mad = 1.4826 * abs_dev[abs_dev.len() / 2];
    if mad > 1e-6 && (cur - med).abs() > 2.5 * mad {
        med
    } else {
        cur
    }
}

pub struct LinkSubStream {
    pub stream_id: u64,
    pub n_sub: usize,
    pub rssi_ema: f64,
    pub raw_l2_ema: f64,
    pub last_energy_spike: f64,
    pub last_seen_ms: u64,
    pub frames: u64,
    pub history: VecDeque<Vec<f64>>,
    pub amp_ema: Vec<f64>,
    pub baseline_amp: Option<Vec<f64>>,
    pub baseline_accum: Vec<f64>,
    pub baseline_samples: usize,
    pub subcarrier_variances: Vec<f64>,
    pub raw_motion: f64,
    pub prev_raw_motion: f64,
    pub impact_jerk: f64,
    pub static_shift: f64,
    agc_guard: AgcFaultGuard,
    log_ring: VecDeque<Vec<f64>>,
    log_slow_ema: Vec<f64>,
    hp_log_ring: VecDeque<Vec<f64>>,
    pub denoised_log_ema: Vec<f64>,
    pub denoised_amp: Vec<f64>,
    pub denoised_norm: Vec<f64>,
    pub db_energy: f64,
}

impl LinkSubStream {
    fn new(stream_id: u64, n_sub: usize, rssi: f64, raw_l2: f64, now_ms: u64) -> Self {
        Self {
            stream_id,
            n_sub,
            rssi_ema: rssi,
            raw_l2_ema: raw_l2,
            last_energy_spike: 0.0,
            last_seen_ms: now_ms,
            frames: 0,
            history: VecDeque::with_capacity(SUBSTREAM_HISTORY_CAP),
            amp_ema: Vec::new(),
            baseline_amp: None,
            baseline_accum: Vec::new(),
            baseline_samples: 0,
            subcarrier_variances: vec![0.0; n_sub],
            raw_motion: 0.0,
            prev_raw_motion: 0.0,
            impact_jerk: 0.0,
            static_shift: 0.0,
            agc_guard: AgcFaultGuard::new(),
            log_ring: VecDeque::with_capacity(HAMPEL_WIN),
            log_slow_ema: Vec::new(),
            hp_log_ring: VecDeque::with_capacity(HP_LOG_WIN),
            denoised_log_ema: Vec::new(),
            denoised_amp: vec![0.0; n_sub],
            denoised_norm: vec![0.0; n_sub],
            db_energy: 0.0,
        }
    }

    fn push_frame(
        &mut self,
        raw_amps: &[f64],
        rssi: f64,
        now_ms: u64,
        calibrating: bool,
    ) {
        self.last_seen_ms = now_ms;
        self.frames += 1;
        self.rssi_ema = self.rssi_ema * 0.85 + rssi * 0.15;

        // 1. Hardware AGC Fault Guard + Null/Guard Masking (SG_106B07):
        // Filter gain glitches FIRST, then zero null/guard carriers (<= 0.5) before L2 normalization
        // so common-mode gain spikes never pollute motion, static_shift, or cluster matching.
        let mut agc_buf = Vec::new();
        let clean_raw = self.agc_guard.filter(raw_amps, &mut agc_buf);
        let agc_held = self.agc_guard.held > 0;
        let masked_raw: Vec<f64> = clean_raw
            .iter()
            .map(|&a| if a > 0.5 { a } else { 0.0 })
            .collect();
        let clean_l2 = masked_raw.iter().map(|a| a * a).sum::<f64>().sqrt();
        let norm_amps: Vec<f64> = if clean_l2 > 1e-6 {
            masked_raw.iter().map(|a| a / clean_l2).collect()
        } else {
            let fallback_l2 = clean_raw.iter().map(|a| a * a).sum::<f64>().sqrt().max(1e-9);
            clean_raw.iter().map(|a| a / fallback_l2).collect()
        };

        if self.raw_l2_ema <= 1e-6 {
            self.raw_l2_ema = clean_l2.max(1e-6);
            self.last_energy_spike = 0.0;
        } else if !agc_held {
            self.last_energy_spike =
                ((clean_l2 - self.raw_l2_ema).abs() / self.raw_l2_ema.max(1e-6)).clamp(0.0, 2.0);
            self.raw_l2_ema = self.raw_l2_ema * 0.85 + clean_l2 * 0.15;
        } else {
            self.last_energy_spike *= 0.5;
        }

        let log_vec: Vec<f64> = clean_raw
            .iter()
            .map(|&a| 20.0 * (a.max(0.0) + 1.0).log10())
            .collect();
        self.log_ring.push_back(log_vec);
        if self.log_ring.len() > HAMPEL_WIN {
            self.log_ring.pop_front();
        }
        let hampel_log: Vec<f64> = (0..self.n_sub)
            .map(|k| hampel_median_last(&self.log_ring, k))
            .collect();
        // Stage 2 denoising & per-node normalization:
        // (1) AGC Guard -> (2) Hampel median (win=5) -> (3) fast EMA smoothing (alpha=0.35)
        // -> (4) Per-node Z-score normalization across active subcarriers.
        if self.denoised_log_ema.len() != self.n_sub {
            self.denoised_log_ema = hampel_log.clone();
        } else {
            for k in 0..self.n_sub {
                self.denoised_log_ema[k] = self.denoised_log_ema[k] * 0.65 + hampel_log[k] * 0.35;
            }
        }
        let mut active_sum = 0.0;
        let mut active_sq = 0.0;
        let mut active_n = 0usize;
        let mut d_amp = vec![0.0_f64; self.n_sub];
        for k in 0..self.n_sub {
            if clean_raw.get(k).copied().unwrap_or(0.0) <= 0.5 {
                d_amp[k] = 0.0;
                continue;
            }
            d_amp[k] = self.denoised_log_ema[k].clamp(0.0, 60.0);
            active_sum += d_amp[k];
            active_sq += d_amp[k] * d_amp[k];
            active_n += 1;
        }
        let mut d_norm = vec![0.0_f64; self.n_sub];
        if active_n >= 4 {
            let mean = active_sum / active_n as f64;
            let var = ((active_sq / active_n as f64) - mean * mean).max(0.0);
            let std = var.sqrt().max(0.25);
            for k in 0..self.n_sub {
                if clean_raw.get(k).copied().unwrap_or(0.0) > 0.5 {
                    d_norm[k] = ((d_amp[k] - mean) / std).clamp(-5.0, 5.0);
                }
            }
        }
        self.denoised_amp = d_amp;
        self.denoised_norm = d_norm;

        if self.log_slow_ema.len() != self.n_sub {
            self.log_slow_ema = hampel_log.clone();
        } else {
            for k in 0..self.n_sub {
                self.log_slow_ema[k] = self.log_slow_ema[k] * 0.86 + hampel_log[k] * 0.14;
            }
        }
        let hp_vec: Vec<f64> = (0..self.n_sub)
            .map(|k| hampel_log[k] - self.log_slow_ema[k])
            .collect();
        self.hp_log_ring.push_back(hp_vec);
        if self.hp_log_ring.len() > HP_LOG_WIN {
            self.hp_log_ring.pop_front();
        }
        if self.hp_log_ring.len() >= 3 {
            let mut active_var_sum = 0.0;
            let mut active_cnt = 0usize;
            let m = self.hp_log_ring.len() as f64;
            for k in 0..self.n_sub {
                // Skip null/guard carriers (zero/near-zero amplitude in HT20/HT40 buffers).
                if clean_raw.get(k).copied().unwrap_or(0.0) <= 0.5 {
                    continue;
                }
                let mean = self.hp_log_ring.iter().map(|r| r[k]).sum::<f64>() / m;
                let var = self
                    .hp_log_ring
                    .iter()
                    .map(|r| (r[k] - mean).powi(2))
                    .sum::<f64>()
                    / m;
                active_var_sum += var;
                active_cnt += 1;
            }
            self.db_energy = if active_cnt > 0 {
                (active_var_sum / active_cnt as f64).clamp(0.0, 40.0)
            } else {
                0.0
            };
        }

        let temporal_motion = if agc_held {
            self.raw_motion * 0.7
        } else if let Some(prev) = self.history.back() {
            let diff: f64 = (0..self.n_sub)
                .map(|k| (norm_amps[k] - prev[k]).powi(2))
                .sum::<f64>();
            (diff.sqrt() * 2.2).clamp(0.0, 2.0)
        } else {
            0.0
        };

        self.history.push_back(norm_amps.to_vec());
        if self.history.len() > SUBSTREAM_HISTORY_CAP {
            self.history.pop_front();
        }

        if self.amp_ema.len() != self.n_sub {
            self.amp_ema = norm_amps.to_vec();
        } else {
            for i in 0..self.n_sub {
                self.amp_ema[i] = self.amp_ema[i] * 0.85 + norm_amps[i] * 0.15;
            }
        }

        let win = self.history.len().min(16);
        let mut vars = vec![0.0_f64; self.n_sub];
        if win >= 2 {
            let mut means = vec![0.0_f64; self.n_sub];
            let mut sqs = vec![0.0_f64; self.n_sub];
            for f in self.history.iter().rev().take(win) {
                for k in 0..self.n_sub {
                    means[k] += f[k];
                    sqs[k] += f[k] * f[k];
                }
            }
            for k in 0..self.n_sub {
                let m = means[k] / win as f64;
                vars[k] = ((sqs[k] / win as f64) - m * m).max(0.0);
            }
        }
        self.subcarrier_variances = vars;
        let sum_var: f64 = self.subcarrier_variances.iter().sum();
        let norm_var = (sum_var.sqrt() * 2.0).clamp(0.0, 2.0);
        self.raw_motion = (temporal_motion * 0.72 + norm_var * 0.28).clamp(0.0, 2.0);
        self.impact_jerk = if self.frames >= 8 && !agc_held {
            (self.raw_motion - self.prev_raw_motion).max(0.0)
        } else {
            0.0
        };
        self.prev_raw_motion = self.raw_motion;

        if calibrating {
            if self.baseline_accum.len() != self.n_sub {
                self.baseline_accum = vec![0.0; self.n_sub];
                self.baseline_samples = 0;
            }
            for i in 0..self.n_sub {
                self.baseline_accum[i] += norm_amps[i];
            }
            self.baseline_samples += 1;
        }

        self.static_shift = if let Some(ref base) = self.baseline_amp {
            let base_e: f64 = base.iter().map(|v| v * v).sum::<f64>() + 1e-9;
            let diff_e: f64 = (0..self.n_sub)
                .map(|k| (self.amp_ema[k] - base[k]).powi(2))
                .sum::<f64>();
            let raw_shift = (diff_e / base_e).sqrt().clamp(0.0, 2.0);
            if raw_shift <= 0.30 { raw_shift } else { 0.0 }
        } else {
            0.0
        };
    }

    fn finish_calibration(&mut self) {
        if self.baseline_samples > 0 && !self.baseline_accum.is_empty() {
            let n = self.baseline_samples as f64;
            self.baseline_amp = Some(self.baseline_accum.iter().map(|v| v / n).collect());
        }
        self.baseline_accum.clear();
        self.baseline_samples = 0;
    }

    fn start_calibration(&mut self) {
        self.baseline_accum.clear();
        self.baseline_samples = 0;
    }
}

pub struct NodeRuntimeState {
    pub node_id: u8,
    pub source_addr: String,
    pub last_seen_ms: u64,
    pub prev_csi_ms: Option<u64>,
    pub packet_rate_hz: f64,
    pub frames_received: u64,
    pub rssi_dbm: f64,
    pub noise_floor_dbm: f64,
    pub snr_db: f64,
    pub substreams: Vec<LinkSubStream>,
    pub next_stream_id: u64,
    pub dom_stream_id: u64,
    pub frame_history: VecDeque<Vec<f64>>,
    pub phase_history: VecDeque<(Vec<bool>, Vec<f64>)>,
    pub amp_ema: Vec<f64>,
    pub baseline_amp: Option<Vec<f64>>,
    pub baseline_amp_accum: Vec<f64>,
    pub baseline_amp_samples: usize,
    pub baseline_motion: f64,
    pub smoothed_motion: f64,
    pub short_motion: f64,
    pub raw_motion: f64,
    pub static_shift: f64,
    pub activity_score: f64,
    pub prev_motion_for_jerk: f64,
    pub impact_jerk: f64,
    pub subcarrier_variances: Vec<f64>,
    pub vital_detector: VitalSignDetector,
    pub latest_vitals: VitalSigns,
    pub edge_vitals: Option<EdgeVitalsInfo>,
    pub calib_motion_sum: f64,
    pub calib_motion_sq_sum: f64,
    pub calib_motion_count: usize,
    pub calib_motion_samples: Vec<f64>,
    pub calibrated_noise_floor: Option<f64>,
    pub calib_db_samples: Vec<f64>,
    pub calibrated_db_floor: Option<f64>,
    pub calib_motion_by_len: HashMap<usize, Vec<f64>>,
    pub calib_db_by_len: HashMap<usize, Vec<f64>>,
    pub noise_floor_by_len: HashMap<usize, f64>,
    pub db_floor_by_len: HashMap<usize, f64>,
    pub baseline_db_ema: f64,
    pub baseline_by_len: HashMap<usize, Vec<f64>>,
    pub baseline_clusters_by_len: HashMap<usize, Vec<Vec<f64>>>,
    pub prev_rssi_f: f64,
    pub last_rssi_spike_db: f64,
    pub peak_motion_1s: f64,
    pub peak_jerk_1s: f64,
    pub peak_energy_spike_1s: f64,
    pub last_peak_ms: u64,
    pub db_motion_energy: f64,
    pub peak_db_energy_1s: f64,
    pub smoothed_edge_energy: f64,
    pub edge_floor_ema: f64,
    pub edge_floor_samples: u32,
    pub last_seq: Option<u32>,
    pub packets_lost_total: u64,
    pub packet_loss_pct: f64,
    pub seq_window: VecDeque<(u64, u64)>,
    pub dt_window: VecDeque<u64>,
    pub seq_gap_window: VecDeque<u32>,
    pub inter_arrival_jitter_ms: f64,
    pub denoised_history: VecDeque<DenoisedSample>,
    pub latest_denoised_amp: Vec<f64>,
    pub latest_denoised_norm: Vec<f64>,
    pub prev_static_shift: f64,
    pub calm_seated_ticks: u32,
    pub last_walk_motion_ms: u64,
}

impl NodeRuntimeState {
    fn new(_ip: String, node_id: u8, source_addr: String, now_ms: u64) -> Self {
        Self {
            node_id,
            source_addr,
            last_seen_ms: now_ms,
            prev_csi_ms: None,
            packet_rate_hz: 6.7,
            frames_received: 0,
            rssi_dbm: -60.0,
            noise_floor_dbm: -95.0,
            snr_db: 35.0,
            substreams: Vec::new(),
            next_stream_id: 1,
            dom_stream_id: 0,
            frame_history: VecDeque::with_capacity(NODE_FRAME_HISTORY_CAP),
            phase_history: VecDeque::with_capacity(NODE_FRAME_HISTORY_CAP),
            amp_ema: Vec::new(),
            baseline_amp: None,
            baseline_amp_accum: Vec::new(),
            baseline_amp_samples: 0,
            baseline_motion: 0.0,
            smoothed_motion: 0.0,
            short_motion: 0.0,
            raw_motion: 0.0,
            static_shift: 0.0,
            activity_score: 0.0,
            prev_motion_for_jerk: 0.0,
            impact_jerk: 0.0,
            subcarrier_variances: Vec::new(),
            vital_detector: VitalSignDetector::new(10.0),
            latest_vitals: VitalSigns::default(),
            edge_vitals: None,
            calib_motion_sum: 0.0,
            calib_motion_sq_sum: 0.0,
            calib_motion_count: 0,
            calib_motion_samples: Vec::new(),
            calibrated_noise_floor: None,
            calib_db_samples: Vec::new(),
            calibrated_db_floor: None,
            calib_motion_by_len: HashMap::new(),
            calib_db_by_len: HashMap::new(),
            noise_floor_by_len: HashMap::new(),
            db_floor_by_len: HashMap::new(),
            baseline_db_ema: 0.0,
            baseline_by_len: HashMap::new(),
            baseline_clusters_by_len: HashMap::new(),
            prev_rssi_f: -60.0,
            last_rssi_spike_db: 0.0,
            peak_motion_1s: 0.0,
            peak_jerk_1s: 0.0,
            peak_energy_spike_1s: 0.0,
            last_peak_ms: 0,
            db_motion_energy: 0.0,
            peak_db_energy_1s: 0.0,
            smoothed_edge_energy: 0.0,
            edge_floor_ema: 0.0,
            edge_floor_samples: 0,
            last_seq: None,
            packets_lost_total: 0,
            packet_loss_pct: 0.0,
            seq_window: VecDeque::with_capacity(SEQ_LOSS_WINDOW_CAP),
            dt_window: VecDeque::with_capacity(32),
            seq_gap_window: VecDeque::with_capacity(32),
            inter_arrival_jitter_ms: 0.0,
            denoised_history: VecDeque::with_capacity(DENOISED_HISTORY_CAP),
            latest_denoised_amp: Vec::new(),
            latest_denoised_norm: Vec::new(),
            prev_static_shift: 0.0,
            calm_seated_ticks: 0,
            last_walk_motion_ms: 0,
        }
    }

    fn update_csi(
        &mut self,
        source_addr: String,
        rssi: i8,
        noise_floor: i8,
        amplitudes: &[f64],
        phases: &[f64],
        sequence: Option<u32>,
        now_ms: u64,
        calibrating_empty: bool,
    ) {
        self.source_addr = source_addr;
        self.last_seen_ms = now_ms;
        self.frames_received += 1;

        let dt_ms_opt = self.prev_csi_ms.and_then(|prev_ms| {
            let dt = now_ms.saturating_sub(prev_ms);
            (dt >= 10 && dt <= 5_000).then_some(dt)
        });
        if let Some(dt_ms) = dt_ms_opt {
            let inst_hz = 1000.0 / dt_ms as f64;
            let expected_dt = 1000.0 / self.packet_rate_hz.max(5.0);
            let jit = (dt_ms as f64 - expected_dt).abs();
            self.inter_arrival_jitter_ms = self.inter_arrival_jitter_ms * 0.8 + jit * 0.2;
            self.packet_rate_hz = self.packet_rate_hz * 0.8 + inst_hz * 0.2;
            self.dt_window.push_back(dt_ms);
            while self.dt_window.len() > 32 {
                self.dt_window.pop_front();
            }
        }
        self.prev_csi_ms = Some(now_ms);

        if let Some(seq) = sequence {
            if let Some(prev_seq) = self.last_seq {
                let gap = seq.wrapping_sub(prev_seq);
                if gap == 0 {
                    self.seq_window.push_back((1, 0));
                } else if gap <= 250 {
                    // Learn whether the sender uses continuous UDP sequencing (gap==1)
                    // or firmware-side TDM decimation (gap >= 2 every cycle).
                    self.seq_gap_window.push_back(gap);
                    while self.seq_gap_window.len() > 32 {
                        self.seq_gap_window.pop_front();
                    }
                    let mut sorted_gaps: Vec<u32> = self.seq_gap_window.iter().copied().collect();
                    sorted_gaps.sort_unstable();
                    let med_gap = sorted_gaps[sorted_gaps.len() / 2];

                    let lost = if med_gap <= 1 {
                        (gap - 1) as u64
                    } else if self.frames_received >= 16 && self.dt_window.len() >= 15 {
                        // TDM + Wi-Fi beacon beat (~102.4 ms vs 75 ms slot cycle) naturally
                        // alternates 50 ms / 100 ms gaps without dropping any UDP packet.
                        // Count an actual UDP slot drop only when inter-arrival exceeds 2.1x mean period (>= 165 ms).
                        let mean_dt = (1000.0 / self.packet_rate_hz.clamp(5.0, 40.0)).max(60.0);
                        let drop_thresh_ms = (mean_dt * 2.1).max(165.0);
                        if let Some(dt) = dt_ms_opt {
                            if (dt as f64) > drop_thresh_ms {
                                ((dt as f64 / mean_dt).round() as u64)
                                    .saturating_sub(1)
                                    .min(20)
                            } else {
                                0
                            }
                        } else {
                            0
                        }
                    } else {
                        0
                    };
                    self.packets_lost_total += lost;
                    self.seq_window.push_back((1, lost));
                } else {
                    // Sequence jump > 250 indicates ESP32 reboot/reconnect: reset window.
                    self.seq_window.clear();
                    self.seq_gap_window.clear();
                    self.dt_window.clear();
                    self.seq_window.push_back((1, 0));
                }
            } else {
                self.seq_window.push_back((1, 0));
            }
            while self.seq_window.len() > SEQ_LOSS_WINDOW_CAP {
                self.seq_window.pop_front();
            }
            let recv_sum: u64 = self.seq_window.iter().map(|&(r, _)| r).sum();
            let lost_sum: u64 = self.seq_window.iter().map(|&(_, l)| l).sum();
            let denom = recv_sum + lost_sum;
            self.packet_loss_pct = if denom > 0 {
                ((lost_sum as f64 / denom as f64) * 1000.0).round() / 10.0
            } else {
                0.0
            };
            self.last_seq = Some(seq);
        }

        if self.substreams.is_empty() {
            self.rssi_dbm = rssi as f64;
            self.noise_floor_dbm = noise_floor as f64;
            self.snr_db = (self.rssi_dbm - self.noise_floor_dbm).clamp(0.0, 60.0);
        } else {
            self.noise_floor_dbm = noise_floor as f64;
        }

        let n_sub = amplitudes.len();
        if n_sub == 0 {
            return;
        }

        // Mask null/guard carriers (<= 0.5) and L2-normalize to cluster matching transmitters cleanly.
        let masked_l2 = amplitudes
            .iter()
            .map(|&a| if a > 0.5 { a * a } else { 0.0 })
            .sum::<f64>()
            .sqrt();
        let l2_norm = if masked_l2 > 1e-6 {
            masked_l2
        } else {
            amplitudes.iter().map(|a| a * a).sum::<f64>().sqrt().max(1e-9)
        };
        let norm_amps: Vec<f64> = amplitudes
            .iter()
            .map(|&a| {
                if masked_l2 > 1e-6 && a <= 0.5 {
                    0.0
                } else {
                    a / l2_norm
                }
            })
            .collect();

        // Prune stale sub-streams (> 12s inactive) so old clusters don't hijack new motion.
        self.substreams
            .retain(|s| now_ms.saturating_sub(s.last_seen_ms) <= 12_000);

        // Route packet to its matching (n_sub, rssi, channel-shape) sub-stream using the
        // stream's latest frame so continuous human motion ramps smoothly within the stream
        // while alternating WiFi transmitters ([A, B, A, B]) stay separated.
        let rssi_f = rssi as f64;
        let match_idx = self
            .substreams
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let ref_vec = s.history.back()?;
                if s.n_sub != n_sub || (s.rssi_ema - rssi_f).abs() > 10.0 || ref_vec.len() != n_sub {
                    return None;
                }
                let shape_dist = (0..n_sub)
                    .map(|k| (norm_amps[k] - ref_vec[k]).powi(2))
                    .sum::<f64>()
                    .sqrt();
                if shape_dist <= SUBSTREAM_L2_CLUSTER_MAX {
                    Some((i, shape_dist))
                } else {
                    None
                }
            })
            .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(i, _)| i);

        let sub_idx = match match_idx {
            Some(i) => i,
            None => {
                if self.substreams.len() >= SUBSTREAM_MAX_PER_NODE {
                    // Replace the oldest / least-used sub-stream.
                    if let Some((drop_i, _)) = self
                        .substreams
                        .iter()
                        .enumerate()
                        .min_by_key(|(_, s)| (s.last_seen_ms, s.frames))
                    {
                        self.substreams.remove(drop_i);
                    }
                }
                let sid = self.next_stream_id;
                self.next_stream_id += 1;
                let mut ns = LinkSubStream::new(sid, n_sub, rssi_f, l2_norm, now_ms);
                if let Some(base) = self.baseline_by_len.get(&n_sub) {
                    ns.baseline_amp = Some(base.clone());
                }
                self.substreams.push(ns);
                self.substreams.len() - 1
            }
        };

        let stream_prev_rssi = self.substreams[sub_idx].rssi_ema;
        let stream_frames_before = self.substreams[sub_idx].frames;
        self.substreams[sub_idx].push_frame(
            amplitudes,
            rssi_f,
            now_ms,
            calibrating_empty,
        );

        let rssi_step = if stream_frames_before >= 4 {
            (rssi_f - stream_prev_rssi).abs()
        } else {
            0.0
        };
        self.prev_rssi_f = rssi_f;

        // Sticky dominant LinkSubStream: stay locked on calibrated clusters (up to 10s across TDM hops)
        // so transient uncalibrated 192-subcarrier frames never hijack position or trigger false spikes.
        let has_calib_clusters = !self.baseline_clusters_by_len.is_empty();
        let current_dom_alive = self.substreams.iter().position(|s| {
            let cal_ok = !has_calib_clusters || self.baseline_clusters_by_len.contains_key(&s.n_sub);
            let win = if cal_ok && has_calib_clusters { 10_000 } else { 4_200 };
            s.stream_id == self.dom_stream_id
                && now_ms.saturating_sub(s.last_seen_ms) <= win
                && s.frames >= 5
        });
        let max_settled_rssi = self
            .substreams
            .iter()
            .filter(|s| {
                let cal_ok = !has_calib_clusters || self.baseline_clusters_by_len.contains_key(&s.n_sub);
                let win = if cal_ok && has_calib_clusters { 10_000 } else { 4_200 };
                now_ms.saturating_sub(s.last_seen_ms) <= win && s.frames >= 6
            })
            .map(|s| s.rssi_ema)
            .fold(f64::NEG_INFINITY, f64::max);
        let best_settled = self
            .substreams
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                let cal_ok = !has_calib_clusters || self.baseline_clusters_by_len.contains_key(&s.n_sub);
                let win = if cal_ok && has_calib_clusters { 10_000 } else { 4_200 };
                now_ms.saturating_sub(s.last_seen_ms) <= win && s.frames >= 6
            })
            .max_by_key(|(_, s)| {
                let cal_ok = !has_calib_clusters || self.baseline_clusters_by_len.contains_key(&s.n_sub);
                let strong_tier = !max_settled_rssi.is_finite() || s.rssi_ema + 10.0 >= max_settled_rssi;
                (cal_ok, strong_tier, s.frames.min(180), s.last_seen_ms)
            })
            .map(|(i, _)| i);
        let dom_idx = match (current_dom_alive, best_settled) {
            (Some(cur_i), Some(best_i)) => {
                let cur = &self.substreams[cur_i];
                let best = &self.substreams[best_i];
                let cur_cal = !has_calib_clusters || self.baseline_clusters_by_len.contains_key(&cur.n_sub);
                let best_cal = !has_calib_clusters || self.baseline_clusters_by_len.contains_key(&best.n_sub);
                let rssi_drop_large = cur.rssi_ema - best.rssi_ema > 12.0;
                let gap_ms = if rssi_drop_large { 6_000 } else { 1_800 };
                if (!cur_cal && best_cal)
                    || (best_cal == cur_cal && best.n_sub == cur.n_sub && best.last_seen_ms > cur.last_seen_ms + gap_ms)
                    || (best_cal == cur_cal && best.n_sub != cur.n_sub && best.last_seen_ms > cur.last_seen_ms + 8_000)
                    || (!rssi_drop_large && best.n_sub == cur.n_sub && best.frames > cur.frames.saturating_mul(2) + 12)
                {
                    best_i
                } else {
                    cur_i
                }
            }
            (Some(cur_i), None) => cur_i,
            (None, Some(best_i)) => best_i,
            (None, None) => self
                .substreams
                .iter()
                .enumerate()
                .filter(|(_, s)| now_ms.saturating_sub(s.last_seen_ms) <= NODE_ACTIVE_WINDOW_MS)
                .max_by_key(|(_, s)| {
                    let cal_ok = !has_calib_clusters || self.baseline_clusters_by_len.contains_key(&s.n_sub);
                    (cal_ok, s.frames.min(32), s.last_seen_ms)
                })
                .map(|(i, _)| i)
                .unwrap_or(sub_idx),
        };

        // Only update motion/variance state when the dominant sub-stream updates,
        // or use the updated sub-stream if it has >= 2 frames and dominant is stale.
        let active_s = &self.substreams[dom_idx];
        let temporal_motion = if dom_idx == sub_idx {
            active_s.raw_motion
        } else {
            self.raw_motion
        };

        let dom_changed = self.dom_stream_id != 0 && self.dom_stream_id != active_s.stream_id;
        self.dom_stream_id = active_s.stream_id;
        self.rssi_dbm = active_s.rssi_ema;
        self.snr_db = (self.rssi_dbm - self.noise_floor_dbm).clamp(0.0, 60.0);
        if dom_changed {
            self.smoothed_motion = self.baseline_motion.min(0.03);
        }
        self.frame_history = active_s.history.clone();
        self.amp_ema = active_s.amp_ema.clone();
        self.latest_denoised_amp = active_s.denoised_amp.clone();
        self.latest_denoised_norm = active_s.denoised_norm.clone();
        let sync_source = if dom_idx == sub_idx {
            active_s
        } else {
            &self.substreams[sub_idx]
        };
        if dom_idx == sub_idx
            || self.denoised_history.is_empty()
            || (sync_source.n_sub == SYNC_SUBCARRIERS
                && self
                    .denoised_history
                    .back()
                    .map_or(true, |b| now_ms.saturating_sub(b.ts_ms) >= 50))
        {
            self.denoised_history.push_back(DenoisedSample {
                ts_ms: now_ms,
                amp: sync_source.denoised_amp.clone(),
                norm: sync_source.denoised_norm.clone(),
            });
            while self.denoised_history.len() > DENOISED_HISTORY_CAP {
                self.denoised_history.pop_front();
            }
        }
        let active_baseline = active_s
            .baseline_amp
            .as_ref()
            .or_else(|| self.baseline_by_len.get(&active_s.n_sub))
            .cloned();
        if active_baseline.is_some() {
            self.baseline_amp = active_baseline.clone();
        }
        self.subcarrier_variances = active_s.subcarrier_variances.clone();
        self.raw_motion = active_s.raw_motion;
        self.impact_jerk = active_s.impact_jerk;
        let raw_db_energy = active_s.db_energy;
        let raw_shift = if let Some(clusters) = self.baseline_clusters_by_len.get(&active_s.n_sub) {
            if !clusters.is_empty() && !active_s.amp_ema.is_empty() {
                clusters
                    .iter()
                    .filter(|b| b.len() == active_s.amp_ema.len())
                    .map(|base| {
                        let base_e: f64 = base.iter().map(|v| v * v).sum::<f64>() + 1e-9;
                        let diff_e: f64 = (0..base.len())
                            .map(|k| (active_s.amp_ema[k] - base[k]).powi(2))
                            .sum::<f64>();
                        (diff_e / base_e).sqrt().clamp(0.0, 2.0)
                    })
                    .fold(f64::INFINITY, f64::min)
                    .min(2.0)
            } else {
                0.0
            }
        } else if !self.baseline_clusters_by_len.is_empty() {
            // Uncalibrated subcarrier length (not present in clusters_by_len): report 0 shift.
            0.0
        } else if active_s.static_shift > 0.0 {
            active_s.static_shift
        } else if let Some(ref base) = active_baseline {
            if base.len() == active_s.amp_ema.len() && !base.is_empty() {
                let base_e: f64 = base.iter().map(|v| v * v).sum::<f64>() + 1e-9;
                let diff_e: f64 = (0..base.len())
                    .map(|k| (active_s.amp_ema[k] - base[k]).powi(2))
                    .sum::<f64>();
                (diff_e / base_e).sqrt().clamp(0.0, 2.0)
            } else {
                0.0
            }
        } else {
            0.0
        };
        // Reject uncalibrated AP/transceiver switch mismatches (> 0.42 shape jump) so unseen
        // promiscuous beacons never masquerade as human presence, without dropping near-node standing (0.28-0.38).
        self.static_shift = if raw_shift.is_finite() && raw_shift <= 0.42 {
            raw_shift
        } else {
            0.0
        };

        // Hold short-window (1.5s) impact peaks strictly from the settled dominant stream
        // and clear held peaks if the node switches primary stream.
        if dom_changed {
            self.phase_history.clear();
            self.peak_motion_1s = 0.0;
            self.peak_jerk_1s = 0.0;
            self.peak_energy_spike_1s = 0.0;
            self.last_rssi_spike_db = 0.0;
            self.peak_db_energy_1s = 0.0;
        } else if now_ms.saturating_sub(self.last_peak_ms) > 1_500 {
            self.peak_motion_1s *= 0.45;
            self.peak_jerk_1s *= 0.45;
            self.peak_energy_spike_1s *= 0.45;
            self.last_rssi_spike_db *= 0.45;
            self.peak_db_energy_1s *= 0.45;
        }
        if dom_idx == sub_idx && self.substreams[dom_idx].frames >= 10 {
            let sub_energy_spike = self.substreams[dom_idx].last_energy_spike;
            let sub_motion = self.substreams[dom_idx].raw_motion;
            let sub_jerk = self.substreams[dom_idx].impact_jerk;
            let sub_db = self.substreams[dom_idx].db_energy;
            if sub_motion > self.peak_motion_1s
                || sub_jerk > self.peak_jerk_1s
                || sub_energy_spike > self.peak_energy_spike_1s
                || sub_db > self.peak_db_energy_1s
                || rssi_step > self.last_rssi_spike_db
            {
                self.last_peak_ms = now_ms;
            }
            self.peak_motion_1s = self.peak_motion_1s.max(sub_motion);
            self.peak_jerk_1s = self.peak_jerk_1s.max(sub_jerk);
            self.peak_energy_spike_1s = self.peak_energy_spike_1s.max(sub_energy_spike);
            self.peak_db_energy_1s = self.peak_db_energy_1s.max(sub_db);
            self.last_rssi_spike_db = self.last_rssi_spike_db.max(rssi_step);
        }

        if dom_idx == sub_idx {
            let active_mask: Vec<bool> = amplitudes.iter().map(|&a| a > 0.5).collect();
            self.phase_history.push_back((active_mask, phases.to_vec()));
            if self.phase_history.len() > NODE_FRAME_HISTORY_CAP {
                self.phase_history.pop_front();
            }
        }

        if calibrating_empty && self.substreams[sub_idx].frames >= 6 {
            let sub_m = self.substreams[sub_idx].raw_motion;
            let sub_d = self.substreams[sub_idx].db_energy;
            self.calib_motion_sum += sub_m;
            self.calib_motion_sq_sum += sub_m * sub_m;
            self.calib_motion_count += 1;
            self.calib_motion_samples.push(sub_m);
            self.calib_db_samples.push(sub_d);
            self.calib_motion_by_len.entry(n_sub).or_default().push(sub_m);
            self.calib_db_by_len.entry(n_sub).or_default().push(sub_d);
        }

        // Track slow quiet-floor baselines when not calibrating explicitly.
        if self.frames_received < 25 {
            self.baseline_motion = self.baseline_motion * 0.85 + self.raw_motion * 0.15;
            self.baseline_db_ema = self.baseline_db_ema * 0.85 + raw_db_energy * 0.15;
        } else {
            if self.raw_motion < self.smoothed_motion + 0.048 {
                self.baseline_motion = self.baseline_motion * 0.990 + self.raw_motion * 0.010;
            }
            if raw_db_energy < self.db_motion_energy + 0.30 {
                self.baseline_db_ema = self.baseline_db_ema * 0.990 + raw_db_energy * 0.010;
            }
        }

        let dom_len = self.substreams[dom_idx].n_sub;
        let floor = self
            .noise_floor_by_len
            .get(&dom_len)
            .copied()
            .or(self.calibrated_noise_floor.map(|f| f.min(0.042)))
            .unwrap_or_else(|| (self.baseline_motion * 0.72).min(0.038));
        let adj_motion = (self.raw_motion - floor).max(0.0);
        self.smoothed_motion = self.smoothed_motion * 0.78 + adj_motion * 0.22;

        let db_floor = self
            .db_floor_by_len
            .get(&dom_len)
            .copied()
            .or(self.calibrated_db_floor)
            .unwrap_or_else(|| (self.baseline_db_ema * 0.75).min(0.24));
        self.db_motion_energy = (raw_db_energy - db_floor).max(0.0);

        if dom_idx == sub_idx {
            let clean_short = (temporal_motion - floor * 0.6).max(0.0);
            self.short_motion = self.short_motion * 0.45 + clean_short * 0.55;
        }

        // Impact jerk is computed inside the dominant LinkSubStream to avoid cross-stream jumps.
        if dom_idx == sub_idx {
            self.prev_motion_for_jerk = self.raw_motion;
        }

        self.latest_vitals = self.vital_detector.process_frame(amplitudes, phases);
        // Only apply breath_boost when genuine breathing confidence co-occurs with micro-motion
        // or calibrated static shift (prevents empty-room RF noise from holding presence = true).
        let breath_boost = if self.latest_vitals.breathing_confidence >= 0.56
            && (self.smoothed_motion >= 0.008 || self.static_shift >= 0.045)
        {
            0.10 * self.latest_vitals.breathing_confidence
        } else {
            0.0
        };

        self.activity_score =
            (self.smoothed_motion * 1.4 + self.static_shift * 0.8 + breath_boost).clamp(0.0, 1.5);
    }

    fn finish_calibration(&mut self) {
        let mut best_samples_for_len: HashMap<usize, usize> = HashMap::new();
        self.baseline_clusters_by_len.clear();
        for s in &mut self.substreams {
            let samples = s.baseline_samples;
            s.finish_calibration();
            if samples >= 2 {
                if let Some(ref base) = s.baseline_amp {
                    let clusters = self.baseline_clusters_by_len.entry(s.n_sub).or_default();
                    if clusters.len() < 8 {
                        clusters.push(base.clone());
                    }
                    let prev_best = best_samples_for_len.get(&s.n_sub).copied().unwrap_or(0);
                    if samples >= prev_best {
                        best_samples_for_len.insert(s.n_sub, samples);
                        self.baseline_by_len.insert(s.n_sub, base.clone());
                    }
                }
            }
        }
        // Apply per-length baselines back across all existing sub-streams.
        for s in &mut self.substreams {
            if s.baseline_amp.is_none() {
                if let Some(base) = self.baseline_by_len.get(&s.n_sub) {
                    s.baseline_amp = Some(base.clone());
                }
            }
        }
        if let Some((_, best_len)) = best_samples_for_len
            .iter()
            .max_by_key(|(_, cnt)| **cnt)
            .map(|(len, cnt)| (*cnt, *len))
        {
            self.baseline_amp = self.baseline_by_len.get(&best_len).cloned();
        }
        self.noise_floor_by_len.clear();
        for (&len, samples) in &self.calib_motion_by_len {
            if samples.len() >= 2 {
                let skip = samples.len() / 4;
                let mut tail: Vec<f64> = samples.iter().skip(skip).copied().collect();
                if tail.is_empty() {
                    tail = samples.clone();
                }
                tail.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                let med = tail[tail.len() / 2];
                // Cap per-length floor at 0.042 so subtle sitting respiration/micro-motion stays visible.
                self.noise_floor_by_len.insert(len, (med * 1.12).clamp(0.0, 0.042));
            }
        }
        self.db_floor_by_len.clear();
        for (&len, samples) in &self.calib_db_by_len {
            if samples.len() >= 2 {
                let skip = samples.len() / 4;
                let mut tail: Vec<f64> = samples.iter().skip(skip).copied().collect();
                if tail.is_empty() {
                    tail = samples.clone();
                }
                tail.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                let med_db = tail[tail.len() / 2];
                self.db_floor_by_len.insert(len, (med_db * 1.15).clamp(0.0, 0.26));
            }
        }
        if !self.calib_motion_samples.is_empty() {
            // Skip first 25% (person exiting zone) and use median capped at 0.042.
            let skip = self.calib_motion_samples.len() / 4;
            let mut tail: Vec<f64> = self.calib_motion_samples.iter().skip(skip).copied().collect();
            if tail.is_empty() {
                tail = self.calib_motion_samples.clone();
            }
            tail.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let median = tail[tail.len() / 2];
            self.calibrated_noise_floor = Some((median * 1.12).clamp(0.0, 0.042));
        } else if self.calib_motion_count >= 3 {
            let n = self.calib_motion_count as f64;
            let mean = self.calib_motion_sum / n;
            self.calibrated_noise_floor = Some((mean * 1.05).clamp(0.0, 0.042));
        }
        if !self.calib_db_samples.is_empty() {
            let skip = self.calib_db_samples.len() / 4;
            let mut tail: Vec<f64> = self.calib_db_samples.iter().skip(skip).copied().collect();
            if tail.is_empty() {
                tail = self.calib_db_samples.clone();
            }
            tail.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let med_db = tail[tail.len() / 2];
            self.calibrated_db_floor = Some((med_db * 1.15).clamp(0.0, 0.26));
        }
        self.baseline_amp_accum.clear();
        self.baseline_amp_samples = 0;
        self.calib_motion_sum = 0.0;
        self.calib_motion_sq_sum = 0.0;
        self.calib_motion_count = 0;
        self.calib_motion_samples.clear();
        self.calib_db_samples.clear();
        self.calib_motion_by_len.clear();
        self.calib_db_by_len.clear();
    }

    fn start_calibration(&mut self) {
        for s in &mut self.substreams {
            s.start_calibration();
        }
        self.baseline_amp_accum.clear();
        self.baseline_amp_samples = 0;
        self.calib_motion_sum = 0.0;
        self.calib_motion_sq_sum = 0.0;
        self.calib_motion_count = 0;
        self.calib_motion_samples.clear();
        self.calib_db_samples.clear();
        self.calib_motion_by_len.clear();
        self.calib_db_by_len.clear();
        self.edge_floor_ema = 0.0;
        self.edge_floor_samples = 0;
    }
}

// ── Calibration State ────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalibrationStatus {
    pub active: bool,
    pub mode: String,
    pub remaining_secs: f64,
    pub progress: f64,
    pub completed_once: bool,
    pub nodes_calibrated: usize,
}

// ── 3-Phase Soft-Fused Fall Detection ────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FallAssessment {
    /// "normal" | "monitoring" | "alert"
    pub status: String,
    pub confidence: f64,
    pub fused_score: f64,
    pub phase: String,
    pub contributing_nodes: Vec<u8>,
    pub zone: Option<String>,
    pub triggered_at_ms: Option<u64>,
    pub reason: String,
    pub false_positives_logged: u64,
    pub sensitivity_scale: f64,
    #[serde(default)]
    pub impact_component: f64,
    #[serde(default)]
    pub phase_shock_component: f64,
    #[serde(default)]
    pub stillness_component: f64,
    #[serde(default)]
    pub posture_shift_component: f64,
    #[serde(default)]
    pub corroboration_nodes: usize,
    #[serde(default)]
    pub auto_recovered_count: u64,
    #[serde(default)]
    pub raw_confidence: f64,
    #[serde(default)]
    pub node_coverage_factor: f64,
    #[serde(default)]
    pub online_nodes: usize,
    #[serde(default)]
    pub expected_nodes: usize,
    #[serde(default)]
    pub can_undo_false_positive: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct FallTuningParams {
    pub sensitivity_scale: f64,
    pub max_sensitivity_scale: f64,
    pub impact_thresh: f64,
    pub impact_motion_min: f64,
    pub impact_db_min: f64,
    pub edge_energy_min: f32,
    pub still_short_motion_max: f64,
    pub still_db_collapsed_max: f64,
    pub min_still_frames: u32,
    pub max_post_quiet_ratio: f64,
    pub min_baseline_shift: f64,
    pub confirm_elapsed_ms: u64,
    pub room_walk_shield_ticks: u32,
    pub room_walk_shield_motion: f64,
    pub room_walk_cooldown_ms: u64,
    pub global_walk_cancel_ms: u64,
    pub per_node_walk_cancel_ms: u64,
    pub multi_fused_score_min: f64,
}

impl Default for FallTuningParams {
    fn default() -> Self {
        Self {
            sensitivity_scale: 1.0,
            max_sensitivity_scale: 1.12,
            impact_thresh: 0.072,
            impact_motion_min: 0.175,
            impact_db_min: 0.65,
            edge_energy_min: 9.0,
            still_short_motion_max: 0.064,
            still_db_collapsed_max: 0.18,
            min_still_frames: 6,
            max_post_quiet_ratio: 0.42,
            min_baseline_shift: 0.052,
            confirm_elapsed_ms: 1_550,
            room_walk_shield_ticks: 8,
            room_walk_shield_motion: 0.095,
            room_walk_cooldown_ms: 2_200,
            global_walk_cancel_ms: 800,
            per_node_walk_cancel_ms: 1_900,
            multi_fused_score_min: 0.64,
        }
    }
}

impl FallTuningParams {
    pub fn sanitized(&self) -> Self {
        let max_s = clamp_finite(self.max_sensitivity_scale, 1.00, 1.50, 1.12);
        let sens = clamp_finite(self.sensitivity_scale, 0.75, max_s.max(1.30), 1.0);
        Self {
            sensitivity_scale: sens,
            max_sensitivity_scale: max_s,
            impact_thresh: clamp_finite(self.impact_thresh, 0.030, 0.220, 0.072),
            impact_motion_min: clamp_finite(self.impact_motion_min, 0.080, 0.450, 0.175),
            impact_db_min: clamp_finite(self.impact_db_min, 0.25, 2.50, 0.65),
            edge_energy_min: clamp_finite_f32(self.edge_energy_min, 4.0, 25.0, 9.0),
            still_short_motion_max: clamp_finite(self.still_short_motion_max, 0.030, 0.120, 0.064),
            still_db_collapsed_max: clamp_finite(self.still_db_collapsed_max, 0.08, 0.45, 0.18),
            min_still_frames: self.min_still_frames.clamp(3, 15),
            max_post_quiet_ratio: clamp_finite(self.max_post_quiet_ratio, 0.20, 0.80, 0.42),
            min_baseline_shift: clamp_finite(self.min_baseline_shift, 0.015, 0.200, 0.052),
            confirm_elapsed_ms: self.confirm_elapsed_ms.clamp(900, 3_500),
            room_walk_shield_ticks: self.room_walk_shield_ticks.clamp(3, 25),
            room_walk_shield_motion: clamp_finite(self.room_walk_shield_motion, 0.045, 0.250, 0.095),
            room_walk_cooldown_ms: self.room_walk_cooldown_ms.clamp(600, 6_000),
            global_walk_cancel_ms: self.global_walk_cancel_ms.clamp(400, 2_000),
            per_node_walk_cancel_ms: self.per_node_walk_cancel_ms.clamp(1_000, 4_000),
            multi_fused_score_min: clamp_finite(self.multi_fused_score_min, 0.45, 0.90, 0.64),
        }
    }
}

fn clamp_finite(v: f64, lo: f64, hi: f64, fallback: f64) -> f64 {
    if v.is_finite() {
        v.clamp(lo, hi)
    } else {
        fallback
    }
}

fn clamp_finite_f32(v: f32, lo: f32, hi: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v.clamp(lo, hi)
    } else {
        fallback
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct FallEvalMetrics {
    pub split: String,
    pub total_sessions: usize,
    pub fall_sessions: usize,
    pub non_fall_sessions: usize,
    pub tp: usize,
    pub fp: usize,
    pub tn: usize,
    pub fn_count: usize,
    pub precision: f64,
    pub recall: f64,
    pub f1: f64,
    pub mean_alert_latency_secs: Option<f64>,
    pub objective_score: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct FallEvaluationSummary {
    pub split_method: String,
    pub candidates_evaluated: usize,
    pub train_before: FallEvalMetrics,
    pub train_after: FallEvalMetrics,
    pub test_before: Option<FallEvalMetrics>,
    pub test_after: Option<FallEvalMetrics>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FallParamsFile {
    pub version: u32,
    pub updated_at: String,
    pub tuned_source: String,
    pub tuned_baseline_scale: f64,
    pub false_positives_logged: u64,
    pub auto_recovered_count: u64,
    pub params: FallTuningParams,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evaluation: Option<FallEvaluationSummary>,
}

impl Default for FallParamsFile {
    fn default() -> Self {
        Self {
            version: 1,
            updated_at: String::new(),
            tuned_source: "default".into(),
            tuned_baseline_scale: 1.0,
            false_positives_logged: 0,
            auto_recovered_count: 0,
            params: FallTuningParams::default(),
            evaluation: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct FallNodeInput {
    pub key: (String, u8),
    pub node_id: u8,
    pub last_seen_ms: u64,
    pub frames_received: u64,
    pub rssi_dbm: f64,
    pub snr_db: f64,
    pub dom_stream_id: u64,
    pub smoothed_motion: f64,
    pub short_motion: f64,
    pub raw_motion: f64,
    pub calibrated_noise_floor: Option<f64>,
    pub baseline_motion: f64,
    pub db_motion_energy: f64,
    pub impact_jerk: f64,
    pub peak_motion_1s: f64,
    pub peak_jerk_1s: f64,
    pub peak_energy_spike_1s: f64,
    pub peak_db_energy_1s: f64,
    pub last_rssi_spike_db: f64,
    pub last_peak_ms: u64,
    pub inst_phase_shock: f64,
    pub edge_vitals: Option<EdgeVitalsInfo>,
    pub has_baseline_amp: bool,
    pub amp_ema: Vec<f64>,
    pub fallback_pre_amp: Option<Vec<f64>>,
}

#[derive(Debug, Clone)]
pub struct FallTickInput {
    pub now_ms: u64,
    pub node_inputs: Vec<FallNodeInput>,
    pub estimated_zone: Option<String>,
    pub raw_presence: bool,
    pub max_motion: f64,
    pub absent_streak: u32,
}

fn build_fall_node_inputs(nodes: &HashMap<(String, u8), NodeRuntimeState>) -> Vec<FallNodeInput> {
    nodes
        .iter()
        .map(|(k, node)| {
            let fallback_pre_amp = if node.frame_history.len() >= 5 {
                let take_n = node.frame_history.len().min(10);
                let n_sub = node.amp_ema.len();
                if n_sub > 0 {
                    let mut mean = vec![0.0; n_sub];
                    let mut count = 0usize;
                    for f in node.frame_history.iter().take(take_n) {
                        if f.len() == n_sub {
                            for i in 0..n_sub {
                                mean[i] += f[i];
                            }
                            count += 1;
                        }
                    }
                    if count > 0 {
                        for m in &mut mean {
                            *m /= count as f64;
                        }
                        Some(mean)
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            };
            FallNodeInput {
                key: k.clone(),
                node_id: node.node_id,
                last_seen_ms: node.last_seen_ms,
                frames_received: node.frames_received,
                rssi_dbm: node.rssi_dbm,
                snr_db: node.snr_db,
                dom_stream_id: node.dom_stream_id,
                smoothed_motion: node.smoothed_motion,
                short_motion: node.short_motion,
                raw_motion: node.raw_motion,
                calibrated_noise_floor: node.calibrated_noise_floor,
                baseline_motion: node.baseline_motion,
                db_motion_energy: node.db_motion_energy,
                impact_jerk: node.impact_jerk,
                peak_motion_1s: node.peak_motion_1s,
                peak_jerk_1s: node.peak_jerk_1s,
                peak_energy_spike_1s: node.peak_energy_spike_1s,
                peak_db_energy_1s: node.peak_db_energy_1s,
                last_rssi_spike_db: node.last_rssi_spike_db,
                last_peak_ms: node.last_peak_ms,
                inst_phase_shock: compute_phase_shock(&node.phase_history),
                edge_vitals: node.edge_vitals.clone(),
                has_baseline_amp: node.baseline_amp.is_some(),
                amp_ema: node.amp_ema.clone(),
                fallback_pre_amp,
            }
        })
        .collect()
}

struct NodeFallSample {
    impact_score: f64,
    phase_shock_ema: f64,
    still_frames: u32,
    active_frames: u32,
    continuous_walk_ticks: u32,
    calm_pre_amp: Option<Vec<f64>>,
    calm_pre_stream_id: u64,
    pre_amp: Option<Vec<f64>>,
    pre_stream_id: u64,
    baseline_shift_after_impact: f64,
    last_impact_ms: u64,
    walk_cooldown_until_ms: u64,
    pre_walk_motion_ema: f64,
    pre_db_energy: f64,
    peak_db_energy: f64,
    peak_motion_held: f64,
    peak_jerk_held: f64,
    peak_rssi_held: f64,
    post_db_energy_ema: f64,
}

fn compute_phase_shock(phase_history: &VecDeque<(Vec<bool>, Vec<f64>)>) -> f64 {
    let n = phase_history.len();
    if n < 3 {
        return 0.0;
    }
    let start = n.saturating_sub(6);
    let mut max_step_rms = 0.0_f64;
    for idx in (start + 1)..n {
        let (ref mask_prev, ref phi_prev) = phase_history[idx - 1];
        let (ref mask_cur, ref phi_cur) = phase_history[idx];
        let k_len = phi_prev
            .len()
            .min(phi_cur.len())
            .min(mask_prev.len())
            .min(mask_cur.len());
        if k_len < 8 {
            continue;
        }
        // Order subcarriers cleanly in baseband frequency order when 64-SC ESP32 null/guard carriers
        // ([0] and [27..=37]) are inactive, avoiding 2*pi unwrap discontinuities across zeroed bands.
        let use_ht64_order = k_len == 64
            && (27..=37).all(|k| !(mask_prev[k] && mask_cur[k]));
        let mut active_pts: Vec<(isize, f64, f64)> = Vec::with_capacity(k_len);
        if use_ht64_order {
            for k in 38..64 {
                if mask_prev[k] && mask_cur[k] {
                    let d = phi_cur[k] - phi_prev[k];
                    active_pts.push((k as isize - 64, d.cos(), d.sin()));
                }
            }
            for k in 1..=26 {
                if mask_prev[k] && mask_cur[k] {
                    let d = phi_cur[k] - phi_prev[k];
                    active_pts.push((k as isize, d.cos(), d.sin()));
                }
            }
        } else {
            for k in 0..k_len {
                if mask_prev[k] && mask_cur[k] {
                    let d = phi_cur[k] - phi_prev[k];
                    active_pts.push((k as isize, d.cos(), d.sin()));
                }
            }
        }
        if active_pts.len() < 8 {
            continue;
        }
        // 1. Estimate linear SFO slope via adjacent-carrier circular conjugate product (CFO-invariant).
        let mut slope_re = 0.0_f64;
        let mut slope_im = 0.0_f64;
        let mut slope_pairs = 0usize;
        for w in active_pts.windows(2) {
            if w[1].0 - w[0].0 == 1 {
                slope_re += w[1].1 * w[0].1 + w[1].2 * w[0].2;
                slope_im += w[1].2 * w[0].1 - w[1].1 * w[0].2;
                slope_pairs += 1;
            }
        }
        let slope = if slope_pairs >= 4 {
            slope_im.atan2(slope_re)
        } else {
            0.0
        };
        // 2. Remove SFO linear slope, then estimate & remove random per-packet CFO constant mean.
        let mut cfo_re = 0.0_f64;
        let mut cfo_im = 0.0_f64;
        let mut desloped: Vec<(f64, f64)> = Vec::with_capacity(active_pts.len());
        for &(fk, cr, ci) in &active_pts {
            let ang = -slope * (fk as f64);
            let (sa, ca) = ang.sin_cos();
            let vr = cr * ca - ci * sa;
            let vi = ci * ca + cr * sa;
            cfo_re += vr;
            cfo_im += vi;
            desloped.push((vr, vi));
        }
        let cfo_mag = (cfo_re * cfo_re + cfo_im * cfo_im).sqrt();
        let (cfo_cos, cfo_sin) = if cfo_mag > 1e-9 {
            (cfo_re / cfo_mag, cfo_im / cfo_mag)
        } else {
            (1.0, 0.0)
        };
        let mut sq = 0.0_f64;
        for &(vr, vi) in &desloped {
            let rr = vr * cfo_cos + vi * cfo_sin;
            let ri = vi * cfo_cos - vr * cfo_sin;
            let resid = ri.atan2(rr);
            sq += resid * resid;
        }
        let rms = (sq / desloped.len() as f64).sqrt();
        max_step_rms = max_step_rms.max(rms);
    }
    // Subtract calm-room sanitized phase residual (~0.14 rad) so stationary CFO/SFO jitter stays ~0.00.
    ((max_step_rms - 0.14).max(0.0) / 0.85).clamp(0.0, 1.5)
}

pub struct FallEngine {
    per_node: HashMap<(String, u8), NodeFallSample>,
    status: String,
    phase: String,
    confidence: f64,
    raw_confidence: f64,
    node_coverage_factor: f64,
    online_nodes: usize,
    expected_nodes: usize,
    fused_score: f64,
    contributing_nodes: Vec<u8>,
    zone: Option<String>,
    triggered_at_ms: Option<u64>,
    monitor_started_ms: Option<u64>,
    reason: String,
    cooldown_until_ms: u64,
    false_positives_logged: u64,
    params: FallTuningParams,
    tuned_baseline_scale: f64,
    last_false_positive_backup: Option<(u64, f64)>,
    impact_component: f64,
    phase_shock_component: f64,
    stillness_component: f64,
    posture_shift_component: f64,
    corroboration_nodes: usize,
    auto_recovered_count: u64,
    recovery_active_ticks: u32,
    room_walk_ticks: u32,
    room_walk_cooldown_until_ms: u64,
    post_impact_room_walk_ticks: u32,
    absent_during_monitor_ticks: u32,
    /// Timestamp when walking/absence cancellation last wiped monitoring state, preventing stale pre-cancel peaks from re-arming.
    last_walk_cancel_ms: u64,
}

impl FallEngine {
    fn coverage_factor_for_nodes(online_nodes: usize, expected_nodes: usize) -> f64 {
        if expected_nodes == 0 || online_nodes >= expected_nodes {
            1.0
        } else if online_nodes == 2 {
            0.78
        } else if online_nodes == 1 {
            0.58
        } else {
            0.45
        }
    }

    pub fn new() -> Self {
        Self::with_params(FallTuningParams::default())
    }

    pub fn with_params(params: FallTuningParams) -> Self {
        let p = params.sanitized();
        let baseline = p.sensitivity_scale;
        Self {
            per_node: HashMap::new(),
            status: "normal".into(),
            phase: "idle".into(),
            confidence: 0.0,
            raw_confidence: 0.0,
            node_coverage_factor: 1.0,
            online_nodes: 0,
            expected_nodes: 3,
            fused_score: 0.0,
            contributing_nodes: Vec::new(),
            zone: None,
            triggered_at_ms: None,
            monitor_started_ms: None,
            reason: "Không phát hiện va chạm bất thường".into(),
            cooldown_until_ms: 0,
            false_positives_logged: 0,
            params: p,
            tuned_baseline_scale: baseline,
            last_false_positive_backup: None,
            impact_component: 0.0,
            phase_shock_component: 0.0,
            stillness_component: 0.0,
            posture_shift_component: 0.0,
            corroboration_nodes: 0,
            auto_recovered_count: 0,
            recovery_active_ticks: 0,
            room_walk_ticks: 0,
            room_walk_cooldown_until_ms: 0,
            post_impact_room_walk_ticks: 0,
            absent_during_monitor_ticks: 0,
            last_walk_cancel_ms: 0,
        }
    }

    fn acknowledge(&mut self, now_ms: u64) {
        self.status = "normal".into();
        self.phase = "idle".into();
        self.confidence = 0.0;
        self.raw_confidence = 0.0;
        self.fused_score = 0.0;
        self.contributing_nodes.clear();
        self.triggered_at_ms = None;
        self.monitor_started_ms = None;
        self.reason = "Đã xác nhận kiểm tra".into();
        self.cooldown_until_ms = now_ms + 8_000;
        self.impact_component = 0.0;
        self.phase_shock_component = 0.0;
        self.stillness_component = 0.0;
        self.posture_shift_component = 0.0;
        self.corroboration_nodes = 0;
        self.recovery_active_ticks = 0;
        self.room_walk_ticks = 0;
        self.room_walk_cooldown_until_ms = 0;
        self.post_impact_room_walk_ticks = 0;
        self.absent_during_monitor_ticks = 0;
        self.last_walk_cancel_ms = 0;
        self.per_node.clear();
    }

    fn reset_all(&mut self, now_ms: u64) {
        self.false_positives_logged = 0;
        self.params.sensitivity_scale = self.tuned_baseline_scale;
        self.last_false_positive_backup = None;
        self.acknowledge(now_ms);
        self.cooldown_until_ms = 0;
        self.reason = format!(
            "Đã đặt lại bộ dò té ngã 4 pha ({:.2}x)",
            self.params.sensitivity_scale
        );
    }

    fn report_false_positive(&mut self, now_ms: u64) {
        self.last_false_positive_backup =
            Some((self.false_positives_logged, self.params.sensitivity_scale));
        self.false_positives_logged += 1;
        // Gently tighten thresholds without ever making the detector deaf to real falls.
        self.params.sensitivity_scale =
            (self.params.sensitivity_scale * 1.04).min(self.params.max_sensitivity_scale);
        self.acknowledge(now_ms);
        self.reason = format!(
            "Đã ghi nhận báo nhầm #{} · ngưỡng an toàn ({:.2}x)",
            self.false_positives_logged, self.params.sensitivity_scale
        );
    }

    fn undo_last_false_positive(&mut self) -> bool {
        if let Some((prev_fp, prev_scale)) = self.last_false_positive_backup.take() {
            self.false_positives_logged = prev_fp;
            self.params.sensitivity_scale = prev_scale;
            self.reason = format!(
                "Đã hoàn tác báo nhầm · khôi phục ngưỡng ({:.2}x)",
                self.params.sensitivity_scale
            );
            true
        } else {
            false
        }
    }

    fn reset_sensitivity(&mut self) {
        self.params.sensitivity_scale = self.tuned_baseline_scale;
    }

    pub fn check_auto_recovery_inputs(
        &mut self,
        inputs: &[FallNodeInput],
        max_motion: f64,
        raw_presence: bool,
        absent_streak: u32,
        now_ms: u64,
    ) {
        if self.status != "alert" {
            self.recovery_active_ticks = 0;
            return;
        }
        let since_trig = self
            .triggered_at_ms
            .map_or(u64::MAX, |t| now_ms.saturating_sub(t));
        if !raw_presence && absent_streak >= 80 && since_trig >= 15_000 {
            self.acknowledge(now_ms);
            self.reason = "Phòng đã trống >= 8s — tự động giải phóng cảnh báo".into();
            return;
        }
        if since_trig >= 8_000 {
            let active_recovery_nodes = inputs
                .iter()
                .filter(|n| {
                    now_ms.saturating_sub(n.last_seen_ms) <= NODE_ACTIVE_WINDOW_MS
                        && n.smoothed_motion >= 0.110
                        && (n.db_motion_energy >= 0.35 || n.smoothed_motion >= 0.150)
                })
                .count();
            let single_strong_standup = inputs.iter().any(|n| {
                if now_ms.saturating_sub(n.last_seen_ms) > NODE_ACTIVE_WINDOW_MS {
                    return false;
                }
                let fresh_edge = n
                    .edge_vitals
                    .as_ref()
                    .filter(|ev| now_ms.saturating_sub(ev.received_at_ms) <= 2_500)
                    .map(|ev| ev.motion_energy)
                    .unwrap_or(0.0);
                (n.smoothed_motion >= 0.175 && n.db_motion_energy >= 0.60)
                    || (n.smoothed_motion >= 0.145 && fresh_edge >= 9.0)
            });
            let intentional_recovery =
                active_recovery_nodes >= 2 || (single_strong_standup && max_motion >= 0.145);
            if intentional_recovery {
                self.recovery_active_ticks = self.recovery_active_ticks.saturating_add(1);
                if self.recovery_active_ticks >= 20 {
                    self.auto_recovered_count += 1;
                    self.acknowledge(now_ms);
                    self.reason = format!(
                        "Người đã tự đứng dậy / hồi phục vận động (#{} tự giải phóng)",
                        self.auto_recovered_count
                    );
                }
            } else {
                // Decay rapidly on calm floor frames so intermittent breathing or noisy edge spikes
                // can never accumulate to cancel an active fall escalation countdown.
                self.recovery_active_ticks = self.recovery_active_ticks.saturating_sub(3);
            }
        }
    }

    fn check_auto_recovery(
        &mut self,
        nodes: &HashMap<(String, u8), NodeRuntimeState>,
        max_motion: f64,
        raw_presence: bool,
        absent_streak: u32,
        now_ms: u64,
    ) {
        if self.status != "alert" {
            self.recovery_active_ticks = 0;
            return;
        }
        let inputs = build_fall_node_inputs(nodes);
        self.check_auto_recovery_inputs(&inputs, max_motion, raw_presence, absent_streak, now_ms);
    }

    fn update(
        &mut self,
        nodes: &HashMap<(String, u8), NodeRuntimeState>,
        estimated_zone: Option<String>,
        raw_presence: bool,
        now_ms: u64,
    ) -> FallAssessment {
        let inputs = build_fall_node_inputs(nodes);
        self.update_from_inputs(&inputs, estimated_zone, raw_presence, now_ms)
    }

    pub fn update_from_inputs(
        &mut self,
        inputs: &[FallNodeInput],
        estimated_zone: Option<String>,
        raw_presence: bool,
        now_ms: u64,
    ) -> FallAssessment {
        let p = &self.params;
        let sens = p.sensitivity_scale;
        let online_nodes_live = inputs
            .iter()
            .filter(|n| now_ms.saturating_sub(n.last_seen_ms) <= NODE_ACTIVE_WINDOW_MS)
            .count();
        let coverage_factor =
            Self::coverage_factor_for_nodes(online_nodes_live, self.expected_nodes);
        self.online_nodes = online_nodes_live.min(self.expected_nodes);
        self.node_coverage_factor = coverage_factor;

        // Hold alert until operator acknowledges or Phase 4 auto-recovery triggers,
        // while keeping reported confidence honest when nodes drop offline.
        if self.status == "alert" {
            let base_raw = if self.raw_confidence > 0.0 {
                self.raw_confidence
            } else {
                self.confidence
            };
            self.confidence = (base_raw * coverage_factor).clamp(0.25, 0.99);
            return self.snapshot();
        }
        if now_ms < self.cooldown_until_ms {
            return self.snapshot();
        }

        let impact_thresh = p.impact_thresh * sens;
        let edge_energy_min = p.edge_energy_min * sens as f32;
        let still_short_max = p.still_short_motion_max;
        let still_fast_max = still_short_max * 0.875;
        let still_db_max = p.still_db_collapsed_max;
        let room_calm_short_max = still_short_max + 0.018;
        let room_calm_db_max = still_db_max + 0.12;
        let walk_reject_motion = 0.068;

        // Track room-wide activity continuously across ALL active nodes so walking from one
        // node to another (leaving Node 1 quiet while Node 2/3 move) is never mistaken for falling,
        // and note any strong nearby calm anchor node so distant weak-link RF glitches cannot spoof falls.
        let mut room_max_smoothed = 0.0_f64;
        let mut room_max_short = 0.0_f64;
        let mut room_max_db = 0.0_f64;
        let mut best_strong_calm_rssi = f64::NEG_INFINITY;
        for node in inputs {
            if now_ms.saturating_sub(node.last_seen_ms) <= NODE_ACTIVE_WINDOW_MS && node.frames_received >= 20 {
                room_max_smoothed = room_max_smoothed.max(node.smoothed_motion);
                room_max_short = room_max_short.max(node.short_motion);
                room_max_db = room_max_db.max(node.db_motion_energy);
                let fresh_edge = node
                    .edge_vitals
                    .as_ref()
                    .filter(|ev| now_ms.saturating_sub(ev.received_at_ms) <= 3_500)
                    .map(|ev| ev.motion_energy)
                    .unwrap_or(0.0);
                let node_peak_idle = now_ms.saturating_sub(node.last_peak_ms) > 1_800
                    || node.peak_motion_1s < 0.075;
                if node.rssi_dbm >= -40.0
                    && node.smoothed_motion < 0.055
                    && node.short_motion < 0.060
                    && node.db_motion_energy < 0.14
                    && fresh_edge < 5.0
                    && node_peak_idle
                {
                    best_strong_calm_rssi = best_strong_calm_rssi.max(node.rssi_dbm);
                }
            }
        }
        if self.monitor_started_ms.is_none() {
            if room_max_smoothed >= p.room_walk_shield_motion || room_max_db >= 0.45 {
                self.room_walk_ticks = self.room_walk_ticks.saturating_add(1);
                if self.room_walk_ticks >= p.room_walk_shield_ticks {
                    self.room_walk_cooldown_until_ms = self
                        .room_walk_cooldown_until_ms
                        .max(now_ms + p.room_walk_cooldown_ms);
                }
            } else {
                self.room_walk_ticks = self.room_walk_ticks.saturating_sub(1);
            }
        }
        let room_walking_shield = self.room_walk_ticks >= p.room_walk_shield_ticks
            || now_ms < self.room_walk_cooldown_until_ms;

        let mut any_recent_impact = false;
        let mut weighted_sum = 0.0;
        let mut weight_total = 0.0;
        let mut active_contributors: Vec<u8> = Vec::new();
        let mut support_nodes: Vec<u8> = Vec::new();
        let mut best_post_still = false;
        let mut best_still_frames = 0u32;
        let mut best_baseline_shift = 0.0_f64;
        let mut best_impact_comp = 0.0_f64;
        let mut best_phase_shock = 0.0_f64;
        let mut best_still_comp = 0.0_f64;
        let mut best_peak_j = 0.0_f64;
        let mut best_peak_m = 0.0_f64;
        let mut best_peak_db = 0.0_f64;
        let mut best_rssi_drop = 0.0_f64;
        let mut best_post_quiet_ratio = 1.0_f64;
        let mut best_edge_crash = false;
        let mut server_contributors = 0usize;

        for node in inputs {
            if now_ms.saturating_sub(node.last_seen_ms) > NODE_ACTIVE_WINDOW_MS
                || node.frames_received < 20
            {
                continue;
            }
            let entry = self
                .per_node
                .entry(node.key.clone())
                .or_insert_with(|| NodeFallSample {
                    impact_score: 0.0,
                    phase_shock_ema: 0.0,
                    still_frames: 0,
                    active_frames: 0,
                    continuous_walk_ticks: 0,
                    calm_pre_amp: None,
                    calm_pre_stream_id: 0,
                    pre_amp: None,
                    pre_stream_id: 0,
                    baseline_shift_after_impact: 0.0,
                    last_impact_ms: 0,
                    walk_cooldown_until_ms: 0,
                    pre_walk_motion_ema: node.smoothed_motion,
                    pre_db_energy: node.db_motion_energy,
                    peak_db_energy: 0.0,
                    peak_motion_held: 0.0,
                    peak_jerk_held: 0.0,
                    peak_rssi_held: 0.0,
                    post_db_energy_ema: node.db_motion_energy,
                });

            if entry.last_impact_ms == 0 {
                entry.pre_walk_motion_ema =
                    entry.pre_walk_motion_ema * 0.90 + node.smoothed_motion * 0.10;
                if node.smoothed_motion >= 0.125 {
                    entry.continuous_walk_ticks = entry.continuous_walk_ticks.saturating_add(1);
                    if entry.continuous_walk_ticks >= 12 {
                        entry.walk_cooldown_until_ms = entry.walk_cooldown_until_ms.max(now_ms + 1_800);
                    }
                } else {
                    entry.continuous_walk_ticks = 0;
                }
            } else {
                entry.continuous_walk_ticks = 0;
            }

            // Keep clean calm baseline updated ONLY before an impact so sitting down or slow posture
            // transitions are compared against genuine pre-impact posture, never mid-crash frames.
            if entry.last_impact_ms == 0
                && node.short_motion < 0.065
                && !node.amp_ema.is_empty()
                && node.frames_received >= 4
            {
                entry.calm_pre_amp = Some(node.amp_ema.clone());
                entry.calm_pre_stream_id = node.dom_stream_id;
            }

            let inst_phase_shock = node.inst_phase_shock;
            // Use 1.8s held peaks so 6.3-13 Hz ESP32 fall spikes are never missed between 100ms ticks,
            // but ignore peaks already present before a global walk/absence cancellation.
            let stale_pre_cancel_peak =
                self.last_walk_cancel_ms > 0 && node.last_peak_ms <= self.last_walk_cancel_ms;
            let peak_active =
                now_ms.saturating_sub(node.last_peak_ms) <= 1_800 && !stale_pre_cancel_peak;
            if entry.last_impact_ms == 0 && !peak_active && inst_phase_shock < 0.05 {
                // Fast-clear stale promiscuous/AP-hop phase spikes once no impact peak is active.
                entry.phase_shock_ema *= 0.35;
                if entry.phase_shock_ema < 0.02 {
                    entry.phase_shock_ema = 0.0;
                }
            } else {
                entry.phase_shock_ema = entry.phase_shock_ema * 0.60 + inst_phase_shock * 0.40;
            }
            let node_phase_shock = entry.phase_shock_ema.max(inst_phase_shock);
            let peak_m = if peak_active {
                node.peak_motion_1s.max(node.raw_motion)
            } else {
                node.raw_motion
            };
            let peak_j = if peak_active {
                node.peak_jerk_1s.max(node.impact_jerk)
            } else {
                node.impact_jerk
            };
            let peak_e = if peak_active {
                node.peak_energy_spike_1s
            } else {
                0.0
            };
            let peak_db = if peak_active {
                node.peak_db_energy_1s.max(node.db_motion_energy)
            } else {
                node.db_motion_energy
            };
            let rssi_d = if peak_active {
                node.last_rssi_spike_db
            } else {
                0.0
            };
            let floor_est = node
                .calibrated_noise_floor
                .map(|f| f.min(0.042))
                .unwrap_or_else(|| (node.baseline_motion * 0.72).min(0.038));
            let adj_peak_m = (peak_m - floor_est).max(0.0);
            let motion_excess = (adj_peak_m - node.smoothed_motion)
                .max(node.short_motion - node.smoothed_motion)
                .max(0.0);

            if entry.last_impact_ms == 0 {
                entry.pre_db_energy = entry.pre_db_energy * 0.88 + node.db_motion_energy * 0.12;
            }

            let edge_ev_energy = node
                .edge_vitals
                .as_ref()
                .filter(|ev| now_ms.saturating_sub(ev.received_at_ms) <= 3_500)
                .map(|ev| ev.motion_energy)
                .unwrap_or(0.0);
            let edge_corroborated = node.frames_received >= 30
                && node.edge_vitals.as_ref().map_or(false, |ev| {
                    now_ms.saturating_sub(ev.received_at_ms) <= 3_500
                        && ev.fall_detected
                        && ev.motion_energy >= edge_energy_min
                });

            let db_burst = node.frames_received >= 30
                && entry.pre_db_energy >= 0.01
                && peak_db >= (2.0 * (p.impact_db_min / 0.65)) * sens
                && peak_db >= entry.pre_db_energy * 2.8
                && peak_j >= (0.050 * (p.impact_thresh / 0.072)) * sens
                && peak_m >= (0.150 * (p.impact_motion_min / 0.175)) * sens;

            let strong_edge_crash = edge_ev_energy >= (edge_energy_min * (14.0 / 9.0))
                && peak_db >= (0.75 * (p.impact_db_min / 0.65)) * sens
                && peak_m >= (0.140 * (p.impact_motion_min / 0.175)) * sens;

            let has_real_energy_burst = peak_db >= p.impact_db_min * sens
                || (edge_corroborated && peak_db >= (0.40 * (p.impact_db_min / 0.65)) * sens)
                || (edge_ev_energy >= (edge_energy_min * (14.0 / 9.0))
                    && peak_db >= (0.50 * (p.impact_db_min / 0.65)) * sens);

            let raw_server_impact = (peak_j >= impact_thresh
                && peak_m >= p.impact_motion_min * sens
                && has_real_energy_burst)
                || db_burst
                || strong_edge_crash
                || (motion_excess >= (0.075 * (p.impact_motion_min / 0.175)) * sens
                    && peak_j >= (0.056 * (p.impact_thresh / 0.072)) * sens
                    && peak_m >= (0.155 * (p.impact_motion_min / 0.175)) * sens
                    && has_real_energy_burst
                    && (peak_e >= 0.18 || rssi_d >= 3.5 || inst_phase_shock >= 0.50));

            // Guard against distant weak-link RF glitches when an unobstructed strong nearby node is dead calm
            // (>= 12 dB stronger) and this distant node has no genuine hardware edge energy burst.
            let strong_anchor_dead_calm = best_strong_calm_rssi.is_finite()
                && node.rssi_dbm <= best_strong_calm_rssi - 12.0
                && node.rssi_dbm <= -41.5;
            let weak_distant_rf_noise = strong_anchor_dead_calm
                && edge_ev_energy < p.edge_energy_min
                && !(peak_j >= 0.115 && peak_m >= 0.32 && peak_db >= 1.80 && inst_phase_shock >= 0.45);

            // Suppress steady walking footsteps from arming fall impacts, while still allowing
            // unmistakable mid-walk trip/fall crashes to enter Phase 2 stillness verification.
            let walking_already = entry.pre_walk_motion_ema >= 0.14
                || entry.continuous_walk_ticks >= 10
                || room_walking_shield;
            let in_walk_cooldown = now_ms < entry.walk_cooldown_until_ms;
            let crash_spike_over_walk = peak_j >= (impact_thresh * 1.30)
                && peak_m >= (entry.pre_walk_motion_ema * 1.45).max(0.22 * sens)
                && peak_db >= 0.95 * sens
                && (edge_ev_energy >= p.edge_energy_min
                    || rssi_d >= 3.5
                    || peak_db >= 1.35
                    || node_phase_shock >= 0.42);
            let crash_override = crash_spike_over_walk
                || (edge_corroborated && peak_db >= 0.85 && peak_m >= 0.20)
                || (edge_ev_energy >= 18.0 && peak_db >= 1.05 && peak_m >= 0.22)
                || (inst_phase_shock >= 0.52
                    && peak_j >= impact_thresh * 1.45
                    && peak_m >= 0.25
                    && peak_db >= 1.00);
            let server_impact = raw_server_impact
                && !weak_distant_rf_noise
                && (!in_walk_cooldown || crash_override)
                && (!walking_already || crash_override);

            if server_impact {
                server_contributors += 1;
                best_peak_j = best_peak_j.max(peak_j);
                best_peak_m = best_peak_m.max(peak_m);
                best_peak_db = best_peak_db.max(peak_db);
                best_rssi_drop = best_rssi_drop.max(rssi_d);
            }

            if server_impact {
                let j_part = (peak_j / impact_thresh).min(2.0) * 0.32;
                let m_part = (motion_excess / 0.08).min(1.5) * 0.22;
                let db_part = (peak_db / 2.5).min(1.0) * 0.18;
                let phase_bonus = (node_phase_shock * 0.14).min(0.14);
                let e_part = (peak_e / 0.25).min(1.0) * 0.12 + (rssi_d / 6.0).min(1.0) * 0.10;
                let edge_bonus = if edge_corroborated || edge_ev_energy >= 14.0 { 0.12 } else { 0.0 };
                let new_score =
                    (0.40 + j_part + m_part + db_part.max(e_part) + phase_bonus + edge_bonus)
                        .clamp(0.46, 0.98);
                let since_prev = now_ms.saturating_sub(entry.last_impact_ms);
                if entry.last_impact_ms == 0 || since_prev > 6_500 {
                    entry.still_frames = 0;
                    entry.active_frames = 0;
                    entry.last_impact_ms = now_ms;
                    entry.peak_db_energy = peak_db;
                    entry.peak_motion_held = peak_m;
                    entry.peak_jerk_held = peak_j;
                    entry.peak_rssi_held = rssi_d;
                    entry.post_db_energy_ema = peak_db;
                    if let Some(ref calm) = entry.calm_pre_amp {
                        entry.pre_amp = Some(calm.clone());
                        entry.pre_stream_id = entry.calm_pre_stream_id;
                    } else if let Some(ref fallback) = node.fallback_pre_amp {
                        entry.pre_amp = Some(fallback.clone());
                        entry.pre_stream_id = node.dom_stream_id;
                    }
                }
                entry.peak_db_energy = entry.peak_db_energy.max(peak_db);
                entry.peak_motion_held = entry.peak_motion_held.max(peak_m);
                entry.peak_jerk_held = entry.peak_jerk_held.max(peak_j);
                entry.peak_rssi_held = entry.peak_rssi_held.max(rssi_d);
                entry.impact_score = entry.impact_score.max(new_score);
            }

            // Secondary room disturbance check for multi-node corroboration.
            let weak_link = node.snr_db < 53.0 || node.rssi_dbm <= -46.0;
            let corr_ok = if weak_link {
                peak_m >= 0.115 * sens
                    || peak_db >= 0.75
                    || edge_ev_energy >= 8.0
                    || (inst_phase_shock >= 0.65 && peak_m >= 0.085)
            } else {
                peak_m >= 0.095 * sens
                    || peak_db >= 0.52
                    || edge_ev_energy >= 6.0
                    || (inst_phase_shock >= 0.55 && peak_m >= 0.075)
            };
            if !server_impact && corr_ok {
                support_nodes.push(node.node_id);
            }

            let since_impact = now_ms.saturating_sub(entry.last_impact_ms);
            if entry.last_impact_ms > 0 && since_impact <= 8_000 {
                let inst_adj = (node.raw_motion - floor_est).max(0.0);
                let fast_motion = node.short_motion.min(inst_adj * 1.15 + 0.01);
                let db_collapsed = entry.peak_db_energy >= p.impact_db_min
                    && node.db_motion_energy <= still_db_max;
                if since_impact >= 650 {
                    entry.post_db_energy_ema =
                        entry.post_db_energy_ema * 0.72 + node.db_motion_energy * 0.28;
                    if (fast_motion < still_fast_max && node.short_motion < still_short_max)
                        || (db_collapsed && inst_adj < (still_short_max + 0.024) && since_impact >= 900)
                    {
                        entry.still_frames += 1;
                    } else if since_impact >= 900
                        && !db_collapsed
                        && node.short_motion >= (still_short_max + 0.011)
                        && node.smoothed_motion >= walk_reject_motion
                        && (node.db_motion_energy >= (still_db_max + 0.02) || inst_adj >= 0.080)
                    {
                        entry.active_frames += 1;
                        entry.still_frames = entry.still_frames.saturating_sub(1);
                    }
                    if let Some(ref pre) = entry.pre_amp {
                        if pre.len() == node.amp_ema.len() && !pre.is_empty() {
                            let n_cmp = pre.len();
                            let base_e: f64 =
                                pre[..n_cmp].iter().map(|v| v * v).sum::<f64>() + 1e-9;
                            let diff_e: f64 = (0..n_cmp)
                                .map(|i| (node.amp_ema[i] - pre[i]).powi(2))
                                .sum::<f64>();
                            let raw_bshift = (diff_e / base_e).sqrt().clamp(0.0, 1.5);
                            let same_stream = entry.pre_stream_id == node.dom_stream_id;
                            let cross_stream_crash = entry.peak_db_energy >= 0.80
                                && entry.peak_motion_held >= 0.16;
                            entry.baseline_shift_after_impact = if same_stream && raw_bshift <= 0.68 {
                                raw_bshift
                            } else if !same_stream && cross_stream_crash && raw_bshift <= 0.58 {
                                raw_bshift
                            } else {
                                0.0
                            };
                        }
                    }
                }

                let post_quiet_ratio = if entry.peak_db_energy > 0.30 {
                    entry.post_db_energy_ema / entry.peak_db_energy
                } else {
                    1.0
                };
                let cancel_ms = p.per_node_walk_cancel_ms;
                let sustained_walking = (since_impact >= cancel_ms
                    && entry.active_frames >= 6
                    && entry.still_frames < 2
                    && node.db_motion_energy > 0.22)
                    || (since_impact >= cancel_ms + 100
                        && entry.active_frames >= 10
                        && !db_collapsed
                        && node.short_motion >= 0.068
                        && node.smoothed_motion >= p.room_walk_shield_motion)
                    || (since_impact >= cancel_ms + 300
                        && entry.active_frames >= 5
                        && post_quiet_ratio > (p.max_post_quiet_ratio + 0.16)
                        && node.short_motion >= 0.072)
                    || (since_impact >= cancel_ms + 700
                        && entry.active_frames >= 5
                        && node.short_motion >= 0.072
                        && entry.still_frames < 2);
                if sustained_walking {
                    entry.impact_score = 0.0;
                    entry.still_frames = 0;
                    entry.active_frames = 0;
                    entry.last_impact_ms = 0;
                    entry.peak_db_energy = 0.0;
                    entry.peak_motion_held = 0.0;
                    entry.peak_jerk_held = 0.0;
                    entry.peak_rssi_held = 0.0;
                    entry.pre_amp = None;
                    entry.continuous_walk_ticks = 15;
                    entry.pre_walk_motion_ema = node.smoothed_motion.max(0.18);
                    entry.walk_cooldown_until_ms = now_ms + 3_000;
                    continue;
                }

                any_recent_impact = true;
                if !server_impact && entry.impact_score >= 0.44 {
                    server_contributors += 1;
                }
                if edge_corroborated || edge_ev_energy >= 14.0 {
                    best_edge_crash = true;
                }
                best_impact_comp = best_impact_comp.max(entry.impact_score);
                best_phase_shock = best_phase_shock.max(node_phase_shock);
                best_peak_j = best_peak_j.max(entry.peak_jerk_held);
                best_peak_m = best_peak_m.max(entry.peak_motion_held);
                best_peak_db = best_peak_db.max(entry.peak_db_energy);
                best_rssi_drop = best_rssi_drop.max(entry.peak_rssi_held);
                best_post_quiet_ratio = best_post_quiet_ratio.min(post_quiet_ratio);

                let snr_w = (0.4 + node.snr_db / 50.0).clamp(0.4, 1.2);
                best_still_frames = best_still_frames.max(entry.still_frames);
                let currently_still = (node.short_motion < still_fast_max
                    || inst_adj < still_fast_max
                    || db_collapsed)
                    && (node.smoothed_motion < 0.088 || db_collapsed);
                let phase2_bonus = if currently_still
                    && (entry.still_frames >= 3
                        || (since_impact >= 1_100
                            && entry.still_frames >= 2
                            && entry.peak_db_energy >= 0.70
                            && post_quiet_ratio <= p.max_post_quiet_ratio.min(0.40)))
                {
                    best_post_still = true;
                    let sc = (entry.still_frames as f64 / (p.min_still_frames as f64).max(1.0))
                        .clamp(0.4, 1.0);
                    best_still_comp = best_still_comp.max(sc);
                    0.24
                } else {
                    best_still_comp =
                        best_still_comp.max((entry.still_frames as f64 / 8.0).clamp(0.0, 0.35));
                    0.0
                };
                let phase3_bonus = (entry.baseline_shift_after_impact * 0.28).min(0.22);
                best_baseline_shift = best_baseline_shift.max(entry.baseline_shift_after_impact);
                let node_score = (entry.impact_score + phase2_bonus + phase3_bonus).clamp(0.0, 1.2);

                weighted_sum += snr_w * node_score;
                weight_total += snr_w;
                if node_score >= 0.44 {
                    active_contributors.push(node.node_id);
                }
            } else if entry.last_impact_ms > 0 && since_impact > 8_000 {
                entry.impact_score = 0.0;
                entry.still_frames = 0;
                entry.active_frames = 0;
                entry.last_impact_ms = 0;
                entry.peak_db_energy = 0.0;
                entry.peak_motion_held = 0.0;
                entry.peak_jerk_held = 0.0;
                entry.peak_rssi_held = 0.0;
                entry.pre_amp = None;
            }
        }

        if !any_recent_impact || weight_total <= 1e-6 {
            self.status = "normal".into();
            self.phase = "idle".into();
            self.confidence = 0.0;
            self.raw_confidence = 0.0;
            self.fused_score = 0.0;
            self.contributing_nodes.clear();
            self.monitor_started_ms = None;
            self.absent_during_monitor_ticks = 0;
            self.impact_component = 0.0;
            self.phase_shock_component = 0.0;
            self.stillness_component = 0.0;
            self.posture_shift_component = 0.0;
            self.corroboration_nodes = 0;
            self.reason = "Không phát hiện va chạm bất thường".into();
            return self.snapshot();
        }

        active_contributors.sort_unstable();
        active_contributors.dedup();
        support_nodes.sort_unstable();
        support_nodes.dedup();
        let mut total_agree = active_contributors.clone();
        total_agree.extend(support_nodes.iter().copied());
        total_agree.sort_unstable();
        total_agree.dedup();
        let corr_count = total_agree.len();

        let fused = (weighted_sum / weight_total).clamp(0.0, 1.2);
        let multi_node_score = if active_contributors.len() >= 2 {
            (fused + 0.15).min(1.0)
        } else if corr_count >= 2 {
            (fused + 0.06).min(0.95)
        } else {
            fused.min(1.0)
        };

        self.fused_score = multi_node_score;
        self.contributing_nodes = active_contributors;
        self.zone = estimated_zone;
        self.impact_component = best_impact_comp.clamp(0.0, 1.0);
        self.phase_shock_component = best_phase_shock.clamp(0.0, 1.0);
        self.stillness_component = best_still_comp.clamp(0.0, 1.0);
        self.posture_shift_component = (best_baseline_shift / 0.12).clamp(0.0, 1.0);
        self.corroboration_nodes = corr_count;

        let monitor_elapsed = match self.monitor_started_ms {
            Some(t0) => now_ms.saturating_sub(t0),
            None => {
                self.monitor_started_ms = Some(now_ms);
                self.post_impact_room_walk_ticks = 0;
                0
            }
        };

        let has_calibrated_room = inputs.iter().any(|n| n.has_baseline_amp);
        let walked_recently = self.room_walk_ticks >= p.room_walk_shield_ticks
            || self.post_impact_room_walk_ticks >= 4
            || now_ms < self.room_walk_cooldown_until_ms;
        // Cancel pending fall if the person walked out of the room leaving it unoccupied (`!raw_presence`).
        if !raw_presence && (has_calibrated_room || walked_recently) {
            self.absent_during_monitor_ticks = self.absent_during_monitor_ticks.saturating_add(1);
        } else {
            self.absent_during_monitor_ticks = 0;
        }
        if self.absent_during_monitor_ticks >= 6 {
            self.per_node.clear();
            self.status = "normal".into();
            self.phase = "idle".into();
            self.confidence = 0.0;
            self.raw_confidence = 0.0;
            self.fused_score = 0.0;
            self.contributing_nodes.clear();
            self.monitor_started_ms = None;
            self.post_impact_room_walk_ticks = 0;
            self.absent_during_monitor_ticks = 0;
            self.room_walk_cooldown_until_ms = now_ms + 3_000;
            self.last_walk_cancel_ms = now_ms;
            self.impact_component = 0.0;
            self.phase_shock_component = 0.0;
            self.stillness_component = 0.0;
            self.posture_shift_component = 0.0;
            self.corroboration_nodes = 0;
            self.reason = "Người đã rời khỏi phòng · hủy theo dõi va chạm".into();
            return self.snapshot();
        }

        // Global Room Walking Rejection:
        // If ANY node in the room keeps walking >= global_walk_cancel_ms after impact, cancel immediately!
        if monitor_elapsed >= p.global_walk_cancel_ms {
            if room_max_short >= 0.078
                && (room_max_db >= 0.25
                    || (monitor_elapsed >= p.global_walk_cancel_ms + 900 && room_max_smoothed >= 0.088))
            {
                self.post_impact_room_walk_ticks = self.post_impact_room_walk_ticks.saturating_add(1);
            } else {
                self.post_impact_room_walk_ticks = self.post_impact_room_walk_ticks.saturating_sub(1);
            }
            if self.post_impact_room_walk_ticks >= 5 {
                self.per_node.clear();
                self.status = "normal".into();
                self.phase = "idle".into();
                self.confidence = 0.0;
                self.raw_confidence = 0.0;
                self.fused_score = 0.0;
                self.contributing_nodes.clear();
                self.monitor_started_ms = None;
                self.post_impact_room_walk_ticks = 0;
                self.absent_during_monitor_ticks = 0;
                self.room_walk_ticks = p.room_walk_shield_ticks.max(12);
                self.room_walk_cooldown_until_ms = now_ms + 3_000;
                self.last_walk_cancel_ms = now_ms;
                self.impact_component = 0.0;
                self.phase_shock_component = 0.0;
                self.stillness_component = 0.0;
                self.posture_shift_component = 0.0;
                self.corroboration_nodes = 0;
                self.reason = "Phát hiện di chuyển đi bộ trong phòng · hủy theo dõi va chạm".into();
                return self.snapshot();
            }
        }

        let online_nodes_total = online_nodes_live;

        let room_now_calm =
            room_max_short < room_calm_short_max
                && room_max_db < room_calm_db_max
                && self.post_impact_room_walk_ticks < 3;

        let multi_corroborated = (self.contributing_nodes.len() >= 2
            || (self.contributing_nodes.len() == 1 && corr_count >= 2))
            && multi_node_score >= p.multi_fused_score_min
            && room_now_calm
            && best_post_still
            && best_still_frames >= p.min_still_frames
            && best_post_quiet_ratio <= p.max_post_quiet_ratio
            && (best_peak_db >= 0.72 || best_edge_crash)
            && (best_phase_shock >= 0.25
                || best_peak_m >= 0.24 * sens
                || best_peak_db >= 1.15
                || best_rssi_drop >= 4.0
                || best_edge_crash)
            && (best_baseline_shift >= p.min_baseline_shift
                || (best_still_frames >= p.min_still_frames + 1
                    && best_peak_db >= 0.85
                    && (best_phase_shock >= 0.30 || best_edge_crash || best_rssi_drop >= 4.0)))
            && monitor_elapsed >= p.confirm_elapsed_ms;

        let single_confirmed_still = if online_nodes_total >= 3 {
            let physical_fall_proof = best_phase_shock >= 0.35
                || best_peak_m >= 0.30 * sens
                || best_peak_db >= 1.20
                || best_rssi_drop >= 4.5
                || (best_impact_comp >= 0.85 && best_baseline_shift >= 0.075 && best_peak_db >= 0.90);
            let posture_or_crash_shift = best_baseline_shift >= (p.min_baseline_shift - 0.002).max(0.015)
                || (best_still_frames >= p.min_still_frames + 2
                    && best_peak_db >= 0.90
                    && best_peak_m >= 0.22
                    && (best_phase_shock >= 0.30 || best_edge_crash || best_rssi_drop >= 4.0));
            multi_node_score >= (p.multi_fused_score_min + 0.08).min(0.95)
                && room_now_calm
                && server_contributors >= 1
                && best_peak_j >= (0.095 * (p.impact_thresh / 0.072)) * sens
                && best_peak_m >= (0.19 * (p.impact_motion_min / 0.175)) * sens
                && physical_fall_proof
                && best_post_quiet_ratio <= (p.max_post_quiet_ratio - 0.07).max(0.18)
                && best_post_still
                && best_still_frames >= p.min_still_frames + 1
                && posture_or_crash_shift
                && monitor_elapsed >= p.confirm_elapsed_ms + 100
        } else {
            multi_node_score >= (p.multi_fused_score_min + 0.04).min(0.95)
                && room_now_calm
                && best_post_still
                && best_still_frames >= p.min_still_frames.saturating_sub(1).max(3)
                && (best_baseline_shift >= p.min_baseline_shift
                    || (best_still_frames >= p.min_still_frames && best_baseline_shift >= 0.032))
                && monitor_elapsed >= p.confirm_elapsed_ms.saturating_sub(100)
        };

        if (multi_corroborated || single_confirmed_still)
            && (raw_presence || (!has_calibrated_room && !walked_recently))
        {
            self.status = "alert".into();
            self.phase = "confirmed_fall_candidate".into();
            let raw_conf = multi_node_score.clamp(0.5, 0.99);
            self.raw_confidence = raw_conf;
            self.confidence = (raw_conf * coverage_factor).clamp(0.25, 0.99);
            self.triggered_at_ms = Some(now_ms);
            self.recovery_active_ticks = 0;
            let degraded_suffix = if online_nodes_total < self.expected_nodes {
                format!(
                    " · Hệ thống đang chạy {}/{} node, độ chính xác thấp hơn",
                    online_nodes_total, self.expected_nodes
                )
            } else {
                String::new()
            };
            let summary = self.format_active_phase_summary();
            self.reason = if multi_corroborated {
                format!(
                    "{} node đồng thuận té ngã ({}){}",
                    corr_count.max(self.contributing_nodes.len()),
                    summary,
                    degraded_suffix
                )
            } else {
                format!(
                    "Phát hiện té ngã ({}){}",
                    summary,
                    degraded_suffix
                )
            };
        } else if multi_node_score >= 0.44
            && (corr_count >= 2 || online_nodes_total < 3 || best_peak_j >= 0.11 * sens)
        {
            self.status = "monitoring".into();
            self.phase = "post_fall_observation".into();
            let raw_conf = multi_node_score.clamp(0.0, 0.99);
            self.raw_confidence = raw_conf;
            self.confidence = (raw_conf * coverage_factor).clamp(0.0, 0.99);
            self.reason = format!(
                "Theo dõi pha bất động ({} node đồng thuận · chờ xác nhận sàn)",
                corr_count
            );
        } else {
            self.status = "normal".into();
            self.phase = "idle".into();
            let raw_conf = multi_node_score * 0.45;
            self.raw_confidence = raw_conf;
            self.confidence = (raw_conf * coverage_factor).clamp(0.0, 0.99);
            self.reason = if corr_count <= 1 && online_nodes_total >= 3 {
                "Đã lọc nhiễu 1 node đơn lẻ · không có đồng thuận té ngã".into()
            } else {
                "Chuyển động bình thường (không có pha bất động sau ngã)".into()
            };
        }

        self.snapshot()
    }

    fn format_active_phase_summary(&self) -> String {
        let mut parts: Vec<String> = Vec::with_capacity(4);
        if self.impact_component >= 0.15 {
            parts.push(format!("va chạm {:.0}%", self.impact_component * 100.0));
        }
        if self.phase_shock_component >= 0.15 {
            parts.push(format!("sốc pha {:.0}%", self.phase_shock_component * 100.0));
        }
        if self.stillness_component >= 0.15 {
            parts.push(format!("bất động {:.0}%", self.stillness_component * 100.0));
        }
        if self.posture_shift_component >= 0.15 {
            parts.push(format!(
                "đổi tư thế {:.0}%",
                self.posture_shift_component * 100.0
            ));
        }
        if parts.is_empty() {
            format!("độ tin cậy {:.0}%", self.confidence * 100.0)
        } else {
            parts.join(" · ")
        }
    }

    pub fn snapshot(&self) -> FallAssessment {
        FallAssessment {
            status: self.status.clone(),
            confidence: self.confidence,
            fused_score: self.fused_score,
            phase: self.phase.clone(),
            contributing_nodes: self.contributing_nodes.clone(),
            zone: self.zone.clone(),
            triggered_at_ms: self.triggered_at_ms,
            reason: self.reason.clone(),
            false_positives_logged: self.false_positives_logged,
            sensitivity_scale: self.params.sensitivity_scale,
            impact_component: self.impact_component,
            phase_shock_component: self.phase_shock_component,
            stillness_component: self.stillness_component,
            posture_shift_component: self.posture_shift_component,
            corroboration_nodes: self.corroboration_nodes,
            auto_recovered_count: self.auto_recovered_count,
            raw_confidence: self.raw_confidence,
            node_coverage_factor: self.node_coverage_factor,
            online_nodes: self.online_nodes,
            expected_nodes: self.expected_nodes,
            can_undo_false_positive: self.last_false_positive_backup.is_some(),
        }
    }
}

// ── Tracked Person & Snapshot Output ─────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackedPerson {
    pub id: u32,
    pub x_m: f64,
    pub y_m: f64,
    pub confidence: f64,
    pub uncertainty_m: f64,
    pub posture_state: String,
    pub zone: String,
    pub speed_mps: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedNodeBaseline {
    node_id: u8,
    noise_floor: Option<f64>,
    #[serde(default)]
    db_noise_floor: Option<f64>,
    #[serde(default)]
    noise_floor_by_len: HashMap<usize, f64>,
    #[serde(default)]
    db_floor_by_len: HashMap<usize, f64>,
    baselines_by_len: HashMap<usize, Vec<f64>>,
    #[serde(default)]
    clusters_by_len: HashMap<usize, Vec<Vec<f64>>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct PersistedCalibration {
    #[serde(default)]
    version: u32,
    completed_once: bool,
    nodes: HashMap<u8, PersistedNodeBaseline>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiNodeSnapshot {
    pub active_node_count: usize,
    pub nodes: Vec<NodeHealthSummary>,
    pub rti_grid: Vec<f64>,
    pub rti_size: [usize; 2],
    pub person_count: usize,
    pub person_count_confidence: f64,
    pub tracked_persons: Vec<TrackedPerson>,
    pub presence: bool,
    pub motion_level: String,
    pub confidence: f64,
    pub fall: FallAssessment,
    pub combined_vitals: VitalSigns,
    pub calibration: CalibrationStatus,
    pub room_config: RoomConfig,
    #[serde(default)]
    pub stage1: Stage1QualitySummary,
    #[serde(default)]
    pub stage2_sync: Stage2SyncSummary,
    #[serde(default)]
    pub stage3_ml: Stage3PredictionSummary,
    #[serde(default)]
    pub spatial_anchors: SpatialAnchorStatus,
}

// ── Multi-Node Analyzer ──────────────────────────────────────────────────────

pub struct MultiNodeAnalyzer {
    pub room_config: RoomConfig,
    nodes: HashMap<(String, u8), NodeRuntimeState>,
    fall_engine: FallEngine,
    calib_active: bool,
    calib_mode: String,
    calib_started_ms: u64,
    calib_duration_ms: u64,
    calib_completed_once: bool,
    persisted_baselines: HashMap<u8, PersistedNodeBaseline>,
    persist_calibration_to_disk: bool,
    spatial_anchors: HashMap<u8, SpatialAnchor>,
    anchor_capture: Option<(u8, u64, u64, u64, Vec<Vec<f64>>)>,
    smoothed_person_count: f64,
    stable_person_count: usize,
    count_candidate: usize,
    count_candidate_hits: u32,
    absent_streak: u32,
    tracked_smooth_pos: Option<(f64, f64)>,
    secondary_smooth_pos: Option<(f64, f64)>,
    prev_pos_ms: u64,
    tracked_speed_mps: f64,
    last_active_move_ms: u64,
    stable_posture: String,
    posture_candidate: String,
    posture_candidate_hits: u32,
    pos_history: VecDeque<(f64, f64)>,
    recent_trail: VecDeque<(u64, f64, f64)>,
    escape_streak: u32,
    #[allow(dead_code)]
    post_alert_active_ticks: u32,
    anchor_probs_ema: [f64; 3],
    anchor_escape_streak: u32,
    fall_tuned_source: String,
    fall_updated_at: String,
    last_fall_evaluation: Option<FallEvaluationSummary>,
    trace_fall_inputs: Option<Vec<FallTickInput>>,
}

impl MultiNodeAnalyzer {
    pub fn new(room_config: RoomConfig) -> Self {
        Self {
            room_config,
            nodes: HashMap::new(),
            fall_engine: FallEngine::new(),
            calib_active: false,
            calib_mode: "empty".into(),
            calib_started_ms: 0,
            calib_duration_ms: 15_000,
            calib_completed_once: false,
            persisted_baselines: HashMap::new(),
            persist_calibration_to_disk: false,
            spatial_anchors: HashMap::new(),
            anchor_capture: None,
            smoothed_person_count: 0.0,
            stable_person_count: 0,
            count_candidate: 0,
            count_candidate_hits: 0,
            absent_streak: 0,
            tracked_smooth_pos: None,
            secondary_smooth_pos: None,
            prev_pos_ms: 0,
            tracked_speed_mps: 0.0,
            last_active_move_ms: 0,
            stable_posture: String::new(),
            posture_candidate: String::new(),
            posture_candidate_hits: 0,
            pos_history: VecDeque::with_capacity(6),
            recent_trail: VecDeque::with_capacity(32),
            escape_streak: 0,
            post_alert_active_ticks: 0,
            anchor_probs_ema: [0.0; 3],
            anchor_escape_streak: 0,
            fall_tuned_source: "default".into(),
            fall_updated_at: String::new(),
            last_fall_evaluation: None,
            trace_fall_inputs: None,
        }
    }

    pub fn new_with_persistence(room_config: RoomConfig) -> Self {
        let mut s = Self::new(room_config);
        s.persist_calibration_to_disk = true;
        s.load_calibration_from_disk();
        s.load_anchors_from_disk();
        s.load_fall_params_from_disk();
        s
    }

    pub fn load_calibration_readonly(&mut self) {
        self.load_calibration_from_disk();
        self.load_anchors_from_disk();
    }

    pub fn enable_fall_input_trace(&mut self) {
        self.trace_fall_inputs = Some(Vec::new());
    }

    pub fn take_fall_input_trace(&mut self) -> Vec<FallTickInput> {
        self.trace_fall_inputs.take().unwrap_or_default()
    }

    pub fn fall_params_path() -> PathBuf {
        if Path::new("data").exists() {
            PathBuf::from("data/fall_params.json")
        } else if Path::new("../../data").exists() {
            PathBuf::from("../../data/fall_params.json")
        } else {
            PathBuf::from("data/fall_params.json")
        }
    }

    pub fn export_fall_params_file(&self) -> FallParamsFile {
        FallParamsFile {
            version: 1,
            updated_at: self.fall_updated_at.clone(),
            tuned_source: self.fall_tuned_source.clone(),
            tuned_baseline_scale: self.fall_engine.tuned_baseline_scale,
            false_positives_logged: self.fall_engine.false_positives_logged,
            auto_recovered_count: self.fall_engine.auto_recovered_count,
            params: self.fall_engine.params.clone(),
            evaluation: self.last_fall_evaluation.clone(),
        }
    }

    pub fn apply_fall_params_file(&mut self, file: &FallParamsFile) {
        let mut sanitized = file.params.sanitized();
        let baseline = if file.tuned_baseline_scale.is_finite() {
            file.tuned_baseline_scale.clamp(0.75, sanitized.max_sensitivity_scale.max(1.30))
        } else {
            sanitized.sensitivity_scale
        };
        sanitized.sensitivity_scale =
            sanitized.sensitivity_scale.clamp(0.75, sanitized.max_sensitivity_scale.max(1.30));
        self.fall_engine.params = sanitized;
        self.fall_engine.tuned_baseline_scale = baseline;
        self.fall_engine.false_positives_logged = file.false_positives_logged;
        self.fall_engine.auto_recovered_count = file.auto_recovered_count;
        if !file.tuned_source.is_empty() {
            self.fall_tuned_source = file.tuned_source.clone();
        }
        if !file.updated_at.is_empty() {
            self.fall_updated_at = file.updated_at.clone();
        }
        if file.evaluation.is_some() {
            self.last_fall_evaluation = file.evaluation.clone();
        }
    }

    pub fn set_fall_params(&mut self, params: FallTuningParams, tuned_baseline_scale: f64) {
        let p = params.sanitized();
        let b = if tuned_baseline_scale.is_finite() {
            tuned_baseline_scale.clamp(0.75, p.max_sensitivity_scale.max(1.30))
        } else {
            p.sensitivity_scale
        };
        self.fall_engine.params = p;
        self.fall_engine.tuned_baseline_scale = b;
    }

    pub fn load_fall_params_from_path(&mut self, path: &Path) -> bool {
        if let Ok(raw) = std::fs::read_to_string(path) {
            if let Ok(file) = serde_json::from_str::<FallParamsFile>(&raw) {
                self.apply_fall_params_file(&file);
                return true;
            }
        }
        false
    }

    pub fn save_fall_params_to_path(&self, path: &Path) -> Result<(), String> {
        let mut payload = self.export_fall_params_file();
        if payload.updated_at.is_empty() {
            payload.updated_at = chrono::Utc::now().to_rfc3339();
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("create dir failed: {e}"))?;
        }
        let json = serde_json::to_string_pretty(&payload)
            .map_err(|e| format!("serialize fall_params failed: {e}"))?;
        std::fs::write(path, json).map_err(|e| format!("write fall_params failed: {e}"))
    }

    fn load_fall_params_from_disk(&mut self) {
        let path = Self::fall_params_path();
        let _ = self.load_fall_params_from_path(&path);
    }

    fn save_fall_params_to_disk(&self) {
        if !self.persist_calibration_to_disk {
            return;
        }
        let path = Self::fall_params_path();
        let _ = self.save_fall_params_to_path(&path);
    }

    fn anchors_path() -> PathBuf {
        PathBuf::from("data/spatial_anchors.json")
    }

    fn load_anchors_from_disk(&mut self) {
        if let Ok(raw) = std::fs::read_to_string(Self::anchors_path()) {
            if let Ok(p) = serde_json::from_str::<PersistedAnchors>(&raw) {
                // Require v3 (RSSI-balanced 15-d signature) so older mismatched anchors never
                // pull calm seated users toward noisy links.
                if p.version >= 3 && !p.anchors.is_empty() {
                    let valid: HashMap<u8, SpatialAnchor> = p
                        .anchors
                        .into_iter()
                        .filter(|(_, a)| a.features.len() == 15)
                        .collect();
                    if !valid.is_empty() {
                        self.spatial_anchors = valid;
                    }
                }
            }
        }
    }

    fn save_anchors_to_disk(&self) {
        if !self.persist_calibration_to_disk {
            return;
        }
        let payload = PersistedAnchors {
            version: 3,
            anchors: self.spatial_anchors.clone(),
        };
        let path = Self::anchors_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(&payload) {
            let _ = std::fs::write(path, json);
        }
    }

    pub fn start_anchor_capture(
        &mut self,
        node_id: u8,
        warmup_secs: u64,
        duration_secs: u64,
        now_ms: u64,
    ) {
        // Keep anchors strictly within the same 10-minute session so baseline/AP drift never mixes sets.
        self.spatial_anchors
            .retain(|_, a| now_ms.saturating_sub(a.updated_at_ms) <= 600_000 || a.updated_at_ms > now_ms);
        self.anchor_probs_ema = [0.0; 3];
        self.anchor_escape_streak = 0;
        let warm_ms = warmup_secs.min(15) * 1000;
        let dur_ms = duration_secs.clamp(2, 30) * 1000;
        self.anchor_capture = Some((node_id, now_ms, warm_ms, dur_ms, Vec::new()));
    }

    pub fn clear_spatial_anchors(&mut self) {
        self.spatial_anchors.clear();
        self.anchor_capture = None;
        self.anchor_probs_ema = [0.0; 3];
        self.anchor_escape_streak = 0;
        if self.persist_calibration_to_disk {
            let _ = std::fs::remove_file(Self::anchors_path());
        }
    }

    pub fn anchor_status(&self, now_ms: u64) -> SpatialAnchorStatus {
        let mut ids: Vec<u8> = self.spatial_anchors.keys().copied().collect();
        ids.sort_unstable();
        let active = ids.len() >= 2;
        if let Some((nid, started_ms, warm_ms, dur_ms, ref buf)) = self.anchor_capture {
            let elapsed = now_ms.saturating_sub(started_ms);
            let in_warmup = elapsed < warm_ms;
            let rem_ms = if in_warmup {
                warm_ms.saturating_sub(elapsed)
            } else {
                (warm_ms + dur_ms).saturating_sub(elapsed)
            };
            SpatialAnchorStatus {
                anchored_node_ids: ids,
                active,
                capturing: true,
                target_node_id: Some(nid),
                in_warmup,
                remaining_secs: (rem_ms as f64 / 1000.0 * 10.0).round() / 10.0,
                samples_collected: buf.len(),
            }
        } else {
            SpatialAnchorStatus {
                anchored_node_ids: ids,
                active,
                capturing: false,
                target_node_id: None,
                in_warmup: false,
                remaining_secs: 0.0,
                samples_collected: 0,
            }
        }
    }

    fn extract_spatial_signature(active_nodes: &[&NodeHealthSummary]) -> Vec<f64> {
        // 15-d v3 drift-resistant signature: relative motion/dB/soft-edge shares + motion magnitude +
        // relative RSSI attenuation across the 3 vertices (no raw static_shift or binary edge explosion).
        let sum_mot: f64 = active_nodes
            .iter()
            .filter(|n| (1..=3).contains(&n.node_id))
            .map(|n| n.motion_score.max(0.0))
            .sum::<f64>()
            .max(1e-6);
        let sum_edge: f64 = active_nodes
            .iter()
            .filter(|n| (1..=3).contains(&n.node_id))
            .map(|n| (n.edge_motion_energy.max(0.0) as f64).min(6.0))
            .sum::<f64>();
        let sum_db: f64 = active_nodes
            .iter()
            .filter(|n| (1..=3).contains(&n.node_id))
            .map(|n| n.db_motion_energy.max(0.0).min(2.5))
            .sum::<f64>();
        let rssi_vals: Vec<f64> = active_nodes
            .iter()
            .filter(|n| (1..=3).contains(&n.node_id) && n.rssi_dbm < 0.0)
            .map(|n| n.rssi_dbm)
            .collect();
        let mean_rssi = if rssi_vals.is_empty() {
            -40.0
        } else {
            rssi_vals.iter().sum::<f64>() / rssi_vals.len() as f64
        };

        let mut sig = Vec::with_capacity(15);
        for nid in [1u8, 2, 3] {
            if let Some(n) = active_nodes.iter().find(|n| n.node_id == nid) {
                let mot_share = (n.motion_score.max(0.0) / sum_mot) * 2.0;
                let edge_share = if sum_edge > 0.40 {
                    (((n.edge_motion_energy.max(0.0) as f64).min(6.0)) / sum_edge) * 0.90
                } else {
                    0.0
                };
                let db_share = if sum_db > 0.03 {
                    ((n.db_motion_energy.max(0.0).min(2.5)) / sum_db) * 1.15
                } else {
                    0.0
                };
                let mot_mag = (n.motion_score.max(0.0) * 7.5).clamp(0.0, 2.5);
                let rssi_rel = if n.rssi_dbm < 0.0 {
                    ((n.rssi_dbm - mean_rssi) / 10.0).clamp(-1.5, 1.5)
                } else {
                    0.0
                };
                sig.push(mot_share);
                sig.push(edge_share);
                sig.push(db_share);
                sig.push(mot_mag);
                sig.push(rssi_rel);
            } else {
                sig.extend_from_slice(&[0.0, 0.0, 0.0, 0.0, 0.0]);
            }
        }
        sig
    }

    fn predict_spatial_anchor_smoothed(&mut self, active_nodes: &[&NodeHealthSummary]) -> Option<(f64, f64, f64)> {
        if self.spatial_anchors.len() < 2 {
            return None;
        }
        let sig = Self::extract_spatial_signature(active_nodes);
        // Feature importance weights per node: prioritize motion/dB shares, downweight daily RSSI drift.
        const FEAT_W: [f64; 5] = [1.25, 0.70, 1.25, 0.85, 0.40];
        let mut weights = Vec::with_capacity(self.spatial_anchors.len());
        let mut min_d2 = f64::INFINITY;
        for (&nid, anchor) in &self.spatial_anchors {
            if anchor.features.len() != sig.len() {
                continue;
            }
            let d2: f64 = sig
                .iter()
                .zip(anchor.features.iter())
                .enumerate()
                .map(|(idx, (a, b))| FEAT_W[idx % 5] * (a - b).powi(2))
                .sum::<f64>()
                / sig.len() as f64;
            min_d2 = min_d2.min(d2);
            weights.push((nid, d2));
        }
        if weights.len() < 2 {
            return None;
        }
        let temp = 0.008_f64;
        let mut sum_p = 0.0_f64;
        let mut probs = [0.0_f64; 3];
        for (nid, d2) in weights {
            if (1..=3).contains(&nid) {
                let p = (-(d2 - min_d2) / temp).exp();
                probs[(nid - 1) as usize] = p;
                sum_p += p;
            }
        }
        if sum_p <= 1e-9 {
            return None;
        }
        for p in &mut probs {
            *p /= sum_p;
        }
        let ema_sum: f64 = self.anchor_probs_ema.iter().sum();
        if ema_sum <= 1e-6 {
            self.anchor_probs_ema = probs;
        } else {
            for i in 0..3 {
                self.anchor_probs_ema[i] = self.anchor_probs_ema[i] * 0.62 + probs[i] * 0.38;
            }
        }
        let norm_ema: f64 = self.anchor_probs_ema.iter().sum::<f64>().max(1e-9);
        let mut ax = 0.0;
        let mut ay = 0.0;
        let mut max_p = 0.0_f64;
        let mut win_nid = 0u8;
        for nid in 1..=3u8 {
            let p = self.anchor_probs_ema[(nid - 1) as usize] / norm_ema;
            if self.spatial_anchors.contains_key(&nid) {
                if p > max_p {
                    max_p = p;
                    win_nid = nid;
                }
                let coords = self.room_config.node_coords(nid);
                ax += p * coords[0];
                ay += p * coords[1];
            }
        }
        // Require both winner sharpness AND genuine absolute similarity; prevent weak-RSSI multipath bursts
        // (>10 dB weaker than strongest room link without strong local energy) or uncorroborated deep fades
        // (>16 dB weaker than best RSSI) from hijacking strong-link anchors when the strongest vertex is seated calmly.
        let best_rssi = active_nodes
            .iter()
            .map(|n| n.rssi_dbm)
            .filter(|&r| r < 0.0)
            .fold(f64::NEG_INFINITY, f64::max);
        let weak_winner_unverified = best_rssi.is_finite()
            && active_nodes
                .iter()
                .find(|n| n.node_id == win_nid && n.rssi_dbm < 0.0)
                .map_or(false, |wn| {
                    (best_rssi - wn.rssi_dbm) > 5.0
                        && (wn.motion_score < 0.14 || wn.db_motion_energy < 0.35)
                });
        let poor_fit = min_d2 > 0.22;
        let total_mot = active_nodes
            .iter()
            .map(|n| n.motion_score.max(0.0))
            .sum::<f64>()
            .max(1e-6);
        let total_db = active_nodes
            .iter()
            .map(|n| n.db_motion_energy.max(0.0))
            .sum::<f64>();
        let deep_fade_mot: f64 = active_nodes
            .iter()
            .filter(|n| is_uncorroborated_deep_fade(n, best_rssi, active_nodes))
            .map(|n| n.motion_score.max(0.0))
            .sum();
        let deep_fade_db: f64 = active_nodes
            .iter()
            .filter(|n| is_uncorroborated_deep_fade(n, best_rssi, active_nodes))
            .map(|n| n.db_motion_energy.max(0.0))
            .sum();
        let best_node_calm_seated = best_rssi.is_finite()
            && active_nodes.iter().any(|n| {
                n.node_id != win_nid
                    && n.rssi_dbm < 0.0
                    && (best_rssi - n.rssi_dbm) <= 2.5
                    && n.static_shift >= 0.08
                    && n.motion_score < 0.055
                    && n.db_motion_energy < 0.15
            });
        let winner_quiet = active_nodes
            .iter()
            .find(|n| n.node_id == win_nid)
            .map_or(false, |wn| wn.motion_score < 0.105 && wn.db_motion_energy < 0.10);
        let hijacked_by_deep_fade = best_node_calm_seated
            && winner_quiet
            && ((deep_fade_mot / total_mot) >= 0.45
                || (total_db > 0.15 && (deep_fade_db / total_db) >= 0.55));
        let mut fit_quality = (-min_d2 / 0.14).exp().clamp(0.0, 1.0);
        if weak_winner_unverified || hijacked_by_deep_fade || poor_fit {
            fit_quality *= 0.25;
        }
        Some((ax, ay, max_p * fit_quality))
    }

    fn calibration_path() -> PathBuf {
        PathBuf::from("data/calibration.json")
    }

    fn load_calibration_from_disk(&mut self) {
        let path = Self::calibration_path();
        if let Ok(raw) = std::fs::read_to_string(&path) {
            if let Ok(cal) = serde_json::from_str::<PersistedCalibration>(&raw) {
                // Ignore legacy v1 calibration files that stored unclustered single-AP baselines.
                if cal.version >= 2 && !cal.nodes.is_empty() {
                    self.persisted_baselines = cal.nodes;
                    self.calib_completed_once = cal.completed_once;
                }
            }
        }
    }

    fn save_calibration_to_disk(&self) {
        if !self.persist_calibration_to_disk {
            return;
        }
        let payload = PersistedCalibration {
            version: 3,
            completed_once: self.calib_completed_once,
            nodes: self.persisted_baselines.clone(),
        };
        let path = Self::calibration_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(&payload) {
            let _ = std::fs::write(path, json);
        }
    }

    fn apply_persisted_baseline(
        persisted: &HashMap<u8, PersistedNodeBaseline>,
        node: &mut NodeRuntimeState,
    ) {
        if node.baseline_by_len.is_empty() {
            if let Some(saved) = persisted.get(&node.node_id) {
                node.baseline_by_len = saved.baselines_by_len.clone();
                node.baseline_clusters_by_len = saved.clusters_by_len.clone();
                node.noise_floor_by_len = saved.noise_floor_by_len.clone();
                node.db_floor_by_len = saved.db_floor_by_len.clone();
                if node.calibrated_noise_floor.is_none() {
                    node.calibrated_noise_floor = saved.noise_floor.map(|f| f.min(0.042));
                }
                if node.calibrated_db_floor.is_none() {
                    node.calibrated_db_floor = saved.db_noise_floor.map(|f| f.min(0.26));
                }
                if node.baseline_amp.is_none() {
                    node.baseline_amp = node
                        .baseline_by_len
                        .get(&192)
                        .or_else(|| node.baseline_by_len.values().next())
                        .cloned();
                }
            }
        }
    }

    pub fn set_room_config(&mut self, cfg: RoomConfig) {
        self.room_config = cfg;
    }

    pub fn start_calibration(&mut self, mode: String, duration_secs: u64, now_ms: u64) {
        self.calib_active = true;
        self.calib_mode = mode;
        self.calib_started_ms = now_ms;
        self.calib_duration_ms = duration_secs.clamp(3, 60) * 1000;
        self.fall_engine.reset_sensitivity();
        self.fall_updated_at = chrono::Utc::now().to_rfc3339();
        self.save_fall_params_to_disk();
        for node in self.nodes.values_mut() {
            node.start_calibration();
        }
    }

    pub fn ack_fall(&mut self, now_ms: u64) {
        self.fall_engine.acknowledge(now_ms);
    }

    pub fn report_fall_false_positive(&mut self, now_ms: u64) {
        self.fall_engine.report_false_positive(now_ms);
        self.fall_updated_at = chrono::Utc::now().to_rfc3339();
        self.save_fall_params_to_disk();
    }

    pub fn undo_fall_false_positive(&mut self) -> bool {
        let undone = self.fall_engine.undo_last_false_positive();
        if undone {
            self.fall_updated_at = chrono::Utc::now().to_rfc3339();
            self.save_fall_params_to_disk();
        }
        undone
    }

    pub fn reset_fall(&mut self, now_ms: u64) {
        self.fall_engine.reset_all(now_ms);
        self.fall_updated_at = chrono::Utc::now().to_rfc3339();
        self.save_fall_params_to_disk();
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn ingest_csi_frame(
        &mut self,
        ip: String,
        source_addr: String,
        node_id: u8,
        rssi: i8,
        noise_floor: i8,
        amplitudes: &[f64],
        phases: &[f64],
        now_ms: u64,
    ) {
        self.ingest_csi_frame_with_seq(
            ip,
            source_addr,
            node_id,
            rssi,
            noise_floor,
            amplitudes,
            phases,
            None,
            now_ms,
        );
    }

    pub fn ingest_csi_frame_with_seq(
        &mut self,
        ip: String,
        source_addr: String,
        node_id: u8,
        rssi: i8,
        noise_floor: i8,
        amplitudes: &[f64],
        phases: &[f64],
        sequence: Option<u32>,
        now_ms: u64,
    ) {
        self.maybe_complete_calibration(now_ms);
        let key = (ip.clone(), node_id);
        let persisted = &self.persisted_baselines;
        let node = self.nodes.entry(key).or_insert_with(|| {
            let mut n = NodeRuntimeState::new(ip, node_id, source_addr.clone(), now_ms);
            Self::apply_persisted_baseline(persisted, &mut n);
            n
        });
        // Skip first 5 seconds of a >=10s room calibration so the user can walk out cleanly
        // without polluting the empty-room baseline with footsteps at Node 1.
        let calib_learning = self.calib_active
            && (self.calib_duration_ms < 10_000
                || now_ms.saturating_sub(self.calib_started_ms) >= 5_000);
        node.update_csi(
            source_addr,
            rssi,
            noise_floor,
            amplitudes,
            phases,
            sequence,
            now_ms,
            calib_learning,
        );
        self.prune_stale(now_ms);
    }

    fn build_stage1_summary(node_summaries: &[NodeHealthSummary]) -> Stage1QualitySummary {
        let mut online_ids: Vec<u8> = node_summaries
            .iter()
            .filter(|n| n.online)
            .map(|n| n.node_id)
            .collect();
        online_ids.sort_unstable();
        online_ids.dedup();
        let all_three = [1u8, 2, 3].iter().all(|id| online_ids.contains(id));
        let active: Vec<&NodeHealthSummary> =
            node_summaries.iter().filter(|n| n.online).collect();
        let total_hz: f64 = active.iter().map(|n| n.packet_rate_hz).sum();
        let mean_loss = if active.is_empty() {
            0.0
        } else {
            active.iter().map(|n| n.packet_loss_pct).sum::<f64>() / active.len() as f64
        };
        let max_loss = active
            .iter()
            .map(|n| n.packet_loss_pct)
            .fold(0.0_f64, f64::max);
        let total_lost: u64 = node_summaries.iter().map(|n| n.packets_lost_total).sum();
        let max_jit = active
            .iter()
            .map(|n| n.inter_arrival_jitter_ms)
            .fold(0.0_f64, f64::max);
        let stable_session = all_three
            && active.iter().all(|n| n.packet_rate_hz >= 8.0)
            && max_loss <= 15.0;
        Stage1QualitySummary {
            expected_nodes: 3,
            online_node_ids: online_ids,
            all_three_nodes_online: all_three,
            total_packet_rate_hz: (total_hz * 10.0).round() / 10.0,
            mean_packet_loss_pct: (mean_loss * 10.0).round() / 10.0,
            max_packet_loss_pct: (max_loss * 10.0).round() / 10.0,
            total_packets_lost: total_lost,
            max_jitter_ms: (max_jit * 10.0).round() / 10.0,
            stable_session,
        }
    }

    fn fit_64(src: &[f64]) -> Vec<f64> {
        let mut out = vec![0.0_f64; SYNC_SUBCARRIERS];
        for (i, &v) in src.iter().take(SYNC_SUBCARRIERS).enumerate() {
            out[i] = if v.is_finite() {
                (v * 1000.0).round() / 1000.0
            } else {
                0.0
            };
        }
        out
    }

    fn nearest_sample_for_node(&self, node_id: u8, target_ts: u64) -> Option<&DenoisedSample> {
        self.nodes
            .values()
            .filter(|n| n.node_id == node_id)
            .flat_map(|n| n.denoised_history.iter())
            .filter_map(|s| {
                let dt = s.ts_ms.abs_diff(target_ts);
                (dt <= SYNC_TOLERANCE_MS).then_some((dt, s))
            })
            .min_by_key(|&(dt, s)| (dt, std::cmp::Reverse(s.ts_ms)))
            .map(|(_, s)| s)
    }

    fn align_synced_grid(
        &self,
        now_ms: u64,
        include_full_tensor: bool,
    ) -> (Stage2SyncSummary, Vec<u64>, Vec<Vec<Vec<f64>>>) {
        let node_ids = [1u8, 2, 3];
        let anchor_ms = self
            .nodes
            .values()
            .filter(|n| now_ms.saturating_sub(n.last_seen_ms) <= NODE_ACTIVE_WINDOW_MS)
            .map(|n| n.last_seen_ms)
            .max()
            .unwrap_or(now_ms);
        let grid_end = anchor_ms - (anchor_ms % SYNC_GRID_DT_MS);
        let mut timestamps_ms = Vec::with_capacity(SYNC_TENSOR_STEPS);
        let mut tensor_norm = if include_full_tensor {
            Vec::with_capacity(SYNC_TENSOR_STEPS)
        } else {
            Vec::new()
        };
        let mut complete_steps = 0usize;
        let mut latest_skew_ms = 0u64;
        let mut node_ts_ms = [0u64; 3];
        let mut latest_amp = vec![vec![0.0_f64; SYNC_SUBCARRIERS]; 3];
        let mut latest_norm = vec![vec![0.0_f64; SYNC_SUBCARRIERS]; 3];

        for step in 0..SYNC_TENSOR_STEPS {
            let offset = (SYNC_TENSOR_STEPS - 1 - step) as u64 * SYNC_GRID_DT_MS;
            let t_ms = grid_end.saturating_sub(offset);
            if include_full_tensor {
                timestamps_ms.push(t_ms);
            }

            let mut step_norm = if include_full_tensor {
                Vec::with_capacity(3)
            } else {
                Vec::new()
            };
            let mut matched_ts = Vec::with_capacity(3);
            for (ni, &nid) in node_ids.iter().enumerate() {
                if let Some(sample) = self.nearest_sample_for_node(nid, t_ms) {
                    matched_ts.push(sample.ts_ms);
                    let nvec = Self::fit_64(&sample.norm);
                    if step + 1 == SYNC_TENSOR_STEPS {
                        node_ts_ms[ni] = sample.ts_ms;
                        latest_amp[ni] = Self::fit_64(&sample.amp);
                        latest_norm[ni] = nvec.clone();
                    }
                    if include_full_tensor {
                        step_norm.push(nvec);
                    }
                } else if include_full_tensor {
                    step_norm.push(vec![0.0_f64; SYNC_SUBCARRIERS]);
                }
            }
            if matched_ts.len() == 3 {
                complete_steps += 1;
                let min_t = *matched_ts.iter().min().unwrap_or(&t_ms);
                let max_t = *matched_ts.iter().max().unwrap_or(&t_ms);
                latest_skew_ms = max_t.saturating_sub(min_t);
            }
            if include_full_tensor {
                tensor_norm.push(step_norm);
            }
        }

        // Fallback to latest per-node denoised frame when a node just missed the terminal grid slot.
        for (ni, &nid) in node_ids.iter().enumerate() {
            if latest_amp[ni].iter().all(|&v| v == 0.0) {
                if let Some(n) = self
                    .nodes
                    .values()
                    .filter(|rn| rn.node_id == nid)
                    .max_by_key(|rn| rn.last_seen_ms)
                {
                    if node_ts_ms[ni] == 0 {
                        node_ts_ms[ni] = n.last_seen_ms;
                    }
                    if !n.latest_denoised_amp.is_empty() {
                        latest_amp[ni] = Self::fit_64(&n.latest_denoised_amp);
                    }
                    if !n.latest_denoised_norm.is_empty() {
                        latest_norm[ni] = Self::fit_64(&n.latest_denoised_norm);
                    }
                }
            }
        }

        let synced_ratio = (complete_steps as f64 / SYNC_TENSOR_STEPS as f64) * 100.0;
        let summary = Stage2SyncSummary {
            node_ids,
            shape: [SYNC_TENSOR_STEPS, 3, SYNC_SUBCARRIERS],
            dt_ms: SYNC_GRID_DT_MS,
            sync_tolerance_ms: SYNC_TOLERANCE_MS,
            max_sync_skew_ms: latest_skew_ms,
            complete_steps,
            synced_ratio_pct: (synced_ratio * 10.0).round() / 10.0,
            node_timestamps_ms: node_ts_ms,
            preprocessing: "agc_guard+hampel5+ema0.35+per_node_zscore".to_string(),
            latest_denoised_amp: latest_amp,
            latest_denoised_norm: latest_norm,
        };
        (summary, timestamps_ms, tensor_norm)
    }

    /// Build a timestamp-synchronized, denoised, per-node Z-score normalized
    /// CSI tensor `[T=20, nodes=3, subcarriers=64]` aligned on a uniform 10 Hz (100 ms) grid.
    pub fn compute_synced_tensor(&self, now_ms: u64) -> SyncedCsiTensor {
        let mut node_summaries: Vec<NodeHealthSummary> = self
            .nodes
            .values()
            .map(|n| {
                let age_ms = now_ms.saturating_sub(n.last_seen_ms);
                NodeHealthSummary {
                    node_id: n.node_id,
                    source_addr: n.source_addr.clone(),
                    position: self.room_config.node_coords(n.node_id),
                    rssi_dbm: n.rssi_dbm,
                    noise_floor_dbm: n.noise_floor_dbm,
                    snr_db: n.snr_db,
                    packet_rate_hz: (n.packet_rate_hz * 10.0).round() / 10.0,
                    frames_received: n.frames_received,
                    last_seen_ms: n.last_seen_ms,
                    age_ms,
                    online: age_ms <= NODE_ACTIVE_WINDOW_MS,
                    motion_score: n.smoothed_motion,
                    static_shift: n.static_shift,
                    activity_score: n.activity_score,
                    subcarrier_count: n.frame_history.back().map(|v| v.len()).unwrap_or(0),
                    amplitude: Vec::new(),
                    edge_fall_flag: false,
                    edge_motion_energy: 0.0,
                    db_motion_energy: n.db_motion_energy,
                    last_sequence: n.last_seq.unwrap_or(0),
                    packets_lost_total: n.packets_lost_total,
                    packet_loss_pct: n.packet_loss_pct,
                    inter_arrival_jitter_ms: (n.inter_arrival_jitter_ms * 10.0).round() / 10.0,
                }
            })
            .collect();
        node_summaries.sort_by_key(|n| n.node_id);
        let stage1 = Self::build_stage1_summary(&node_summaries);
        let (summary, timestamps_ms, tensor_norm) = self.align_synced_grid(now_ms, true);

        SyncedCsiTensor {
            node_ids: summary.node_ids,
            shape: summary.shape,
            dt_ms: summary.dt_ms,
            sync_tolerance_ms: summary.sync_tolerance_ms,
            timestamps_ms,
            max_sync_skew_ms: summary.max_sync_skew_ms,
            complete_steps: summary.complete_steps,
            synced_ratio_pct: summary.synced_ratio_pct,
            preprocessing: summary.preprocessing,
            tensor_norm,
            latest_denoised_amp: summary.latest_denoised_amp,
            stage1,
        }
    }

    pub fn ingest_edge_vitals(&mut self, ip: String, source_addr: String, ev: EdgeVitalsInfo) {
        let now_ms = ev.received_at_ms;
        let key = (ip.clone(), ev.node_id);
        let persisted = &self.persisted_baselines;
        let node = self.nodes.entry(key).or_insert_with(|| {
            let mut n = NodeRuntimeState::new(ip, ev.node_id, source_addr.clone(), now_ms);
            Self::apply_persisted_baseline(persisted, &mut n);
            n
        });
        node.source_addr = source_addr;
        node.last_seen_ms = now_ms;
        if ev.rssi < 0 {
            node.rssi_dbm = ev.rssi as f64;
        }
        let inst_e = (ev.motion_energy as f64).clamp(0.0, 40.0);
        node.smoothed_edge_energy = if node.smoothed_edge_energy <= 1e-6 {
            inst_e
        } else {
            node.smoothed_edge_energy * 0.72 + inst_e * 0.28
        };
        // Learn each ESP32's resting edge_motion_energy floor during calibration or CSI stillness
        // so one noisy board (e.g., resting at 16+) cannot permanently pull localization toward itself.
        if self.calib_active || (node.smoothed_motion < 0.050 && node.db_motion_energy < 0.24) {
            if node.edge_floor_samples == 0 {
                node.edge_floor_ema = inst_e.min(18.0);
            } else {
                let r = if self.calib_active { 0.25 } else { 0.14 };
                node.edge_floor_ema = (node.edge_floor_ema * (1.0 - r) + inst_e * r).clamp(0.0, 20.0);
            }
            node.edge_floor_samples = node.edge_floor_samples.saturating_add(1);
        } else if node.edge_floor_samples > 0 && inst_e < node.edge_floor_ema {
            node.edge_floor_ema = node.edge_floor_ema * 0.90 + inst_e * 0.10;
        }
        node.edge_vitals = Some(ev);
    }

    fn maybe_complete_calibration(&mut self, now_ms: u64) {
        if self.calib_active && now_ms.saturating_sub(self.calib_started_ms) >= self.calib_duration_ms {
            let mut any_node = false;
            for node in self.nodes.values_mut() {
                node.finish_calibration();
                if !node.baseline_by_len.is_empty() || !node.baseline_clusters_by_len.is_empty() {
                    any_node = true;
                    self.persisted_baselines.insert(
                        node.node_id,
                        PersistedNodeBaseline {
                            node_id: node.node_id,
                            noise_floor: node.calibrated_noise_floor,
                            db_noise_floor: node.calibrated_db_floor,
                            noise_floor_by_len: node.noise_floor_by_len.clone(),
                            db_floor_by_len: node.db_floor_by_len.clone(),
                            baselines_by_len: node.baseline_by_len.clone(),
                            clusters_by_len: node.baseline_clusters_by_len.clone(),
                        },
                    );
                }
            }
            self.calib_active = false;
            self.calib_completed_once = any_node;
            if any_node {
                self.save_calibration_to_disk();
            }
        }
    }

    fn prune_stale(&mut self, now_ms: u64) {
        self.nodes
            .retain(|_, n| now_ms.saturating_sub(n.last_seen_ms) <= NODE_STALE_PRUNE_MS);
    }

    pub fn compute_snapshot(&mut self, now_ms: u64) -> MultiNodeSnapshot {
        self.maybe_complete_calibration(now_ms);

        let room_max_motion_pre = self
            .nodes
            .values()
            .filter(|n| now_ms.saturating_sub(n.last_seen_ms) <= NODE_ACTIVE_WINDOW_MS)
            .map(|n| n.smoothed_motion)
            .fold(0.0_f64, f64::max);

        for n in self.nodes.values_mut() {
            if now_ms.saturating_sub(n.last_seen_ms) > NODE_ACTIVE_WINDOW_MS {
                n.calm_seated_ticks = 0;
                n.prev_static_shift = n.static_shift;
                continue;
            }
            if n.smoothed_motion >= 0.058
                || n.short_motion >= 0.068
                || n.db_motion_energy >= 0.25
            {
                n.last_walk_motion_ms = now_ms;
                n.calm_seated_ticks = 0;
            } else {
                let shift_delta = (n.static_shift - n.prev_static_shift).abs();
                let valid_low_shift_sit = n.static_shift >= 0.020 && n.smoothed_motion >= 0.015;
                let valid_high_shift_sit = n.static_shift >= 0.034
                    && (n.smoothed_motion >= 0.004 || n.db_motion_energy >= 0.006);
                let in_seated_band = (valid_low_shift_sit || valid_high_shift_sit)
                    && (n.static_shift <= 0.135 || n.db_motion_energy >= 0.05)
                    && n.smoothed_motion < 0.058
                    && shift_delta < 0.020;
                let not_post_walk = n.last_walk_motion_ms == 0
                    || now_ms.saturating_sub(n.last_walk_motion_ms) >= 3_600;
                // Only initiate a calm-seated lock when room motion isn't already dominated by a loud transient;
                // once locked (>= 6), preserve it even if another occupant walks across distant nodes.
                let can_build = n.calm_seated_ticks >= 6 || room_max_motion_pre < 0.12;
                if in_seated_band && shift_delta < 0.012 && not_post_walk && can_build {
                    n.calm_seated_ticks = n.calm_seated_ticks.saturating_add(1);
                } else if !in_seated_band || !not_post_walk {
                    n.calm_seated_ticks = 0;
                }
            }
            n.prev_static_shift = n.static_shift;
        }

        let mut node_summaries: Vec<NodeHealthSummary> = self
            .nodes
            .values()
            .map(|n| {
                let age_ms = now_ms.saturating_sub(n.last_seen_ms);
                let online = age_ms <= NODE_ACTIVE_WINDOW_MS;
                let (edge_fall_flag, edge_motion_energy) = n
                    .edge_vitals
                    .as_ref()
                    .filter(|ev| now_ms.saturating_sub(ev.received_at_ms) <= 3_500)
                    .map(|ev| {
                        let excess = if n.edge_floor_samples >= 3 {
                            (n.smoothed_edge_energy - n.edge_floor_ema).max(0.0)
                        } else {
                            n.smoothed_edge_energy
                        };
                        (ev.fall_detected, excess as f32)
                    })
                    .unwrap_or((false, 0.0));
                NodeHealthSummary {
                    node_id: n.node_id,
                    source_addr: n.source_addr.clone(),
                    position: self.room_config.node_coords(n.node_id),
                    rssi_dbm: n.rssi_dbm,
                    noise_floor_dbm: n.noise_floor_dbm,
                    snr_db: n.snr_db,
                    packet_rate_hz: (n.packet_rate_hz * 10.0).round() / 10.0,
                    frames_received: n.frames_received,
                    last_seen_ms: n.last_seen_ms,
                    age_ms,
                    online,
                    motion_score: n.smoothed_motion,
                    static_shift: n.static_shift,
                    activity_score: n.activity_score,
                    subcarrier_count: n.frame_history.back().map(|v| v.len()).unwrap_or(0),
                    amplitude: if !n.latest_denoised_amp.is_empty() {
                        Self::fit_64(&n.latest_denoised_amp)
                    } else {
                        n.frame_history
                            .back()
                            .map(|v| Self::fit_64(v))
                            .unwrap_or_default()
                    },
                    edge_fall_flag,
                    edge_motion_energy,
                    db_motion_energy: n.db_motion_energy,
                    last_sequence: n.last_seq.unwrap_or(0),
                    packets_lost_total: n.packets_lost_total,
                    packet_loss_pct: n.packet_loss_pct,
                    inter_arrival_jitter_ms: (n.inter_arrival_jitter_ms * 10.0).round() / 10.0,
                }
            })
            .collect();

        node_summaries.sort_by_key(|n| (n.node_id, n.source_addr.clone()));
        let active_nodes: Vec<&NodeHealthSummary> =
            node_summaries.iter().filter(|n| n.online).collect();
        let active_node_count = active_nodes.len();

        // Build 2D Radio Tomographic / perturbation heatmap over the room.
        let rti_grid: Vec<f64> = build_rti_grid(&self.room_config, &active_nodes)
            .into_iter()
            .map(|v| (v * 1000.0).round() / 1000.0)
            .collect();

        let nodes_calibrated = self
            .nodes
            .values()
            .filter(|n| n.baseline_amp.is_some())
            .count();

        // Compute aggregate presence & motion level from isolated per-node states.
        let max_activity = active_nodes
            .iter()
            .map(|n| n.activity_score)
            .fold(0.0_f64, f64::max);
        let max_motion = active_nodes
            .iter()
            .map(|n| n.motion_score)
            .fold(0.0_f64, f64::max);
        let max_static_shift = active_nodes
            .iter()
            .map(|n| n.static_shift)
            .fold(0.0_f64, f64::max);
        let perturbed_nodes = active_nodes
            .iter()
            .filter(|n| n.static_shift >= 0.085 || n.motion_score >= 0.025 || n.activity_score >= 0.085)
            .count();

        // Edge vitals fallback for presence (strictly gated against empty-room unclustered noise).
        let (edge_presence_votes, max_edge_pres_score) = active_nodes.iter().fold(
            (0usize, 0.0_f32),
            |(cnt, best), n| {
                if let Some(ev) = self
                    .nodes
                    .values()
                    .find(|rn| rn.node_id == n.node_id && rn.source_addr == n.source_addr)
                    .and_then(|rn| rn.edge_vitals.as_ref())
                    .filter(|ev| now_ms.saturating_sub(ev.received_at_ms) <= 4_000 && ev.presence)
                {
                    (cnt + 1, best.max(ev.presence_score))
                } else {
                    (cnt, best)
                }
            },
        );

        let avg_motion = if active_node_count > 0 {
            active_nodes.iter().map(|n| n.motion_score).sum::<f64>() / active_node_count as f64
        } else {
            0.0
        };
        let max_db_energy = active_nodes
            .iter()
            .map(|n| n.db_motion_energy)
            .fold(0.0_f64, f64::max);
        // Active-Zone focus (3 ESP32 triangle): reject faint outside-room echoes (0.01-0.02);
        // require either >= 2 nodes seeing clear in-zone perturbation or strong direct activity near 1 node.
        let zone_nodes_perturbed = active_nodes
            .iter()
            .filter(|n| {
                n.motion_score >= 0.016
                    || n.db_motion_energy >= 0.12
                    || (n.static_shift >= 0.042
                        && (n.motion_score >= 0.005 || n.db_motion_energy >= 0.03 || n.activity_score >= 0.048))
            })
            .count();

        let any_breathing_body = self.nodes.values().any(|rn| {
            now_ms.saturating_sub(rn.last_seen_ms) <= NODE_ACTIVE_WINDOW_MS
                && rn.frames_received >= 20
                && rn.latest_vitals.breathing_confidence >= 0.48
                && (rn.smoothed_motion >= 0.007 || rn.static_shift >= 0.024)
        });

        let sitting_body_signal = active_nodes.iter().any(|n| {
            n.static_shift >= 0.052
                || (n.static_shift >= 0.026 && n.motion_score >= 0.011 && n.db_motion_energy >= 0.05)
                || (n.static_shift >= 0.036 && (n.motion_score >= 0.005 || n.db_motion_energy >= 0.02))
        }) || (self.stable_person_count > 0
            && (any_breathing_body
                || active_nodes.iter().any(|n| n.static_shift >= 0.032)
                || (max_motion >= 0.011 && max_activity >= 0.042)
                || (edge_presence_votes >= 1 && max_edge_pres_score >= 2.2 && max_motion >= 0.008)));

        let raw_presence = if nodes_calibrated > 0 {
            if active_node_count >= 3 {
                zone_nodes_perturbed >= 2
                    || sitting_body_signal
                    || max_motion >= 0.038
                    || max_db_energy >= 0.42
                    || (edge_presence_votes >= 2
                        && (max_motion >= 0.007 || max_db_energy >= 0.03 || max_static_shift >= 0.035))
            } else {
                max_motion >= 0.016
                    || max_static_shift >= 0.052
                    || sitting_body_signal
                    || max_db_energy >= 0.30
                    || (avg_motion >= 0.010 && max_activity >= 0.055)
            }
        } else {
            if active_node_count >= 3 {
                zone_nodes_perturbed >= 2
                    || max_motion >= 0.038
                    || max_db_energy >= 0.38
                    || (self.stable_person_count > 0 && any_breathing_body && max_motion >= 0.009)
                    || (edge_presence_votes >= 2
                        && (max_motion >= 0.010 || max_db_energy >= 0.04))
            } else {
                max_motion >= 0.016
                    || max_activity >= 0.060
                    || max_db_energy >= 0.30
                    || (active_node_count >= 2 && edge_presence_votes >= 2 && max_motion >= 0.008)
                    || (active_node_count == 1 && edge_presence_votes >= 1 && max_edge_pres_score >= 3.0)
            }
        };

        // Extract spatial peaks inside the 3-node triangle separated by >= 1.45 m with valley check.
        let peaks = extract_spatial_peaks(&self.room_config, &rti_grid, RTI_GRID_W, RTI_GRID_H, 1.45);

        // Evaluate Phase 4 auto-recovery + 4-phase fall engine before finalizing count/tracked_persons.
        let pre_zone = peaks
            .first()
            .map(|p| self.room_config.zone_for_point(p.0, p.1));
        let fall = if self.trace_fall_inputs.is_some() {
            let node_inputs = build_fall_node_inputs(&self.nodes);
            self.fall_engine.check_auto_recovery_inputs(
                &node_inputs,
                max_motion,
                raw_presence,
                self.absent_streak,
                now_ms,
            );
            let res = self.fall_engine.update_from_inputs(
                &node_inputs,
                pre_zone.clone(),
                raw_presence,
                now_ms,
            );
            if let Some(ref mut trace) = self.trace_fall_inputs {
                trace.push(FallTickInput {
                    now_ms,
                    node_inputs,
                    estimated_zone: pre_zone,
                    raw_presence,
                    max_motion,
                    absent_streak: self.absent_streak,
                });
            }
            res
        } else {
            self.fall_engine.check_auto_recovery(
                &self.nodes,
                max_motion,
                raw_presence,
                self.absent_streak,
                now_ms,
            );
            self.fall_engine.update(&self.nodes, pre_zone, raw_presence, now_ms)
        };
        let fresh_alert = fall.status == "alert"
            && fall
                .triggered_at_ms
                .map_or(false, |t| now_ms.saturating_sub(t) <= 20_000);
        let fall_hold = fall.status == "monitoring" || fresh_alert;
        // Asymmetric exit confirmation: require 28 consecutive quiet empty ticks (~2.8s) before
        // dropping an already-occupied seated zone to 0, preventing deep stillness pauses from flashing 0 people.
        let mut presence = raw_presence || fall_hold;
        if !presence && self.stable_person_count > 0 && self.absent_streak < 28 {
            presence = true;
        }

        let best_rssi_for_count = active_nodes
            .iter()
            .map(|n| n.rssi_dbm)
            .filter(|&r| r < 0.0)
            .fold(f64::NEG_INFINITY, f64::max);
        let (cred_max_motion, cred_max_db, cred_max_edge) =
            credible_room_extrema(&active_nodes, best_rssi_for_count);

        let motion_level = if !presence {
            "absent".to_string()
        } else if cred_max_motion >= 0.17 || cred_max_db >= 1.35 {
            "active".to_string()
        } else if cred_max_motion >= 0.068 || cred_max_db >= 0.42 {
            "present_moving".to_string()
        } else {
            "present_still".to_string()
        };

        // Spectral complexity across active nodes (helps distinguish 1 person vs 2+ moving).
        let (multi_subcarrier_complexity, peak_node_complexity) =
            compute_node_complexities(&self.nodes, now_ms);

        // Count independent targets strictly: inside a 3-4m triangle, 1 moving person excites
        // multiple nodes at 30-50% of peak. Require genuine valley-separated RTI peaks + comparable
        // independent motion on distant nodes (>= 55% of max_motion) to escalate to 2 or 3 people.
        let min_motion = active_nodes
            .iter()
            .map(|n| n.motion_score)
            .fold(f64::INFINITY, f64::min);
        let min_motion = if min_motion.is_finite() { min_motion } else { 0.0 };
        let mut max_pair_dist = 0.0_f64;
        for i in 0..active_nodes.len() {
            for j in (i + 1)..active_nodes.len() {
                let d = ((active_nodes[i].position[0] - active_nodes[j].position[0]).powi(2)
                    + (active_nodes[i].position[1] - active_nodes[j].position[1]).powi(2))
                .sqrt();
                max_pair_dist = max_pair_dist.max(d);
            }
        }
        // When nodes form a tight <= 2.65m triangle (single-room corner setup), one person
        // splashes 35-55% onto adjacent nodes; apply stricter contrast & separation gates.
        let compact_triangle = active_node_count >= 3 && max_pair_dist <= 2.65;
        let has_spatial_contrast = if active_node_count == 2 {
            true
        } else if compact_triangle {
            min_motion < max_motion * 0.24
        } else {
            min_motion < max_motion * 0.42
        };
        let sep_thresh = if compact_triangle { 0.125 } else { 0.072 };
        let moving_nodes_2p = active_nodes
            .iter()
            .filter(|n| n.motion_score >= if compact_triangle { 0.125 } else { 0.088 } || n.db_motion_energy >= 0.75)
            .count();
        let moving_nodes_165 = active_nodes.iter().filter(|n| n.motion_score >= 0.165).count();
        let has_separated_moving_pair = (0..active_nodes.len()).any(|i| {
            ((i + 1)..active_nodes.len()).any(|j| {
                let a = active_nodes[i];
                let b = active_nodes[j];
                let dist = ((a.position[0] - b.position[0]).powi(2)
                    + (a.position[1] - b.position[1]).powi(2))
                .sqrt();
                let strong_a = a.motion_score >= sep_thresh;
                let strong_b = b.motion_score >= sep_thresh;
                let weaker = a.motion_score.min(b.motion_score);
                dist >= 1.8 && strong_a && strong_b && weaker >= max_motion * if compact_triangle { 0.72 } else { 0.60 }
            })
        });

        self.recent_trail
            .retain(|&(ts, _, _)| now_ms.saturating_sub(ts) <= 2_800);
        let trail_moving = if self.recent_trail.len() >= 2 {
            let first = self.recent_trail.front().unwrap();
            let last = self.recent_trail.back().unwrap();
            ((last.1 - first.1).powi(2) + (last.2 - first.2).powi(2)).sqrt() >= 0.45
        } else {
            false
        };
        let walking_wake_active =
            self.stable_person_count <= 1 && (trail_moving || self.tracked_speed_mps >= 0.25);

        let loc_weights_all = adjusted_loc_weights(&active_nodes);

        // Identify a genuine seated person at strong-link node `a` paired with a second person
        // moving around distant node(s) `b` (supports movement across N2 and/or N3 simultaneously).
        let static_moving_pair: Option<(usize, (f64, f64, f64), (f64, f64, f64))> =
            if nodes_calibrated > 0 && active_nodes.len() >= 2 && !(self.stable_person_count <= 1 && self.tracked_speed_mps >= 0.22) {
                let mut best_pair: Option<(f64, usize, (f64, f64, f64), (f64, f64, f64))> = None;
                let mov_floor = if compact_triangle { 0.100 } else { 0.085 };
                let sit_ceil = if compact_triangle { 0.062 } else { 0.062 };
                for (ia, a) in active_nodes.iter().enumerate() {
                    let link_ok = !best_rssi_for_count.is_finite()
                        || a.rssi_dbm >= 0.0
                        || (best_rssi_for_count - a.rssi_dbm) <= 8.0;
                    let valid_low_shift_sit = a.static_shift >= 0.020 && a.motion_score >= 0.015;
                    let valid_high_shift_sit = a.static_shift >= 0.034
                        && (a.motion_score >= 0.004 || a.db_motion_energy >= 0.006);
                    let valid_sit_shift = (valid_low_shift_sit || valid_high_shift_sit)
                        && (a.static_shift <= 0.135
                            || a.db_motion_energy >= 0.05
                            || a.edge_motion_energy >= 2.0);
                    let seated_alive = a.motion_score < sit_ceil
                        && a.db_motion_energy < 0.35;
                    if !(link_ok && valid_sit_shift && seated_alive) {
                        continue;
                    }
                    let a_calm_ticks = self
                        .nodes
                        .values()
                        .filter(|rn| rn.node_id == a.node_id && rn.source_addr == a.source_addr)
                        .map(|rn| rn.calm_seated_ticks)
                        .max()
                        .unwrap_or(0);
                    if a_calm_ticks < 6 {
                        continue;
                    }

                    let mut max_partner_motion = 0.0_f64;
                    let mut max_partner_energy = 0.0_f64;
                    let mut sum_w = 0.0_f64;
                    let mut mx = 0.0_f64;
                    let mut my = 0.0_f64;
                    for (ib, b) in active_nodes.iter().enumerate() {
                        if ib == ia {
                            continue;
                        }
                        let dist = ((a.position[0] - b.position[0]).powi(2)
                            + (a.position[1] - b.position[1]).powi(2))
                        .sqrt();
                        let weak_b = best_rssi_for_count.is_finite()
                            && b.rssi_dbm < 0.0
                            && (best_rssi_for_count - b.rssi_dbm) > 12.0;
                        let other_non_a_db_active = active_nodes.iter().enumerate().any(|(ic, c)| {
                            ic != ia && ic != ib && c.db_motion_energy >= 0.35
                        });
                        let partner_corroborated = !weak_b
                            || (b.db_motion_energy >= 0.45
                                && (other_non_a_db_active
                                    || (b.edge_motion_energy >= 4.8 && b.motion_score >= 0.135)));
                        if dist >= 1.8
                            && partner_corroborated
                            && (b.motion_score >= mov_floor
                                || (b.db_motion_energy >= 0.65 && b.motion_score >= 0.055))
                            && b.motion_score >= a.motion_score * 1.45
                            && (b.motion_score - a.motion_score) >= 0.042
                        {
                            max_partner_motion = max_partner_motion.max(b.motion_score);
                            max_partner_energy =
                                max_partner_energy.max(b.motion_score + b.db_motion_energy * 0.05);
                        }
                        let bw = (loc_weights_all[ib]
                            + b.motion_score * 3.0
                            + (b.db_motion_energy.max(0.0) * 0.25))
                            .max(0.001);
                        mx += b.position[0] * bw;
                        my += b.position[1] * bw;
                        sum_w += bw;
                    }
                    if max_partner_energy > 0.0 && sum_w > 0.0 {
                        let sx = a.position[0].clamp(0.3, self.room_config.width_m - 0.3);
                        let sy = a.position[1].clamp(0.3, self.room_config.height_m - 0.3);
                        let move_cx = (mx / sum_w).clamp(0.3, self.room_config.width_m - 0.3);
                        let move_cy = (my / sum_w).clamp(0.3, self.room_config.height_m - 0.3);
                        let pair_sep = ((sx - move_cx).powi(2) + (sy - move_cy).powi(2)).sqrt();
                        if pair_sep >= 1.45 {
                            let score = max_partner_energy + a.static_shift * 0.8;
                            if best_pair.as_ref().map_or(true, |p| score > p.0) {
                                let sit_s = (0.58 + a.static_shift * 2.2).clamp(0.55, 0.95);
                                let mov_s = (0.62 + max_partner_motion * 2.0).clamp(0.60, 0.98);
                                best_pair = Some((
                                    score,
                                    ia,
                                    (sx, sy, sit_s),
                                    (move_cx, move_cy, mov_s),
                                ));
                            }
                        }
                    }
                }
                best_pair.map(|(_, ia, sit_pos, mov_pos)| (ia, sit_pos, mov_pos))
            } else {
                None
            };
        let has_static_plus_moving_pair = static_moving_pair.is_some();

        let is_trailing_wake = walking_wake_active
            && peaks.get(1).map_or(false, |&(p2x, p2y, _)| {
                self.recent_trail.iter().any(|&(_, tx, ty)| {
                    ((p2x - tx).powi(2) + (p2y - ty).powi(2)).sqrt() <= 1.35
                })
            });

        let peak2_min = if compact_triangle { 0.58 } else { 0.48 };
        let has_two_distinct_peaks = !is_trailing_wake
            && ((peaks.len() >= 2 && peaks.get(1).map_or(false, |p| p.2 >= peak2_min))
                || has_static_plus_moving_pair);
        let raw_person_count = if !presence {
            0
        } else {
            let mut count = 1usize;
            if active_node_count >= 2 {
                if active_node_count >= 3
                    && moving_nodes_165 >= 3
                    && peaks.len() >= 3
                    && multi_subcarrier_complexity >= 0.72
                {
                    count = 3;
                } else if has_two_distinct_peaks
                    && ((has_static_plus_moving_pair
                        && (multi_subcarrier_complexity >= 0.32 || peak_node_complexity >= 0.45))
                        || (has_separated_moving_pair
                            && max_motion >= sep_thresh
                            && has_spatial_contrast
                            && multi_subcarrier_complexity >= if compact_triangle { 0.62 } else { 0.54 })
                        || (moving_nodes_2p >= 2
                            && max_motion >= if compact_triangle { 0.135 } else { 0.095 }
                            && has_spatial_contrast
                            && multi_subcarrier_complexity >= if compact_triangle { 0.64 } else { 0.58 }))
                {
                    count = 2;
                }
            }
            count
        };

        // Hysteresis smoothing on discrete person count with asymmetric exit confirmation.
        if !raw_presence && !fall_hold {
            self.absent_streak += 1;
            self.smoothed_person_count *= 0.65;
            if self.absent_streak >= 28 || self.stable_person_count == 0 {
                self.stable_person_count = 0;
                self.count_candidate = 0;
                self.count_candidate_hits = 0;
                self.tracked_smooth_pos = None;
                self.secondary_smooth_pos = None;
                self.tracked_speed_mps = 0.0;
                self.stable_posture.clear();
                self.posture_candidate.clear();
                self.posture_candidate_hits = 0;
                self.pos_history.clear();
                self.recent_trail.clear();
                self.escape_streak = 0;
                self.anchor_probs_ema = [0.0; 3];
                self.anchor_escape_streak = 0;
            }
        } else {
            self.absent_streak = 0;
            self.smoothed_person_count =
                self.smoothed_person_count * 0.80 + (raw_person_count as f64) * 0.20;
            if raw_person_count == self.stable_person_count {
                self.count_candidate = raw_person_count;
                self.count_candidate_hits = 0;
            } else if raw_person_count == self.count_candidate {
                self.count_candidate_hits += 1;
                let needed = if raw_person_count > self.stable_person_count {
                    if compact_triangle { 14 } else { 10 }
                } else {
                    4
                };
                if self.count_candidate_hits >= needed || self.stable_person_count == 0 {
                    self.stable_person_count = raw_person_count;
                    self.count_candidate_hits = 0;
                }
            } else {
                self.count_candidate = raw_person_count;
                self.count_candidate_hits = 1;
            }
        }

        let final_count = if presence {
            self.stable_person_count.max(1)
        } else {
            0
        };
        if final_count < 2 {
            self.secondary_smooth_pos = None;
        }

        let count_confidence = if final_count == 0 {
            (1.0 - max_activity * 4.0).clamp(0.60, 0.98)
        } else if final_count == 1 {
            (0.65 + (active_node_count as f64 * 0.08) + (max_activity * 0.2).min(0.15))
                .clamp(0.55, 0.96)
        } else {
            (0.50 + multi_subcarrier_complexity.max(peak_node_complexity * 0.85) * 0.35).clamp(0.45, 0.92)
        };

        // Build localized TrackedPerson entries. For 2+ occupants, preserve separated target slots
        // matched to prior tracked_smooth_pos so a stationary sitter stays locked while the 2nd person moves.
        let soft_center = soft_heatmap_centroid(&self.room_config, &rti_grid, RTI_GRID_W, RTI_GRID_H, 0.80);
        let dual_targets: Option<[(f64, f64, f64, bool); 2]> = if final_count >= 2 {
            let pair = if let Some((_, sit_p, mov_p)) = static_moving_pair {
                Some((
                    (sit_p.0, sit_p.1, sit_p.2, true),
                    (mov_p.0, mov_p.1, mov_p.2, false),
                ))
            } else if peaks.len() >= 2 {
                let p0 = peaks[0];
                let p1 = peaks[1];
                Some((
                    (p0.0, p0.1, p0.2, false),
                    (p1.0, p1.1, p1.2, false),
                ))
            } else {
                None
            };
            pair.map(|(a, b)| {
                if let Some((px0, py0)) = self.tracked_smooth_pos {
                    let da = (a.0 - px0).powi(2) + (a.1 - py0).powi(2);
                    let db = (b.0 - px0).powi(2) + (b.1 - py0).powi(2);
                    if da <= db { [a, b] } else { [b, a] }
                } else {
                    [a, b]
                }
            })
        } else {
            None
        };
        let mut tracked_persons = Vec::new();
        if final_count > 0 {
            for idx in 0..final_count {
                let centroid = weighted_centroid(&self.room_config, &active_nodes, idx);
                let mut slot_is_seated = false;
                let (raw_x, raw_y, strength) = if let Some(ref pair) = dual_targets {
                    if let Some(t) = pair.get(idx) {
                        slot_is_seated = t.3;
                        (t.0, t.1, t.2)
                    } else if let Some(&(px, py, ps)) = peaks.get(idx) {
                        (px, py, ps)
                    } else {
                        centroid
                    }
                } else if idx == 0 {
                    if let Some((hx, hy, hs)) = soft_center {
                        (
                            centroid.0 * 0.88 + hx * 0.12,
                            centroid.1 * 0.88 + hy * 0.12,
                            (centroid.2 * 0.55 + hs * 0.45).clamp(0.4, 1.0),
                        )
                    } else {
                        centroid
                    }
                } else if let Some(&(px, py, ps)) = peaks.get(idx) {
                    (px, py, ps)
                } else {
                    centroid
                };

                let mut anchor_locked = false;
                let mut anchor_conf = 0.0_f64;
                let (raw_x, raw_y, strength) = if idx == 0 && final_count == 1 {
                    if let Some((ax, ay, aconf)) = self.predict_spatial_anchor_smoothed(&active_nodes) {
                        anchor_conf = aconf;
                        if aconf >= 0.44 {
                            anchor_locked = aconf >= 0.60;
                            let blend = ((aconf - 0.35) / 0.40).clamp(0.65, 0.92);
                            (
                                raw_x * (1.0 - blend) + ax * blend,
                                raw_y * (1.0 - blend) + ay * blend,
                                strength.max(aconf),
                            )
                        } else {
                            (raw_x, raw_y, strength)
                        }
                    } else {
                        (raw_x, raw_y, strength)
                    }
                } else {
                    (raw_x, raw_y, strength)
                };

                let (x_m, y_m, speed_mps) = if idx == 0 {
                    let (raw_x, raw_y) = clamp_to_active_zone(&active_nodes, raw_x, raw_y, 0.25);
                    self.pos_history.push_back((raw_x, raw_y));
                    if self.pos_history.len() > 7 {
                        self.pos_history.pop_front();
                    }
                    // 7-tap Median Pre-Filter suppresses short multipath jumps so movement follows direction smoothly.
                    let (med_x, med_y) = if self.pos_history.len() >= 3 {
                        let mut xs: Vec<f64> = self.pos_history.iter().map(|p| p.0).collect();
                        let mut ys: Vec<f64> = self.pos_history.iter().map(|p| p.1).collect();
                        xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                        ys.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                        (xs[xs.len() / 2], ys[ys.len() / 2])
                    } else {
                        (raw_x, raw_y)
                    };
                    let (sx, sy, inst_speed) = if let Some((px_prev, py_prev)) = self.tracked_smooth_pos {
                        let dt_s = if self.prev_pos_ms > 0 {
                            (now_ms.saturating_sub(self.prev_pos_ms) as f64 / 1000.0).clamp(0.05, 2.0)
                        } else {
                            0.1
                        };
                        let best_rssi_now = active_nodes
                            .iter()
                            .map(|n| n.rssi_dbm)
                            .filter(|&r| r < 0.0)
                            .fold(f64::NEG_INFINITY, f64::max);
                        let strong_links_all_calm = best_rssi_now.is_finite()
                            && active_nodes
                                .iter()
                                .filter(|n| n.rssi_dbm < 0.0 && (best_rssi_now - n.rssi_dbm) <= 8.0)
                                .count()
                                >= 2
                            && active_nodes
                                .iter()
                                .filter(|n| n.rssi_dbm < 0.0 && (best_rssi_now - n.rssi_dbm) <= 8.0)
                                .all(|n| node_calm_for_zupt(n));
                        let tracked_corner_still = active_nodes
                            .iter()
                            .min_by(|a, b| {
                                let da = (a.position[0] - px_prev).powi(2) + (a.position[1] - py_prev).powi(2);
                                let db = (b.position[0] - px_prev).powi(2) + (b.position[1] - py_prev).powi(2);
                                da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                            })
                            .map_or(true, |n| node_calm_for_zupt(n));
                        // Dead-still freeze holds when credible links are still OR when all strong links (>= -8 dB of best RSSI)
                        // and the occupant's tracked corner remain calm — provided no credible non-deep-fade link
                        // elsewhere in the room is showing real dynamic motion/dB energy.
                        let deeply_still = (cred_max_motion < 0.056 && cred_max_db < 0.28 && cred_max_edge < 4.6)
                            || (active_node_count >= 3
                                && strong_links_all_calm
                                && tracked_corner_still
                                && cred_max_motion < 0.105
                                && cred_max_db < 0.45);
                        let quasi_static = cred_max_motion < 0.150 && cred_max_db < 1.15 && cred_max_edge < 7.0;
                        let moving_strong = cred_max_motion >= 0.200
                            || (moving_nodes_2p >= 2 && cred_max_motion >= 0.155)
                            || cred_max_edge >= 7.0;
                        let target_dist = ((med_x - px_prev).powi(2) + (med_y - py_prev).powi(2)).sqrt();
                        let lock_thresh = if anchor_locked && !deeply_still { 0.24 } else { 0.70 };
                        let trigger_dist = if anchor_locked && !deeply_still { 0.30 } else { 0.65 };

                        if deeply_still && anchor_locked && anchor_conf >= 0.72 && target_dist >= 0.65 {
                            self.anchor_escape_streak = self.anchor_escape_streak.saturating_add(1);
                        } else {
                            self.anchor_escape_streak = 0;
                        }

                        if target_dist >= trigger_dist && (moving_strong || (!deeply_still && anchor_locked) || target_dist >= 0.72) {
                            self.escape_streak = self.escape_streak.saturating_add(1);
                        } else if target_dist < lock_thresh {
                            self.escape_streak = 0;
                        }
                        let escape_needed = if moving_strong || (anchor_locked && !deeply_still) { 3 } else { 6 };
                        let unlocked_move = moving_strong || self.escape_streak >= escape_needed;
                        let idle_anchor_relock = deeply_still && self.anchor_escape_streak >= 12;

                        let alpha = if slot_is_seated {
                            if target_dist < 0.55 { 0.0 } else { 0.30 }
                        } else if dual_targets.is_some() {
                            if target_dist < 0.18 { 0.0 } else { 0.32 }
                        } else if deeply_still && !idle_anchor_relock {
                            // Dead-still freeze: immune to thermal noise & stray edge blips while seated motionless.
                            0.0
                        } else if quasi_static && cred_max_motion >= 0.085 && (target_dist >= 0.24 || self.escape_streak >= escape_needed) {
                            // Responsive directional tracking when walking at moderate speed without freezing until 0.70m.
                            if target_dist < 0.20 { 0.0 } else { 0.20 }
                        } else if quasi_static && !idle_anchor_relock && (target_dist < lock_thresh || self.escape_streak < escape_needed) {
                            // ZUPT Anchor-Lock: zero drift when standing or sitting still at a node despite RF ripples.
                            0.0
                        } else if quasi_static {
                            // Smoothly re-anchor once sustained shift places occupant outside lock threshold.
                            if anchor_locked { 0.24 } else { 0.16 }
                        } else if unlocked_move && (cred_max_motion >= 0.135 || anchor_locked || cred_max_edge >= 7.0) {
                            0.24
                        } else if target_dist < (if anchor_locked { 0.22 } else { 0.30 }) {
                            0.0
                        } else {
                            0.18
                        };
                        let nx = px_prev * (1.0 - alpha) + med_x * alpha;
                        let ny = py_prev * (1.0 - alpha) + med_y * alpha;
                        // Kinematic Velocity Limiter (max 1.15 m/s): smoothly tracks walking without random teleports.
                        let max_step = (1.15 * dt_s).max(0.07);
                        let raw_step = ((nx - px_prev).powi(2) + (ny - py_prev).powi(2)).sqrt();
                        let (fx, fy, dist) = if raw_step > max_step {
                            let s = max_step / raw_step;
                            (
                                px_prev + (nx - px_prev) * s,
                                py_prev + (ny - py_prev) * s,
                                max_step,
                            )
                        } else {
                            (nx, ny, raw_step)
                        };
                        // Suppress synthetic walking speed during stationary ZUPT re-anchoring or RF jitter.
                        let sp = if !slot_is_seated && !quasi_static && alpha > 0.0 && max_motion >= 0.065 && dist >= 0.030 {
                            (dist / dt_s).clamp(0.0, 2.0)
                        } else {
                            0.0
                        };
                        self.tracked_speed_mps = self.tracked_speed_mps * 0.72 + sp * 0.28;
                        (fx, fy, self.tracked_speed_mps)
                    } else {
                        (med_x, med_y, 0.0)
                    };
                    self.tracked_smooth_pos = Some((sx, sy));
                    self.prev_pos_ms = now_ms;
                    if !slot_is_seated && self.recent_trail.back().map_or(true, |&(ts, _, _)| now_ms.saturating_sub(ts) >= 200) {
                        self.recent_trail.push_back((now_ms, sx, sy));
                        while self.recent_trail.len() > 24 {
                            self.recent_trail.pop_front();
                        }
                    }
                    (sx, sy, inst_speed)
                } else {
                    let (cx, cy) = clamp_to_active_zone(&active_nodes, raw_x, raw_y, 0.25);
                    let (sx, sy) = if let Some((px2, py2)) = self.secondary_smooth_pos {
                        let nx = px2 * 0.68 + cx * 0.32;
                        let ny = py2 * 0.68 + cy * 0.32;
                        let step = ((nx - px2).powi(2) + (ny - py2).powi(2)).sqrt();
                        if step > 0.28 {
                            let s = 0.28 / step;
                            (px2 + (nx - px2) * s, py2 + (ny - py2) * s)
                        } else {
                            (nx, ny)
                        }
                    } else {
                        (cx, cy)
                    };
                    if idx == 1 {
                        self.secondary_smooth_pos = Some((sx, sy));
                    }
                    (sx, sy, 0.0)
                };

                if !slot_is_seated && (final_count == 1 || idx == 0) && (max_motion >= 0.062 || max_db_energy >= 0.36 || speed_mps >= 0.20) {
                    self.last_active_move_ms = now_ms;
                }

                let zone = self.room_config.zone_for_point(x_m, y_m);
                let raw_posture: String = if final_count >= 2 && slot_is_seated {
                    "Ngồi yên".into()
                } else if final_count >= 2 {
                    let (local_mot, local_db) = active_nodes
                        .iter()
                        .filter(|n| ((n.position[0] - x_m).powi(2) + (n.position[1] - y_m).powi(2)).sqrt() <= 1.95)
                        .fold((0.0_f64, 0.0_f64), |(mm, md), n| {
                            (mm.max(n.motion_score), md.max(n.db_motion_energy))
                        });
                    if local_mot >= 0.25 || speed_mps >= 0.35 {
                        "Di chuyển nhanh".into()
                    } else if local_mot >= 0.068 || local_db >= 0.35 || speed_mps >= 0.22 {
                        "Đang di chuyển".into()
                    } else if local_mot >= 0.036 {
                        "Đứng yên".into()
                    } else {
                        "Ngồi yên".into()
                    }
                } else if speed_mps >= 0.35 || (motion_level == "active" && speed_mps >= 0.18) || cred_max_motion >= 0.25 {
                    "Di chuyển nhanh".into()
                } else if motion_level == "present_moving" || motion_level == "active" || cred_max_motion >= 0.072 || cred_max_db >= 0.45 || speed_mps >= 0.22 {
                    "Đang di chuyển".into()
                } else if (self.last_active_move_ms > 0
                    && now_ms.saturating_sub(self.last_active_move_ms) <= 4_000)
                    || (perturbed_nodes >= 2 && (cred_max_motion >= 0.026 || cred_max_db >= 0.14 || max_static_shift >= 0.115))
                    || cred_max_motion >= 0.034
                    || cred_max_db >= 0.19
                {
                    "Đứng yên".into()
                } else {
                    "Ngồi yên".into()
                };
                let posture_state = if idx == 0 && !(final_count >= 2 && slot_is_seated) {
                    if self.stable_posture.is_empty()
                        || raw_posture == "Đang di chuyển"
                        || raw_posture == "Di chuyển nhanh"
                    {
                        self.stable_posture = raw_posture.clone();
                        self.posture_candidate = raw_posture.clone();
                        self.posture_candidate_hits = 0;
                    } else if raw_posture == self.stable_posture {
                        self.posture_candidate = raw_posture.clone();
                        self.posture_candidate_hits = 0;
                    } else if raw_posture == self.posture_candidate {
                        self.posture_candidate_hits += 1;
                        if self.posture_candidate_hits >= 3 {
                            self.stable_posture = raw_posture.clone();
                            self.posture_candidate_hits = 0;
                        }
                    } else {
                        self.posture_candidate = raw_posture.clone();
                        self.posture_candidate_hits = 1;
                    }
                    self.stable_posture.clone()
                } else {
                    raw_posture
                };
                let uncertainty = match active_node_count {
                    3.. => 0.45,
                    2 => 0.85,
                    _ => 1.60,
                };
                tracked_persons.push(TrackedPerson {
                    id: (idx + 1) as u32,
                    x_m,
                    y_m,
                    confidence: (count_confidence * (0.85 + 0.15 * strength)).clamp(0.4, 0.98),
                    uncertainty_m: uncertainty,
                    posture_state,
                    zone,
                    speed_mps: (speed_mps * 100.0).round() / 100.0,
                });
            }
        }

        // Reflect fall state on primary tracked person posture only on confirmed alert or strong fall shock (>= 0.72).
        if let Some(first) = tracked_persons.first_mut() {
            if fall.status == "alert" {
                first.posture_state = "Nằm / Nghi ngờ té ngã".into();
            } else if fall.status == "monitoring" && fall.fused_score >= 0.72 {
                first.posture_state = "Theo dõi va chạm".into();
            }
        }

        let combined_vitals = combine_node_vitals(&self.nodes, now_ms);
        let overall_conf = if presence {
            (0.5 + max_activity.min(0.45) + (active_node_count as f64 * 0.03)).clamp(0.45, 0.98)
        } else {
            (0.9 - max_activity * 2.0).clamp(0.5, 0.96)
        };

        let remaining_secs = if self.calib_active {
            let elapsed = now_ms.saturating_sub(self.calib_started_ms);
            self.calib_duration_ms.saturating_sub(elapsed) as f64 / 1000.0
        } else {
            0.0
        };
        let progress = if self.calib_active {
            (now_ms.saturating_sub(self.calib_started_ms) as f64
                / self.calib_duration_ms.max(1) as f64)
                .clamp(0.0, 1.0)
        } else if self.calib_completed_once {
            1.0
        } else {
            0.0
        };

        // Update active 3-vertex Spatial Anchor capture (if user clicked "Mốc N1/N2/N3").
        if let Some((nid, started_ms, warm_ms, dur_ms, mut buf)) = self.anchor_capture.take() {
            let elapsed = now_ms.saturating_sub(started_ms);
            if elapsed >= warm_ms + dur_ms {
                if !buf.is_empty() {
                    let dim = buf[0].len();
                    let mut mean = vec![0.0_f64; dim];
                    for v in &buf {
                        for i in 0..dim {
                            mean[i] += v[i];
                        }
                    }
                    let inv = 1.0 / buf.len() as f64;
                    for m in &mut mean {
                        *m *= inv;
                    }
                    self.spatial_anchors.insert(
                        nid,
                        SpatialAnchor {
                            node_id: nid,
                            features: mean,
                            sample_count: buf.len(),
                            updated_at_ms: now_ms,
                        },
                    );
                    self.save_anchors_to_disk();
                }
            } else {
                if elapsed >= warm_ms && !active_nodes.is_empty() {
                    buf.push(Self::extract_spatial_signature(&active_nodes));
                }
                self.anchor_capture = Some((nid, started_ms, warm_ms, dur_ms, buf));
            }
        }
        let spatial_anchors = self.anchor_status(now_ms);

        let stage1 = Self::build_stage1_summary(&node_summaries);
        let (stage2_sync, _, _) = self.align_synced_grid(now_ms, false);

        MultiNodeSnapshot {
            active_node_count,
            nodes: node_summaries,
            rti_grid,
            rti_size: [RTI_GRID_W, RTI_GRID_H],
            person_count: final_count,
            person_count_confidence: (count_confidence * 100.0).round() / 100.0,
            tracked_persons,
            presence,
            motion_level,
            confidence: overall_conf,
            fall,
            combined_vitals,
            calibration: CalibrationStatus {
                active: self.calib_active,
                mode: self.calib_mode.clone(),
                remaining_secs,
                progress,
                completed_once: self.calib_completed_once,
                nodes_calibrated,
            },
            room_config: self.room_config.clone(),
            stage1,
            stage2_sync,
            stage3_ml: Stage3PredictionSummary::default(),
            spatial_anchors,
        }
    }
}

// ── Spatial RTI & Complexity Helpers ─────────────────────────────────────────

/// True when a link is in severe deep fade (> 16 dB weaker than strongest room link)
/// without strong hardware edge-energy corroboration (>= 4.5) and without sibling dB corroboration.
fn is_uncorroborated_deep_fade(
    n: &NodeHealthSummary,
    best_rssi: f64,
    active_nodes: &[&NodeHealthSummary],
) -> bool {
    if !(best_rssi.is_finite()
        && n.rssi_dbm < 0.0
        && (best_rssi - n.rssi_dbm) > 16.0
        && n.edge_motion_energy < 4.5)
    {
        return false;
    }
    let sibling_db_corroborated = active_nodes.iter().any(|other| {
        other.node_id != n.node_id && other.db_motion_energy >= 0.25 && other.motion_score >= 0.075
    });
    !sibling_db_corroborated
}

/// True when a node is effectively calm for ZUPT freeze (allows resting sub-carrier and
/// ESP32 edge/dB ripples while seated motionless at a strong link).
fn node_calm_for_zupt(n: &NodeHealthSummary) -> bool {
    (n.motion_score < 0.065 && n.db_motion_energy < 0.32 && n.edge_motion_energy < 4.5)
        || (n.motion_score < 0.098 && n.db_motion_energy < 0.04 && n.edge_motion_energy < 1.5)
}

/// Compute `(max_motion, max_db_energy, max_edge_energy)` across credible links (excluding
/// uncorroborated deep-fade links when credible links exist).
fn credible_room_extrema(active_nodes: &[&NodeHealthSummary], best_rssi: f64) -> (f64, f64, f32) {
    let mut has_credible = false;
    let mut cm = 0.0_f64;
    let mut cd = 0.0_f64;
    let mut ce = 0.0_f32;
    for &n in active_nodes {
        if is_uncorroborated_deep_fade(n, best_rssi, active_nodes) {
            continue;
        }
        has_credible = true;
        cm = cm.max(n.motion_score);
        cd = cd.max(n.db_motion_energy);
        ce = ce.max(n.edge_motion_energy);
    }
    if has_credible {
        (cm, cd, ce)
    } else {
        (
            active_nodes.iter().map(|n| n.motion_score).fold(0.0_f64, f64::max),
            active_nodes.iter().map(|n| n.db_motion_energy).fold(0.0_f64, f64::max),
            active_nodes.iter().map(|n| n.edge_motion_energy).fold(0.0_f32, f32::max),
        )
    }
}

fn node_loc_weight_with_context_rssi(
    n: &NodeHealthSummary,
    active_nodes: &[&NodeHealthSummary],
    max_room_motion: f64,
    max_room_db: f64,
    max_room_edge: f32,
    best_rssi: f64,
) -> f64 {
    // Motion-first fusion with Link-Quality (RSSI-gap) Compensation:
    // 1. A distant/weak node (e.g. -49..-53 dBm when sibling is -31 dBm -> gap > 8 dB) experiences far more
    //    Fresnel scatter & quantization variance even when idle; attenuate its noise & static drift
    //    by link_qual so it cannot hijack seated occupancy at a closer vertex.
    // 2. When a node shows high resting static_shift (> 0.14) without leading local energy (or while
    //    carrying an asymmetric RSSI gap > 8 dB), clamp excess static_shift drift sharply.
    let rssi_gap = if best_rssi.is_finite() && n.rssi_dbm < 0.0 {
        (best_rssi - n.rssi_dbm).max(0.0)
    } else {
        0.0
    };
    let deep_fade_uncorroborated = is_uncorroborated_deep_fade(n, best_rssi, active_nodes);
    let base_link_qual = if rssi_gap > 8.0 {
        (1.0 - (rssi_gap - 8.0) * 0.055).clamp(0.18, 1.0)
    } else {
        1.0
    };
    // Attenuate low-level idle multipath ripples on weaker-RSSI corners, while smoothly restoring
    // full localization authority only when corroborated by real dB or edge energy.
    let rest_link_qual = if base_link_qual < 0.85 {
        (base_link_qual * 0.35).clamp(0.16, 0.72)
    } else {
        base_link_qual
    };
    let edge_act = if n.motion_score >= 0.095 && n.edge_motion_energy >= 4.0 {
        ((n.edge_motion_energy as f64 - 4.0) / 5.0).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut active_ramp = ((n.motion_score - 0.100) / 0.055)
        .max(edge_act)
        .clamp(0.0, 1.0);
    if base_link_qual < 0.85 {
        let mut db_corr = ((n.db_motion_energy - 0.24) / 0.36).clamp(0.0, 1.0);
        if deep_fade_uncorroborated {
            db_corr = db_corr.min(0.15);
        }
        let edge_corr = if n.motion_score >= 0.125 {
            ((n.edge_motion_energy as f64 - 4.2) / 2.2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        active_ramp *= db_corr.max(edge_corr);
    }
    let link_qual = rest_link_qual + (1.0 - rest_link_qual) * active_ramp;
    let raw_shift = if n.static_shift <= 0.42 {
        n.static_shift
    } else {
        0.0
    };
    let weak_shift_drift = (base_link_qual < 0.85 && raw_shift > 0.14 && n.motion_score < 0.12 && n.edge_motion_energy < 4.5)
        || (deep_fade_uncorroborated && raw_shift > 0.14);
    let strong_seated_anchor = rssi_gap <= 2.5 && raw_shift <= 0.32;
    let leader_corroborated = max_room_motion >= 0.115 || max_room_edge >= 1.2;
    let has_real_local_activity = (n.motion_score >= 0.088
        && (n.db_motion_energy >= 0.12 || n.edge_motion_energy >= 2.0))
        || n.db_motion_energy >= 0.35
        || (n.edge_motion_energy >= 4.2 && n.motion_score >= 0.055);
    let strong_active_leader_exists = active_nodes.iter().any(|o| {
        o.node_id != n.node_id
            && ((best_rssi.is_finite()
                && o.rssi_dbm < 0.0
                && (best_rssi - o.rssi_dbm) <= 2.0
                && (o.static_shift >= 0.05 || o.edge_motion_energy >= 1.5))
                || o.edge_motion_energy >= 3.8
                || o.motion_score >= 0.095
                || o.db_motion_energy >= 0.55)
    });
    let calibrated_other_present = active_nodes.iter().any(|o| {
        o.node_id != n.node_id
            && ((o.static_shift >= 0.045 && o.static_shift <= 0.30)
                || o.motion_score >= 0.045
                || o.db_motion_energy >= 0.04
                || o.edge_motion_energy >= 1.5)
    });
    let excessive_static_drift = raw_shift > 0.30 && !has_real_local_activity && calibrated_other_present;
    let uncorroborated_high_drift = (raw_shift > 0.14
        && !has_real_local_activity
        && (rssi_gap > 2.5
            || (strong_active_leader_exists && raw_shift > 0.22 && n.motion_score < 0.055)))
        || excessive_static_drift;
    let drift_shadow = weak_shift_drift
        || uncorroborated_high_drift
        || (raw_shift > 0.14
            && n.db_motion_energy < 0.02
            && (!strong_seated_anchor || leader_corroborated)
            && (n.motion_score + 0.002 < max_room_motion
                || (max_room_edge > 0.5 && n.edge_motion_energy < max_room_edge * 0.72)));
    let valid_shift = if drift_shadow {
        raw_shift.min(0.030)
    } else {
        raw_shift
    };
    let effective_dyn_motion = if max_room_db < 0.04 && max_room_edge < 1.2 && max_room_motion < 0.115 {
        max_room_motion * 0.65
    } else {
        max_room_motion
    };
    let dyn_ratio = ((effective_dyn_motion - 0.058) / 0.032).clamp(0.0, 1.0);
    let shift_gain = 4.5 * (1.0 - dyn_ratio) + 0.65 * dyn_ratio;
    let edge_term = if base_link_qual < 0.85 && n.motion_score < 0.085 && n.db_motion_energy < 0.20 {
        0.0
    } else if n.edge_motion_energy > 0.30 {
        ((n.edge_motion_energy as f64 - 0.30) / 8.5).clamp(0.0, 0.90)
    } else {
        0.0
    };
    let raw_db_term = (n.db_motion_energy.max(0.0).ln_1p() * 0.24).min(0.40);
    let db_term = if deep_fade_uncorroborated || (base_link_qual < 0.85 && n.motion_score < 0.085) {
        raw_db_term * 0.35
    } else {
        raw_db_term
    };
    // Softly saturate extreme carrier-drop multipath spikes (e.g. Node 3 >0.30) so adjacent active corners still pull accurately.
    let mut mot_comp = (n.motion_score.max(0.0) * 5.0) / (1.0 + n.motion_score.max(0.0) * 3.2);
    if rssi_gap > 4.0 && n.db_motion_energy < 0.025 && n.edge_motion_energy < 1.2 && n.motion_score < 0.105 && max_room_motion < 0.115 {
        mot_comp *= 0.55;
    }
    let raw_phys = mot_comp + db_term + edge_term * 0.68 + valid_shift * shift_gain;
    let phys = (raw_phys * link_qual).clamp(0.0, 4.2);
    if phys > 0.010 {
        phys.powf(1.55).clamp(0.004, 10.0)
    } else {
        (n.activity_score * 0.18 * link_qual).clamp(0.002, 1.0)
    }
}

#[allow(dead_code)]
fn node_loc_weight(n: &NodeHealthSummary) -> f64 {
    node_loc_weight_with_context_rssi(n, &[n], n.motion_score, n.db_motion_energy, n.edge_motion_energy, n.rssi_dbm)
}

/// Subtract common-mode ambient RF ripple shared across all active vertices so the vertex closest
/// to the occupant pulls cleanly into its corner instead of staying trapped at the triangle center.
fn adjusted_loc_weights(active_nodes: &[&NodeHealthSummary]) -> Vec<f64> {
    let best_rssi = active_nodes
        .iter()
        .map(|n| n.rssi_dbm)
        .filter(|&r| r < 0.0)
        .fold(f64::NEG_INFINITY, f64::max);
    let max_room_motion = active_nodes
        .iter()
        .map(|n| {
            if is_uncorroborated_deep_fade(n, best_rssi, active_nodes) {
                return 0.0;
            }
            let gap = if best_rssi.is_finite() && n.rssi_dbm < 0.0 {
                (best_rssi - n.rssi_dbm).max(0.0)
            } else {
                0.0
            };
            let q = if gap > 8.0 {
                (1.0 - (gap - 8.0) * 0.055).clamp(0.40, 1.0)
            } else {
                1.0
            };
            n.motion_score * if q < 0.85 && n.motion_score < 0.12 { 0.50 } else { q }
        })
        .fold(0.0_f64, f64::max);
    let (_, max_room_db, max_room_edge) = credible_room_extrema(active_nodes, best_rssi);
    let raw: Vec<f64> = active_nodes
        .iter()
        .map(|n| {
            node_loc_weight_with_context_rssi(
                n,
                active_nodes,
                max_room_motion,
                max_room_db,
                max_room_edge,
                best_rssi,
            )
        })
        .collect();
    if raw.len() < 2 {
        return raw;
    }
    let min_w = raw.iter().copied().fold(f64::INFINITY, f64::min);
    let max_w = raw.iter().copied().fold(0.0_f64, f64::max);
    let ratio = (max_w / min_w.max(1e-6) - 1.0).clamp(0.0, 0.50);
    let sub_frac = 0.75 * (ratio / 0.25).clamp(0.0, 1.0);
    raw.into_iter()
        .map(|w| (w - min_w * sub_frac).max(0.003))
        .collect()
}

fn point_in_triangle(px: f64, py: f64, a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> bool {
    let sign = |p1x: f64, p1y: f64, p2x: f64, p2y: f64, p3x: f64, p3y: f64| -> f64 {
        (p1x - p3x) * (p2y - p3y) - (p2x - p3x) * (p1y - p3y)
    };
    let d1 = sign(px, py, a[0], a[1], b[0], b[1]);
    let d2 = sign(px, py, b[0], b[1], c[0], c[1]);
    let d3 = sign(px, py, c[0], c[1], a[0], a[1]);
    let has_neg = (d1 < 0.0) || (d2 < 0.0) || (d3 < 0.0);
    let has_pos = (d1 > 0.0) || (d2 > 0.0) || (d3 > 0.0);
    !(has_neg && has_pos)
}

fn closest_point_on_segment(px: f64, py: f64, ax: f64, ay: f64, bx: f64, by: f64) -> (f64, f64) {
    let abx = bx - ax;
    let aby = by - ay;
    let ab_len2 = abx * abx + aby * aby;
    if ab_len2 < 1e-9 {
        return (ax, ay);
    }
    let t = (((px - ax) * abx + (py - ay) * aby) / ab_len2).clamp(0.0, 1.0);
    (ax + t * abx, ay + t * aby)
}

fn distance_to_active_triangle(px: f64, py: f64, active_nodes: &[&NodeHealthSummary]) -> f64 {
    if active_nodes.len() < 3 {
        return 0.0;
    }
    let a = active_nodes[0].position;
    let b = active_nodes[1].position;
    let c = active_nodes[2].position;
    if point_in_triangle(px, py, a, b, c) {
        return 0.0;
    }
    let d_ab = point_to_segment_distance(px, py, a[0], a[1], b[0], b[1]);
    let d_bc = point_to_segment_distance(px, py, b[0], b[1], c[0], c[1]);
    let d_ca = point_to_segment_distance(px, py, c[0], c[1], a[0], a[1]);
    d_ab.min(d_bc).min(d_ca)
}

fn clamp_to_active_zone(
    active_nodes: &[&NodeHealthSummary],
    x: f64,
    y: f64,
    margin_m: f64,
) -> (f64, f64) {
    if active_nodes.len() < 3 {
        return (x, y);
    }
    let d = distance_to_active_triangle(x, y, active_nodes);
    if d <= margin_m {
        return (x, y);
    }
    let a = active_nodes[0].position;
    let b = active_nodes[1].position;
    let c = active_nodes[2].position;
    let candidates = [
        closest_point_on_segment(x, y, a[0], a[1], b[0], b[1]),
        closest_point_on_segment(x, y, b[0], b[1], c[0], c[1]),
        closest_point_on_segment(x, y, c[0], c[1], a[0], a[1]),
    ];
    let (bx, by) = candidates
        .into_iter()
        .min_by(|p, q| {
            let dp = (x - p.0).powi(2) + (y - p.1).powi(2);
            let dq = (x - q.0).powi(2) + (y - q.1).powi(2);
            dp.partial_cmp(&dq).unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap_or((x, y));
    let dx = x - bx;
    let dy = y - by;
    let len = (dx * dx + dy * dy).sqrt().max(1e-9);
    (bx + (dx / len) * margin_m, by + (dy / len) * margin_m)
}

fn build_rti_grid(room: &RoomConfig, active_nodes: &[&NodeHealthSummary]) -> Vec<f64> {
    let mut grid = vec![0.0_f64; RTI_GRID_W * RTI_GRID_H];
    if active_nodes.is_empty() {
        return grid;
    }

    let weights = adjusted_loc_weights(active_nodes);
    let dx_cell = room.width_m / RTI_GRID_W as f64;
    let dy_cell = room.height_m / RTI_GRID_H as f64;

    for gy in 0..RTI_GRID_H {
        let py = (gy as f64 + 0.5) * dy_cell;
        for gx in 0..RTI_GRID_W {
            let px = (gx as f64 + 0.5) * dx_cell;
            let mut val = 0.0;

            // 1. Node perturbation kernel (balanced so separated targets keep distinct peaks).
            for (idx, n) in active_nodes.iter().enumerate() {
                let d2 = (px - n.position[0]).powi(2) + (py - n.position[1]).powi(2);
                let sigma2 = 0.60_f64.powi(2);
                let w = weights[idx];
                val += 0.95 * w * (-d2 / (2.0 * sigma2)).exp();
            }

            // 2. Mild Fresnel-corridor illumination without pulling vertices back to center.
            if active_nodes.len() >= 2 {
                for i in 0..active_nodes.len() {
                    for j in (i + 1)..active_nodes.len() {
                        let a = active_nodes[i];
                        let b = active_nodes[j];
                        let wa = weights[i];
                        let wb = weights[j];
                        let link_energy = (wa * wb).sqrt();
                        if link_energy < 0.025 {
                            continue;
                        }
                        let dist_line = point_to_segment_distance(
                            px,
                            py,
                            a.position[0],
                            a.position[1],
                            b.position[0],
                            b.position[1],
                        );
                        let corridor_sigma2 = 0.40_f64.powi(2);
                        val += link_energy * 0.24 * (-dist_line.powi(2) / (2.0 * corridor_sigma2)).exp();
                    }
                }
            }

            // 3. Triangle Active-Zone focus: suppress sensitivity outside the 3 ESP32 zone + 0.30m border.
            if active_nodes.len() >= 3 {
                let dist_tri = distance_to_active_triangle(px, py, active_nodes);
                if dist_tri > 0.30 {
                    let excess = dist_tri - 0.30;
                    val *= (-excess * excess / (2.0 * 0.38_f64.powi(2))).exp();
                }
            }

            grid[gy * RTI_GRID_W + gx] = val;
        }
    }

    let max_v = grid.iter().copied().fold(0.0_f64, f64::max);
    if max_v > 1e-6 {
        for v in &mut grid {
            *v = (*v / max_v).clamp(0.0, 1.0);
        }
    }
    grid
}

fn point_to_segment_distance(px: f64, py: f64, ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    let abx = bx - ax;
    let aby = by - ay;
    let ab_len2 = abx * abx + aby * aby;
    if ab_len2 < 1e-9 {
        return ((px - ax).powi(2) + (py - ay).powi(2)).sqrt();
    }
    let t = (((px - ax) * abx + (py - ay) * aby) / ab_len2).clamp(0.0, 1.0);
    let proj_x = ax + t * abx;
    let proj_y = ay + t * aby;
    ((px - proj_x).powi(2) + (py - proj_y).powi(2)).sqrt()
}

fn soft_heatmap_centroid(
    room: &RoomConfig,
    grid: &[f64],
    w: usize,
    h: usize,
    rel_threshold: f64,
) -> Option<(f64, f64, f64)> {
    let max_v = grid.iter().copied().fold(0.0_f64, f64::max);
    if max_v <= 1e-6 {
        return None;
    }
    let cutoff = max_v * rel_threshold;
    let dx = room.width_m / w as f64;
    let dy = room.height_m / h as f64;
    let mut sum_w = 0.0;
    let mut wx = 0.0;
    let mut wy = 0.0;
    for gy in 0..h {
        let py = (gy as f64 + 0.5) * dy;
        for gx in 0..w {
            let v = grid[gy * w + gx];
            if v >= cutoff {
                let w_cell = v - cutoff * 0.5;
                wx += ((gx as f64 + 0.5) * dx) * w_cell;
                wy += py * w_cell;
                sum_w += w_cell;
            }
        }
    }
    if sum_w > 1e-9 {
        Some((wx / sum_w, wy / sum_w, max_v))
    } else {
        None
    }
}

fn extract_spatial_peaks(
    room: &RoomConfig,
    grid: &[f64],
    w: usize,
    h: usize,
    min_sep_m: f64,
) -> Vec<(f64, f64, f64)> {
    let dx = room.width_m / w as f64;
    let dy = room.height_m / h as f64;

    let mut candidates: Vec<(f64, f64, f64)> = Vec::new();
    for gy in 0..h {
        for gx in 0..w {
            let v = grid[gy * w + gx];
            if v < 0.48 {
                continue;
            }
            let mut is_local_max = true;
            for ny in gy.saturating_sub(1)..=(gy + 1).min(h - 1) {
                for nx in gx.saturating_sub(1)..=(gx + 1).min(w - 1) {
                    if grid[ny * w + nx] > v + 1e-9 {
                        is_local_max = false;
                        break;
                    }
                }
                if !is_local_max {
                    break;
                }
            }
            if is_local_max {
                candidates.push(((gx as f64 + 0.5) * dx, (gy as f64 + 0.5) * dy, v));
            }
        }
    }

    candidates.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal));
    let mut selected: Vec<(f64, f64, f64)> = Vec::new();
    for cand in candidates {
        let too_close_or_connected = selected.iter().any(|s| {
            let d = ((s.0 - cand.0).powi(2) + (s.1 - cand.1).powi(2)).sqrt();
            if d < min_sep_m {
                return true;
            }
            // Verify a genuine intensity valley exists between two peaks so 1 broad person doesn't split.
            if cand.2 < 0.52 {
                return true;
            }
            let mut min_along = f64::INFINITY;
            for step in 1..6 {
                let frac = step as f64 / 6.0;
                let sx = s.0 + (cand.0 - s.0) * frac;
                let sy = s.1 + (cand.1 - s.1) * frac;
                let gx = ((sx / dx) - 0.5).round().clamp(0.0, (w - 1) as f64) as usize;
                let gy = ((sy / dy) - 0.5).round().clamp(0.0, (h - 1) as f64) as usize;
                min_along = min_along.min(grid[gy * w + gx]);
            }
            min_along > cand.2 * 0.78
        });
        if !too_close_or_connected {
            selected.push(cand);
        }
    }
    selected
}

fn weighted_centroid(
    room: &RoomConfig,
    active_nodes: &[&NodeHealthSummary],
    idx: usize,
) -> (f64, f64, f64) {
    if active_nodes.is_empty() {
        return (room.width_m * 0.5, room.height_m * 0.5, 0.5);
    }
    let weights = adjusted_loc_weights(active_nodes);
    let mut sum_w = 0.0;
    let mut wx = 0.0;
    let mut wy = 0.0;
    for (i, n) in active_nodes.iter().enumerate() {
        let w = weights[i].max(0.002);
        wx += n.position[0] * w;
        wy += n.position[1] * w;
        sum_w += w;
    }
    let cx = (wx / sum_w).clamp(0.3, room.width_m - 0.3);
    let cy = (wy / sum_w).clamp(0.3, room.height_m - 0.3);
    let offset_x = if idx == 0 { 0.0 } else { (idx as f64) * 0.6 };
    ((cx + offset_x).clamp(0.3, room.width_m - 0.3), cy, 0.7)
}

fn compute_node_complexities(
    nodes: &HashMap<(String, u8), NodeRuntimeState>,
    now_ms: u64,
) -> (f64, f64) {
    let mut total_entropy = 0.0;
    let mut peak_complexity = 0.0_f64;
    let mut active = 0usize;
    for node in nodes.values() {
        if now_ms.saturating_sub(node.last_seen_ms) > NODE_ACTIVE_WINDOW_MS {
            continue;
        }
        if node.subcarrier_variances.len() < 4 {
            continue;
        }
        let sum_var: f64 = node.subcarrier_variances.iter().sum();
        if sum_var <= 1e-6 {
            continue;
        }
        let n = node.subcarrier_variances.len() as f64;
        let entropy: f64 = node
            .subcarrier_variances
            .iter()
            .map(|&v| {
                let p = v / sum_var;
                if p > 1e-9 {
                    -p * p.ln()
                } else {
                    0.0
                }
            })
            .sum::<f64>()
            / n.ln().max(1e-9);
        let motion_scale = (node.smoothed_motion / 0.10).clamp(0.0, 1.0);
        let c = entropy * motion_scale;
        peak_complexity = peak_complexity.max(c);
        total_entropy += c;
        active += 1;
    }
    if active == 0 {
        (0.0, 0.0)
    } else {
        (
            (total_entropy / active as f64).clamp(0.0, 1.0),
            peak_complexity.clamp(0.0, 1.0),
        )
    }
}

#[allow(dead_code)]
fn compute_multi_node_complexity(
    nodes: &HashMap<(String, u8), NodeRuntimeState>,
    now_ms: u64,
) -> f64 {
    compute_node_complexities(nodes, now_ms).0
}

fn combine_node_vitals(
    nodes: &HashMap<(String, u8), NodeRuntimeState>,
    now_ms: u64,
) -> VitalSigns {
    let mut best_br: Option<(f64, f64)> = None;
    let mut best_hr: Option<(f64, f64)> = None;
    let mut best_sq = 0.0_f64;

    for node in nodes.values() {
        if now_ms.saturating_sub(node.last_seen_ms) > NODE_ACTIVE_WINDOW_MS {
            continue;
        }
        let v = &node.latest_vitals;
        if let Some(br) = v.breathing_rate_bpm {
            if best_br.map_or(true, |(_, c)| v.breathing_confidence > c) {
                best_br = Some((br, v.breathing_confidence));
            }
        }
        if let Some(hr) = v.heart_rate_bpm {
            if best_hr.map_or(true, |(_, c)| v.heartbeat_confidence > c) {
                best_hr = Some((hr, v.heartbeat_confidence));
            }
        }
        best_sq = best_sq.max(v.signal_quality);

        if let Some(ref ev) = node.edge_vitals {
            if now_ms.saturating_sub(ev.received_at_ms) <= 4_000 {
                if best_br.is_none() && ev.breathing_rate_bpm >= 6.0 && ev.breathing_rate_bpm <= 35.0
                {
                    best_br = Some((ev.breathing_rate_bpm, 0.55));
                }
                if best_hr.is_none() && ev.heartrate_bpm >= 40.0 && ev.heartrate_bpm <= 160.0 {
                    best_hr = Some((ev.heartrate_bpm, 0.45));
                }
            }
        }
    }

    VitalSigns {
        breathing_rate_bpm: best_br.map(|(v, _)| v),
        heart_rate_bpm: best_hr.map(|(v, _)| v),
        breathing_confidence: best_br.map(|(_, c)| c).unwrap_or(0.0),
        heartbeat_confidence: best_hr.map(|(_, c)| c).unwrap_or(0.0),
        signal_quality: best_sq,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_csi(base: f64, delta: f64, n: usize) -> (Vec<f64>, Vec<f64>) {
        let mut amps = Vec::with_capacity(n);
        let mut phases = Vec::with_capacity(n);
        for i in 0..n {
            amps.push((base + delta * ((i as f64) * 0.35).sin()).max(0.5));
            phases.push(((i as f64) * 0.2).sin());
        }
        (amps, phases)
    }

    #[test]
    fn isolates_three_nodes_without_cross_node_motion_pollution() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let (a1, p1) = synthetic_csi(12.0, 2.0, 56);
        let (a2, p2) = synthetic_csi(35.0, 4.0, 56);
        let (a3, p3) = synthetic_csi(22.0, 1.0, 56);

        // Interleave constant frames across 3 different nodes.
        for step in 0..20u64 {
            let t = 1_000 + step * 150;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -40, -95, &a1, &p1, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -45, -95, &a2, &p2, t + 50);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -48, -95, &a3, &p3, t + 100);
        }

        let snap = analyzer.compute_snapshot(4_100);
        assert_eq!(snap.active_node_count, 3);
        for n in &snap.nodes {
            assert!(n.motion_score < 0.01, "node {} polluted: {}", n.node_id, n.motion_score);
        }
        assert_eq!(snap.person_count, 0);
    }

    #[test]
    fn detects_single_sitting_person_via_baseline_shift_without_overcounting() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        analyzer.start_calibration("empty".into(), 5, 1_000);
        let (empty_a, empty_p) = synthetic_csi(15.0, 1.0, 56);
        for step in 0..40u64 {
            let t = 1_000 + step * 150;
            for (nid, ip) in [(1, "10.0.0.1"), (2, "10.0.0.2"), (3, "10.0.0.3")] {
                analyzer.ingest_csi_frame(ip.into(), ip.into(), nid, -42, -95, &empty_a, &empty_p, t);
            }
        }
        // Complete calibration after 5s.
        let _ = analyzer.compute_snapshot(7_000);

        // Now 1 person sits near Node 1 (static profile shifts on Node 1 & 2, slight breathing).
        let (sit_n1, sit_p) = synthetic_csi(21.0, 4.5, 56);
        let (sit_n2, _) = synthetic_csi(16.5, 1.8, 56);
        for step in 0..25u64 {
            let t = 7_100 + step * 150;
            analyzer.ingest_csi_frame("10.0.0.1".into(), "10.0.0.1".into(), 1, -44, -95, &sit_n1, &sit_p, t);
            analyzer.ingest_csi_frame("10.0.0.2".into(), "10.0.0.2".into(), 2, -45, -95, &sit_n2, &empty_p, t + 50);
            analyzer.ingest_csi_frame("10.0.0.3".into(), "10.0.0.3".into(), 3, -48, -95, &empty_a, &empty_p, t + 100);
        }

        let snap = analyzer.compute_snapshot(11_000);
        assert!(snap.presence, "sitting person should be detected via baseline shift");
        assert_eq!(snap.person_count, 1, "sitting person should not overcount");
        assert_eq!(snap.tracked_persons.len(), 1);
    }

    #[test]
    fn fall_detector_confirms_impact_plus_immobility_and_rejects_walking() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let (quiet_a, quiet_p) = synthetic_csi(18.0, 1.0, 56);

        // Warm-up quiet frames.
        for i in 0..15u64 {
            let t = 1_000 + i * 100;
            analyzer.ingest_csi_frame("10.0.0.1".into(), "10.0.0.1".into(), 1, -40, -95, &quiet_a, &quiet_p, t);
            analyzer.ingest_csi_frame("10.0.0.2".into(), "10.0.0.2".into(), 2, -45, -95, &quiet_a, &quiet_p, t + 30);
        }

        // Case A: Impact spike followed by continuous walking -> NO alert.
        let (spike_a, _) = synthetic_csi(36.0, 12.0, 56);
        analyzer.ingest_csi_frame("10.0.0.1".into(), "10.0.0.1".into(), 1, -42, -95, &spike_a, &quiet_p, 3_000);
        let _ = analyzer.compute_snapshot(3_050);
        for i in 1..=10u64 {
            let (walk_a, _) = synthetic_csi(18.0 + (i % 3) as f64 * 6.0, 5.0, 56);
            analyzer.ingest_csi_frame("10.0.0.1".into(), "10.0.0.1".into(), 1, -42, -95, &walk_a, &quiet_p, 3_000 + i * 250);
            let snap = analyzer.compute_snapshot(3_010 + i * 250);
            assert_ne!(snap.fall.status, "alert", "walking after spike must not alert");
        }

        // Case B: Reset, then real fall impact (edge + server spike) followed by stillness & baseline shift.
        analyzer.ack_fall(10_000);
        for i in 0..10u64 {
            let t = 19_000 + i * 100;
            analyzer.ingest_csi_frame("10.0.0.1".into(), "10.0.0.1".into(), 1, -40, -95, &quiet_a, &quiet_p, t);
            analyzer.ingest_csi_frame("10.0.0.2".into(), "10.0.0.2".into(), 2, -44, -95, &quiet_a, &quiet_p, t + 30);
        }
        let (spike_1, _) = synthetic_csi(22.0, 3.2, 56);
        let (spike_2, _) = synthetic_csi(26.0, 6.2, 56);
        let (spike_3, _) = synthetic_csi(32.0, 11.0, 56);
        analyzer.ingest_csi_frame("10.0.0.1".into(), "10.0.0.1".into(), 1, -43, -95, &spike_1, &quiet_p, 20_400);
        analyzer.ingest_csi_frame("10.0.0.1".into(), "10.0.0.1".into(), 1, -43, -95, &spike_2, &quiet_p, 20_450);
        analyzer.ingest_csi_frame("10.0.0.1".into(), "10.0.0.1".into(), 1, -43, -95, &spike_3, &quiet_p, 20_500);
        analyzer.ingest_edge_vitals(
            "10.0.0.1".into(),
            "10.0.0.1".into(),
            EdgeVitalsInfo {
                node_id: 1,
                presence: true,
                fall_detected: true,
                motion: true,
                breathing_rate_bpm: 16.0,
                heartrate_bpm: 72.0,
                rssi: -43,
                n_persons: 1,
                motion_energy: 9.5,
                presence_score: 5.0,
                timestamp_ms: 20_500,
                received_at_ms: 20_500,
            },
        );
        let _ = analyzer.compute_snapshot(20_600);

        // Post-fall stillness with shifted static baseline (lying on floor).
        let (lying_a, _) = synthetic_csi(25.0, 5.5, 56);
        let mut alerted = false;
        let mut last_snap = None;
        for i in 1..=20u64 {
            let t = 20_600 + i * 200;
            analyzer.ingest_csi_frame("10.0.0.1".into(), "10.0.0.1".into(), 1, -45, -95, &lying_a, &quiet_p, t);
            analyzer.ingest_csi_frame("10.0.0.2".into(), "10.0.0.2".into(), 2, -46, -95, &quiet_a, &quiet_p, t + 20);
            let snap = analyzer.compute_snapshot(t + 40);
            if snap.fall.status == "alert" {
                alerted = true;
                break;
            }
            last_snap = Some(snap);
        }
        assert!(alerted, "impact + stillness + baseline shift must trigger fall alert: {:?}", last_snap.map(|s| (s.fall, s.nodes.iter().map(|n| (n.node_id, n.motion_score)).collect::<Vec<_>>())));
    }

    #[test]
    fn isolates_promiscuous_transmitter_streams_on_same_node() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let (ap_a, ap_p) = synthetic_csi(16.0, 2.0, 64);
        let (laptop_a, laptop_p) = synthetic_csi(28.0, 9.0, 192);
        let (other_64_a, _) = synthetic_csi(10.0, 7.0, 64);

        // Interleave 64-SC @ -47dBm, 64-SC different Tx @ -44dBm, and 192-SC @ -35dBm on Node 3.
        for step in 0..20u64 {
            let t = 1_000 + step * 150;
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:52412".into(), 3, -47, -99, &ap_a, &ap_p, t);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:52412".into(), 3, -44, -99, &other_64_a, &ap_p, t + 25);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:52412".into(), 3, -35, -99, &laptop_a, &laptop_p, t + 50);
        }

        let snap = analyzer.compute_snapshot(4_100);
        assert_eq!(snap.active_node_count, 1);
        assert!(snap.nodes[0].motion_score < 0.02, "substream isolation failed: {}", snap.nodes[0].motion_score);
        assert_ne!(snap.fall.status, "alert");
    }

    #[test]
    fn rejects_spurious_old_firmware_fall_flag_while_sitting() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let (sit_a, sit_p) = synthetic_csi(20.0, 2.0, 192);
        let (sit_b, _) = synthetic_csi(20.5, 2.3, 192);

        for step in 0..30u64 {
            let t = 1_000 + step * 150;
            let a = if step % 2 == 0 { &sit_a } else { &sit_b };
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                analyzer.ingest_csi_frame(
                    ip.into(),
                    format!("{ip}:5005"),
                    nid,
                    -40 - nid as i8,
                    -98,
                    a,
                    &sit_p,
                    t + nid as u64 * 20,
                );
                if step >= 15 {
                    analyzer.ingest_edge_vitals(
                        ip.into(),
                        format!("{ip}:5005"),
                        EdgeVitalsInfo {
                            node_id: nid,
                            presence: true,
                            fall_detected: true,
                            motion: true,
                            breathing_rate_bpm: 18.0,
                            heartrate_bpm: 75.0,
                            rssi: -42,
                            n_persons: 1,
                            motion_energy: 8.6,
                            presence_score: 4.5,
                            timestamp_ms: t as u32,
                            received_at_ms: t,
                        },
                    );
                }
            }
            let snap = analyzer.compute_snapshot(t + 80);
            assert_eq!(snap.fall.status, "normal", "sitting with spurious firmware fall_detected triggered {:?}", snap.fall);
        }
    }

    #[test]
    fn drops_to_zero_when_person_leaves_room_even_with_noise_vitals() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let (empty_a, empty_p) = synthetic_csi(20.0, 2.0, 192);
        let (walk_a, _) = synthetic_csi(25.0, 5.2, 192);

        // Calibrate empty room (0..15s).
        analyzer.start_calibration("empty".into(), 5, 1_000);
        for step in 0..45u64 {
            let t = 1_000 + step * 150;
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -44, -98, &empty_a, &empty_p, t + nid as u64 * 15);
            }
        }
        let cal_snap = analyzer.compute_snapshot(7_800);
        assert_eq!(cal_snap.calibration.nodes_calibrated, 3);

        // Person enters & moves -> count = 1.
        for step in 0..12u64 {
            let t = 8_000 + step * 150;
            let frame = if step % 2 == 0 { &walk_a } else { &empty_a };
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -43, -98, frame, &empty_p, t + nid as u64 * 15);
            }
        }
        let present_snap = analyzer.compute_snapshot(9_900);
        assert!(present_snap.presence);
        assert_eq!(present_snap.person_count, 1);

        // Person leaves -> steady empty baseline again, with 1 node sending noisy edge presence = true.
        let mut final_snap = None;
        for step in 0..60u64 {
            let t = 10_000 + step * 150;
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -44, -98, &empty_a, &empty_p, t + nid as u64 * 15);
            }
            if step % 3 == 0 {
                analyzer.ingest_edge_vitals(
                    "192.168.110.19".into(),
                    "192.168.110.19:5005".into(),
                    EdgeVitalsInfo {
                        node_id: 1,
                        presence: true,
                        fall_detected: false,
                        motion: false,
                        breathing_rate_bpm: 15.0,
                        heartrate_bpm: 72.0,
                        rssi: -44,
                        n_persons: 1,
                        motion_energy: 1.5,
                        presence_score: 2.2,
                        timestamp_ms: t as u32,
                        received_at_ms: t,
                    },
                );
            }
            final_snap = Some(analyzer.compute_snapshot(t + 60));
        }
        let s = final_snap.unwrap();
        assert!(!s.presence, "empty room still held presence=true: nodes={:?}", s.nodes.iter().map(|n| (n.node_id, n.motion_score, n.static_shift, n.activity_score)).collect::<Vec<_>>());
        assert_eq!(s.person_count, 0);
    }

    #[test]
    fn detects_realistic_6hz_fall_with_attenuation_and_posture_change() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let (stand_a, p) = synthetic_csi(22.0, 2.0, 192);
        let (drop1_a, _) = synthetic_csi(18.0, 3.6, 192);
        let (drop2_a, _) = synthetic_csi(15.0, 5.1, 192);
        let (floor_a, _) = synthetic_csi(17.0, 4.6, 192);

        // Standing/walking warm-up at ~6.3 Hz (160ms).
        for step in 0..20u64 {
            let t = 1_000 + step * 160;
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -42, -98, &stand_a, &p, t + nid as u64 * 25);
            }
        }

        // Fall impact over ~480ms (3 frames at ~6.3 Hz) with RSSI drop & shape shift.
        for (k, frame) in [&drop1_a, &drop2_a, &floor_a].iter().enumerate() {
            let t = 4_200 + (k as u64) * 160;
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -48 - k as i8 * 2, -98, frame, &p, t + nid as u64 * 25);
            }
            let _ = analyzer.compute_snapshot(t + 90);
        }

        // Lying motionless on floor for 2.5s.
        let mut alerted = false;
        for step in 0..20u64 {
            let t = 4_700 + step * 160;
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -47, -98, &floor_a, &p, t + nid as u64 * 25);
            }
            let snap = analyzer.compute_snapshot(t + 90);
            if snap.fall.status == "alert" {
                alerted = true;
                assert_eq!(snap.tracked_persons[0].posture_state, "Nằm / Nghi ngờ té ngã");
                break;
            }
        }
        assert!(alerted, "realistic 6.3 Hz fall + stillness on floor must trigger alert");
    }

    #[test]
    fn distinguishes_sitting_standing_and_walking_postures() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let (empty_a, p) = synthetic_csi(20.0, 1.5, 192);
        let (stand_a, _) = synthetic_csi(20.0, 5.2, 192);

        analyzer.start_calibration("empty".into(), 4, 1_000);
        for step in 0..35u64 {
            let t = 1_000 + step * 150;
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -44, -98, &empty_a, &p, t);
            }
        }
        let _ = analyzer.compute_snapshot(6_500);

        // Broad multi-node standing occlusion.
        for step in 0..20u64 {
            let t = 6_600 + step * 150;
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -46, -98, &stand_a, &p, t);
            }
        }
        let stand_snap = analyzer.compute_snapshot(9_700);
        assert_eq!(stand_snap.person_count, 1);
        assert_eq!(stand_snap.tracked_persons[0].posture_state, "Đứng yên");
    }

    #[test]
    fn empty_room_multi_ap_clusters_never_trigger_false_static_shift() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let (ap1, p) = synthetic_csi(16.0, 2.0, 64);
        let (ap2, _) = synthetic_csi(10.0, 6.8, 64);

        analyzer.start_calibration("empty".into(), 4, 1_000);
        for step in 0..35u64 {
            let t = 1_000 + step * 140;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -46, -98, &ap1, &p, t);
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -50, -98, &ap2, &p, t + 40);
        }
        let cal = analyzer.compute_snapshot(5_600);
        assert!(cal.calibration.completed_once);

        // Switching to AP2 after calibration in an empty room must stay at 0 people with static_shift ~ 0.
        for step in 0..15u64 {
            let t = 6_000 + step * 150;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -50, -98, &ap2, &p, t);
        }
        let snap = analyzer.compute_snapshot(8_500);
        assert!(!snap.presence, "switched AP in empty room triggered false presence: {:?}", snap.nodes);
        assert_eq!(snap.person_count, 0);
    }

    #[test]
    fn detects_two_people_across_separated_nodes() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let (base, p) = synthetic_csi(20.0, 1.5, 192);
        let (move_a, _) = synthetic_csi(22.0, 3.6, 192);
        let (move_b, _) = synthetic_csi(19.5, 3.8, 192);

        // Warm-up empty
        for step in 0..20u64 {
            let t = 1_000 + step * 150;
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -44, -98, &base, &p, t);
            }
        }

        // Two separated people moving near Node 1 (desk) and Node 2 (left rear) simultaneously.
        let mut seen_two = false;
        for step in 0..25u64 {
            let t = 4_200 + step * 150;
            let f1 = if step % 2 == 0 { &move_a } else { &base };
            let f2 = if step % 2 == 0 { &move_b } else { &base };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -44, -98, f1, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -46, -98, f2, &p, t + 30);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -45, -98, &base, &p, t + 60);
            let snap = analyzer.compute_snapshot(t + 80);
            if snap.person_count == 2 {
                seen_two = true;
                assert_eq!(snap.tracked_persons.len(), 2);
                break;
            }
        }
        assert!(seen_two, "two separated active people must be counted as 2");
    }

    #[test]
    fn suppresses_agc_gain_glitch_and_focuses_location_inside_3node_triangle() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let (base, p) = synthetic_csi(22.0, 2.0, 192);
        let glitch: Vec<f64> = base.iter().map(|v| v * 6.0).collect();

        for step in 0..25u64 {
            let t = 1_000 + step * 150;
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                let frame = if step == 18 && nid == 1 { &glitch } else { &base };
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -44, -98, frame, &p, t + nid as u64 * 20);
            }
            let snap = analyzer.compute_snapshot(t + 80);
            assert_eq!(snap.fall.status, "normal", "AGC common-mode gain glitch triggered false fall");
            for tp in &snap.tracked_persons {
                // Inside default triangle + margin (~0.4m)
                assert!(tp.y_m >= 0.0 && tp.y_m <= 3.85 && tp.x_m >= 0.2 && tp.x_m <= 4.8);
            }
        }
    }

    #[test]
    fn unseen_ap_switch_shape_jump_stays_zero_when_empty() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let (ap1, p) = synthetic_csi(18.0, 1.5, 64);
        // Unseen router during empty calibration (>40% L2 shape jump)
        let unseen_ap: Vec<f64> = (0..64)
            .map(|i| 12.0 + 9.0 * ((i as f64) * 0.12).cos())
            .collect();

        analyzer.start_calibration("empty".into(), 4, 1_000);
        for step in 0..32u64 {
            let t = 1_000 + step * 140;
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -45, -98, &ap1, &p, t);
            }
        }
        let cal = analyzer.compute_snapshot(5_800);
        assert!(cal.calibration.completed_once);

        for step in 0..20u64 {
            let t = 6_200 + step * 150;
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -48, -98, &unseen_ap, &p, t);
            }
            let snap = analyzer.compute_snapshot(t + 60);
            if step >= 12 {
                assert!(!snap.presence, "unseen AP shape jump kept room present: {:?}", snap.nodes);
                assert_eq!(snap.person_count, 0);
                assert_eq!(snap.fall.status, "normal");
            }
        }
    }

    #[test]
    fn single_moving_person_with_triangle_echo_stays_count_one_and_tracks_position() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let (base, p) = synthetic_csi(20.0, 1.5, 192);
        let (near_move, _) = synthetic_csi(22.0, 4.2, 192);
        let (echo_move, _) = synthetic_csi(20.4, 2.3, 192);

        for step in 0..20u64 {
            let t = 1_000 + step * 150;
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -44, -98, &base, &p, t);
            }
        }

        // One person walking near Node 1 (2.5, 0.4) splashes 30-40% echo onto Nodes 2 & 3.
        let mut last_snap = None;
        for step in 0..25u64 {
            let t = 4_200 + step * 150;
            let f1 = if step % 2 == 0 { &near_move } else { &base };
            let fe = if step % 2 == 0 { &echo_move } else { &base };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -44, -98, f1, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -48, -98, fe, &p, t + 25);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -47, -98, fe, &p, t + 50);
            let snap = analyzer.compute_snapshot(t + 80);
            assert_ne!(snap.person_count, 2, "single person echo overcounted to 2 at step {}", step);
            last_snap = Some(snap);
        }
        let s = last_snap.unwrap();
        assert_eq!(s.person_count, 1);
        let tp = &s.tracked_persons[0];
        // Positioned near Node 1 (y=0.4) rather than pulled past center toward rear nodes (y=3.4).
        assert!(tp.y_m < 1.9, "expected position near Node 1 (y < 1.9), got ({:.2}, {:.2})", tp.x_m, tp.y_m);
    }

    #[test]
    fn distinguishes_idle_sitting_vs_standing_without_ap_shift_bias() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let (empty_a, p) = synthetic_csi(18.0, 1.2, 64);
        let (sit_a, _) = synthetic_csi(21.5, 4.8, 64); // ~11% human static shift near Node 1, zero motion
        let (stand_a, _) = synthetic_csi(21.5, 3.3, 64); // standing sway between stand frames

        analyzer.start_calibration("empty".into(), 4, 1_000);
        for step in 0..32u64 {
            let t = 1_000 + step * 140;
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -44, -98, &empty_a, &p, t);
            }
        }
        let _ = analyzer.compute_snapshot(5_800);

        // Sitting quietly near Node 1 (valid shift, micro motion).
        for step in 0..35u64 {
            let t = 6_200 + step * 150;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -44, -98, &sit_a, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -45, -98, &empty_a, &p, t + 20);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -45, -98, &empty_a, &p, t + 40);
        }
        let sit_snap = analyzer.compute_snapshot(11_600);
        assert_eq!(sit_snap.person_count, 1);
        assert_eq!(sit_snap.tracked_persons[0].posture_state, "Ngồi yên");

        // Standing still with light balance sway (micro-oscillation around ~0.035 motion across nodes).
        let (stand_sway, _) = synthetic_csi(20.5, 2.7, 64);
        let mut stand_snap = None;
        for step in 0..16u64 {
            let t = 12_000 + step * 150;
            let f = if step % 2 == 0 { &stand_a } else { &stand_sway };
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -44, -98, f, &p, t);
            }
            stand_snap = Some(analyzer.compute_snapshot(t + 40));
        }
        let stand_snap = stand_snap.unwrap();
        assert_eq!(stand_snap.person_count, 1);
        assert_eq!(stand_snap.tracked_persons[0].posture_state, "Đứng yên");
    }

    #[test]
    fn sitting_still_with_subtle_shift_and_breathing_never_drops_to_zero() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let (empty_64, p) = synthetic_csi(18.0, 1.2, 64);
        let (empty_192, p192) = synthetic_csi(20.0, 2.4, 192);
        let (empty_192_b, _) = synthetic_csi(21.0, 2.7, 192);

        // Calibrate with both clean 64-sc AP and noisier 192-sc beacon: 64-sc floor must stay low!
        analyzer.start_calibration("empty".into(), 4, 1_000);
        for step in 0..32u64 {
            let t = 1_000 + step * 140;
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -44, -98, &empty_64, &p, t);
                let f192 = if step % 2 == 0 { &empty_192 } else { &empty_192_b };
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -50, -98, f192, &p192, t + 50);
            }
        }
        let _ = analyzer.compute_snapshot(5_800);

        // Person sits calmly in active zone (~4.6% subtle static shift on 64-sc stream + micro chest breath)
        let (sit_breath_a, _) = synthetic_csi(19.6, 2.8, 64);
        let (sit_breath_b, _) = synthetic_csi(19.9, 2.9, 64);
        for step in 0..25u64 {
            let t = 6_200 + step * 150;
            let f1 = if step % 2 == 0 { &sit_breath_a } else { &sit_breath_b };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -44, -98, f1, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -45, -98, &empty_64, &p, t + 20);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -45, -98, &empty_64, &p, t + 40);
            let snap = analyzer.compute_snapshot(t + 60);
            if step >= 4 {
                assert!(snap.presence, "sitting still in zone dropped to 0 at step {}: {:?}", step, snap.nodes);
                assert_eq!(snap.person_count, 1);
            }
        }
    }

    #[test]
    fn tracks_each_node_accurately_and_locks_still_sitting_position() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let (quiet, p) = synthetic_csi(18.0, 1.2, 64);
        let (mild_other, _) = synthetic_csi(18.2, 1.4, 64);
        let (near_node, _) = synthetic_csi(20.0, 3.6, 64);

        // Calibrate quiet 64-sc across all 3 nodes.
        analyzer.start_calibration("empty".into(), 4, 1_000);
        for step in 0..32u64 {
            let t = 1_000 + step * 140;
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -44, -98, &quiet, &p, t);
            }
        }
        let _ = analyzer.compute_snapshot(5_800);

        // Stand near Node 2 (0.6, 3.4) with higher edge energy & local motion at Node 2.
        let mut snap_n2 = None;
        for step in 0..16u64 {
            let t = 6_200 + step * 150;
            let f2 = if step % 2 == 0 { &near_node } else { &quiet };
            let f1 = if step % 2 == 0 { &mild_other } else { &quiet };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -44, -98, f1, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -45, -98, f2, &p, t + 20);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -45, -98, &quiet, &p, t + 40);
            analyzer.ingest_edge_vitals("192.168.110.111".into(), "192.168.110.111:5005".into(), EdgeVitalsInfo {
                node_id: 2, presence: true, fall_detected: false, motion: true,
                breathing_rate_bpm: 16.0, heartrate_bpm: 75.0, rssi: -45, n_persons: 1,
                motion_energy: 18.5, presence_score: 5.0, timestamp_ms: t as u32, received_at_ms: t + 25,
            });
            snap_n2 = Some(analyzer.compute_snapshot(t + 50));
        }
        let s2 = snap_n2.unwrap();
        let tp2 = &s2.tracked_persons[0];
        assert!(tp2.x_m < 1.7 && tp2.y_m > 2.3, "expected position pulled toward Node 2 (0.6, 3.4), got ({:.2}, {:.2})", tp2.x_m, tp2.y_m);

        // Move to Node 3 (4.4, 3.4): position must follow right over to Node 3.
        let mut snap_n3 = None;
        for step in 0..20u64 {
            let t = 9_000 + step * 150;
            let f3 = if step % 2 == 0 { &near_node } else { &quiet };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -44, -98, &quiet, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -45, -98, &quiet, &p, t + 20);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -45, -98, f3, &p, t + 40);
            analyzer.ingest_edge_vitals("192.168.110.34".into(), "192.168.110.34:5005".into(), EdgeVitalsInfo {
                node_id: 3, presence: true, fall_detected: false, motion: true,
                breathing_rate_bpm: 16.0, heartrate_bpm: 75.0, rssi: -45, n_persons: 1,
                motion_energy: 19.0, presence_score: 5.0, timestamp_ms: t as u32, received_at_ms: t + 45,
            });
            snap_n3 = Some(analyzer.compute_snapshot(t + 60));
        }
        let s3 = snap_n3.unwrap();
        let tp3 = &s3.tracked_persons[0];
        assert!(tp3.x_m > 3.1 && tp3.y_m > 2.2, "expected position pulled toward Node 3 (4.4, 3.4), got ({:.2}, {:.2})", tp3.x_m, tp3.y_m);

        // Sit quietly at Node 3 -> coordinates must stay locked without drifting on slight RF shifts.
        let (sit_still_a, _) = synthetic_csi(19.6, 2.5, 64);
        for step in 0..10u64 {
            let t = 12_500 + step * 150;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -44, -98, &quiet, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -45, -98, &quiet, &p, t + 20);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -45, -98, &sit_still_a, &p, t + 40);
        }
        let lock_a = analyzer.compute_snapshot(14_100);
        for step in 0..10u64 {
            let t = 14_200 + step * 150;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -44, -98, &mild_other, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -45, -98, &quiet, &p, t + 20);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -45, -98, &sit_still_a, &p, t + 40);
        }
        let lock_b = analyzer.compute_snapshot(15_800);
        let drift = ((lock_a.tracked_persons[0].x_m - lock_b.tracked_persons[0].x_m).powi(2)
            + (lock_a.tracked_persons[0].y_m - lock_b.tracked_persons[0].y_m).powi(2))
        .sqrt();
        assert!(drift < 0.05, "stationary sitting drifted by {:.3}m", drift);
    }

    #[test]
    fn confirms_single_dominant_node_fall_without_premature_ema_rejection() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let (stand, p) = synthetic_csi(22.0, 2.0, 64);
        let (impact1, _) = synthetic_csi(16.5, 4.4, 64);
        let (impact2, _) = synthetic_csi(14.0, 6.2, 64);
        let (floor, _) = synthetic_csi(17.5, 4.8, 64);

        for step in 0..25u64 {
            let t = 1_000 + step * 160;
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -42, -98, &stand, &p, t + nid as u64 * 20);
            }
        }
        // Single node (Node 3) captures sudden fall shock + immediate stillness on floor.
        for (k, frame) in [&impact1, &impact2, &floor].iter().enumerate() {
            let t = 5_200 + (k as u64) * 160;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -43, -98, &stand, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -44, -98, &stand, &p, t + 20);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -50 - k as i8 * 2, -98, frame, &p, t + 40);
            let _ = analyzer.compute_snapshot(t + 80);
        }
        let mut alerted = false;
        let mut last_fall = None;
        for step in 0..25u64 {
            let t = 5_750 + step * 160;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -43, -98, &stand, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -44, -98, &stand, &p, t + 20);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -52, -98, &floor, &p, t + 40);
            let snap = analyzer.compute_snapshot(t + 80);
            if snap.fall.status == "alert" {
                alerted = true;
                break;
            }
            last_fall = Some(snap.fall);
        }
        assert!(alerted, "single-node dominant real fall with post-impact floor stillness must alert: {:?}", last_fall);
    }

    #[test]
    fn sitting_still_at_node1_rejects_noisy_edge_floor_and_ghost_second_person() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let (quiet, p) = synthetic_csi(18.0, 1.2, 64);
        let (sit_n1, _) = synthetic_csi(21.4, 4.4, 64); // ~10% calibrated static shift at Node 1

        // Empty-room calibration: Node 2 naturally rests at elevated edge energy ~16.8.
        analyzer.start_calibration("empty".into(), 4, 1_000);
        for step in 0..32u64 {
            let t = 1_000 + step * 140;
            for (nid, ip, e) in [
                (1u8, "192.168.110.19", 7.2_f32),
                (2u8, "192.168.110.111", 16.8_f32),
                (3u8, "192.168.110.34", 7.5_f32),
            ] {
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -44, -98, &quiet, &p, t);
                analyzer.ingest_edge_vitals(ip.into(), format!("{ip}:5005"), EdgeVitalsInfo {
                    node_id: nid, presence: false, fall_detected: false, motion: false,
                    breathing_rate_bpm: 0.0, heartrate_bpm: 0.0, rssi: -44, n_persons: 0,
                    motion_energy: e, presence_score: 0.5, timestamp_ms: t as u32, received_at_ms: t + 10,
                });
            }
        }
        let _ = analyzer.compute_snapshot(5_800);

        // One person sits quietly right at Node 1 (x=2.5, y=0.4 in RoomConfig::default) while Node 2 keeps noisy edge 16.8.
        let mut last = None;
        for step in 0..25u64 {
            let t = 6_200 + step * 160;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -44, -98, &sit_n1, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -44, -98, &quiet, &p, t + 20);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -44, -98, &quiet, &p, t + 40);
            analyzer.ingest_edge_vitals("192.168.110.111".into(), "192.168.110.111:5005".into(), EdgeVitalsInfo {
                node_id: 2, presence: false, fall_detected: false, motion: false,
                breathing_rate_bpm: 0.0, heartrate_bpm: 0.0, rssi: -44, n_persons: 0,
                motion_energy: 16.8, presence_score: 0.6, timestamp_ms: t as u32, received_at_ms: t + 25,
            });
            let snap = analyzer.compute_snapshot(t + 60);
            assert!(snap.person_count <= 1, "ghost 2nd person spawned at step {}: {:?}", step, snap.tracked_persons);
            last = Some(snap);
        }
        let s = last.unwrap();
        assert_eq!(s.person_count, 1);
        let tp = &s.tracked_persons[0];
        assert!(tp.y_m < 1.25 && tp.x_m > 1.9 && tp.x_m < 3.1,
            "expected stationary sitting near Node 1 (2.5, 0.4), got ({:.2}, {:.2})", tp.x_m, tp.y_m);
    }

    #[test]
    fn standing_still_at_node_locks_zero_drift_despite_db_and_motion_ripple() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let (quiet, p) = synthetic_csi(18.0, 1.2, 64);
        let (stand_n3_a, _) = synthetic_csi(21.0, 4.4, 64);
        let (stand_n3_b, _) = synthetic_csi(20.6, 4.1, 64);
        let (db_burst_n1, _) = synthetic_csi(22.0, 2.2, 64);

        analyzer.start_calibration("empty".into(), 4, 1_000);
        for step in 0..32u64 {
            let t = 1_000 + step * 140;
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -45, -98, &quiet, &p, t);
            }
        }
        let _ = analyzer.compute_snapshot(5_800);

        // Occupant stands still near Node 3 with subtle sway (~0.07 motion) + strong static shift.
        for step in 0..16u64 {
            let t = 6_200 + step * 150;
            let f3 = if step % 2 == 0 { &stand_n3_a } else { &stand_n3_b };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -46, -98, &quiet, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -46, -98, &quiet, &p, t + 20);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -45, -98, f3, &p, t + 40);
            let _ = analyzer.compute_snapshot(t + 60);
        }
        let anchor = analyzer.compute_snapshot(8_700);
        let ax = anchor.tracked_persons[0].x_m;
        let ay = anchor.tracked_persons[0].y_m;

        // Node 1 emits asymmetric db/motion ripple while occupant stays motionless at Node 3.
        for step in 0..14u64 {
            let t = 8_900 + step * 150;
            let f1 = if step % 3 == 0 { &db_burst_n1 } else { &quiet };
            let f3 = if step % 2 == 0 { &stand_n3_a } else { &stand_n3_b };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -46, -98, f1, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -46, -98, &quiet, &p, t + 20);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -45, -98, f3, &p, t + 40);
            let s = analyzer.compute_snapshot(t + 60);
            let drift = ((s.tracked_persons[0].x_m - ax).powi(2) + (s.tracked_persons[0].y_m - ay).powi(2)).sqrt();
            assert!(drift < 0.05, "stationary standing drifted by {:.3}m at step {}", drift, step);
        }
    }

    #[test]
    fn walking_between_nodes_never_spawns_trailing_ghost_second_person() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let (quiet, p) = synthetic_csi(18.0, 1.2, 64);
        let (walk, _) = synthetic_csi(21.0, 4.0, 64);
        let (trail, _) = synthetic_csi(19.5, 2.7, 64);

        analyzer.start_calibration("empty".into(), 4, 1_000);
        for step in 0..32u64 {
            let t = 1_000 + step * 140;
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -45, -98, &quiet, &p, t);
            }
        }
        let _ = analyzer.compute_snapshot(5_800);

        // Start near Node 1, then walk to Node 2 while Node 1 carries trailing residual motion.
        for step in 0..14u64 {
            let t = 6_200 + step * 150;
            let f1 = if step % 2 == 0 { &walk } else { &quiet };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -44, -98, f1, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -45, -98, &quiet, &p, t + 20);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -46, -98, &quiet, &p, t + 40);
            let s = analyzer.compute_snapshot(t + 60);
            assert!(s.person_count <= 1, "ghost 2nd person while near Node 1 at step {}", step);
        }
        for step in 0..22u64 {
            let t = 8_300 + step * 150;
            let f1 = if step < 10 && step % 2 == 0 { &trail } else { &quiet };
            let f2 = if step % 2 == 0 { &walk } else { &quiet };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -45, -98, f1, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -44, -98, f2, &p, t + 20);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -46, -98, &quiet, &p, t + 40);
            let s = analyzer.compute_snapshot(t + 60);
            assert!(s.person_count <= 1, "ghost 2nd person spawned while walking N1->N2 at step {}", step);
        }
    }

    #[test]
    fn standing_near_node1_overrides_stale_shift_on_other_nodes() {
        let mut rc = RoomConfig::default();
        rc.nodes = vec![
            NodePlacement { node_id: 1, label: "N1".into(), x_m: 1.83, y_m: 0.57, z_m: 1.2 },
            NodePlacement { node_id: 2, label: "N2".into(), x_m: 1.37, y_m: 2.78, z_m: 1.2 },
            NodePlacement { node_id: 3, label: "N3".into(), x_m: 3.53, y_m: 1.98, z_m: 1.2 },
        ];
        let mut analyzer = MultiNodeAnalyzer::new(rc);
        let (empty_a, p) = synthetic_csi(18.0, 1.2, 64);
        let (near_n1_a, _) = synthetic_csi(25.0, 8.5, 64); // very close to N1 -> exceeds 0.42 shape cap so N1 sh=0
        let (near_n1_b, _) = synthetic_csi(17.5, 3.2, 64);
        let (stale_shift_other, _) = synthetic_csi(21.2, 4.4, 64); // ~0.22 stale baseline offset on N2/N3
        let (mild_splash, _) = synthetic_csi(21.0, 4.1, 64);

        analyzer.start_calibration("empty".into(), 4, 1_000);
        for step in 0..32u64 {
            let t = 1_000 + step * 140;
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -45, -98, &empty_a, &p, t);
            }
        }
        let _ = analyzer.compute_snapshot(5_800);

        // User stands right at Node 1 (high motion on N1, stale static_shift on N2 & N3).
        let mut last = None;
        for step in 0..24u64 {
            let t = 6_200 + step * 150;
            let f1 = if step % 2 == 0 { &near_n1_a } else { &near_n1_b };
            let f3 = if step % 2 == 0 { &stale_shift_other } else { &mild_splash };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -44, -98, f1, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -47, -98, &stale_shift_other, &p, t + 20);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -47, -98, f3, &p, t + 40);
            let s = analyzer.compute_snapshot(t + 60);
            assert_eq!(s.person_count, 1, "compact triangle false-split to 2 at step {}", step);
            last = Some(s);
        }
        let s = last.unwrap();
        let tp = &s.tracked_persons[0];
        assert!(tp.y_m < 1.65, "expected dot pulled to Node 1 front sector (y < 1.65), got ({:.2}, {:.2})", tp.x_m, tp.y_m);
    }

    #[test]
    fn stage1_tracks_packet_loss_and_handles_board_reboot_cleanly() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let (amps, p) = synthetic_csi(20.0, 2.0, 64);

        // Send seq 1..=10 cleanly across all 3 nodes, skipping seq 5 and 8 on Node 2 (2 lost out of 10 = 20%).
        for seq in 1..=10u32 {
            let t = 1_000 + (seq as u64) * 75;
            analyzer.ingest_csi_frame_with_seq("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -40, -95, &amps, &p, Some(seq), t);
            analyzer.ingest_csi_frame_with_seq("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -44, -95, &amps, &p, Some(seq), t + 50);
            if seq != 5 && seq != 8 {
                analyzer.ingest_csi_frame_with_seq("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -42, -95, &amps, &p, Some(seq), t + 25);
            }
        }
        let snap = analyzer.compute_snapshot(1_900);
        assert!(snap.stage1.all_three_nodes_online);
        let n1 = snap.nodes.iter().find(|n| n.node_id == 1).unwrap();
        let n2 = snap.nodes.iter().find(|n| n.node_id == 2).unwrap();
        assert_eq!(n1.packets_lost_total, 0);
        assert_eq!(n1.packet_loss_pct, 0.0);
        assert_eq!(n2.packets_lost_total, 2);
        assert!((n2.packet_loss_pct - 20.0).abs() < 0.2, "expected 20.0% loss, got {}", n2.packet_loss_pct);

        // Simulate Node 2 rebooting (seq jumps from 10 back to 1 -> gap > 250 under u32 wrapping -> window resets).
        analyzer.ingest_csi_frame_with_seq("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -42, -95, &amps, &p, Some(1), 2_200);
        let snap2 = analyzer.compute_snapshot(2_250);
        let n2_after = snap2.nodes.iter().find(|n| n.node_id == 2).unwrap();
        assert_eq!(n2_after.packets_lost_total, 2);
        assert_eq!(n2_after.packet_loss_pct, 0.0, "reboot sequence jump must reset window instead of inflating loss");
    }

    #[test]
    fn stage2_syncs_3nodes_into_denoised_normalized_tensor() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let (base1, p) = synthetic_csi(20.0, 4.0, 64);
        let (base2, _) = synthetic_csi(15.0, 3.0, 64);
        let (base3, _) = synthetic_csi(12.0, 2.5, 64);

        // 25 TDM frames (100 ms per cycle, nodes staggered +0/+25/+50 ms) with an isolated Hampel spike on Node 1.
        for step in 0..25u64 {
            let t = 5_000 + step * 100;
            let mut n1 = base1.clone();
            if step == 20 {
                // Single-frame outlier spike on subcarrier 12 must be suppressed by Hampel filter.
                n1[12] = 180.0;
            }
            let seq = (step + 1) as u32;
            analyzer.ingest_csi_frame_with_seq("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -35, -95, &n1, &p, Some(seq), t);
            analyzer.ingest_csi_frame_with_seq("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -40, -95, &base2, &p, Some(seq), t + 25);
            analyzer.ingest_csi_frame_with_seq("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -42, -95, &base3, &p, Some(seq), t + 50);
        }

        let now = 5_000 + 24 * 100 + 60;
        let tensor = analyzer.compute_synced_tensor(now);
        assert_eq!(tensor.shape, [20, 3, 64]);
        assert_eq!(tensor.tensor_norm.len(), 20);
        assert_eq!(tensor.complete_steps, 20);
        assert_eq!(tensor.synced_ratio_pct, 100.0);
        assert!(tensor.max_sync_skew_ms <= 80, "expected <= 80ms TDM skew, got {}", tensor.max_sync_skew_ms);

        // Verify per-node Z-score normalization produces zero-centered bounded values across all 3 nodes.
        let last_step = &tensor.tensor_norm[19];
        for ni in 0..3 {
            let mean = last_step[ni].iter().sum::<f64>() / 64.0;
            assert!(mean.abs() < 0.05, "node {} normalized mean should be ~0, got {}", ni + 1, mean);
            assert!(last_step[ni].iter().all(|v| v.is_finite() && v.abs() <= 5.0));
        }

        // Verify spike on Node 1 step 20 did not blow up denoised output above surrounding amplitude band.
        let snap = analyzer.compute_snapshot(now);
        assert_eq!(snap.stage2_sync.complete_steps, 20);
        assert_eq!(snap.stage2_sync.latest_denoised_amp[0].len(), 64);
        assert!(snap.stage2_sync.latest_denoised_amp[0][12] < 36.0, "Hampel spike filter failed: {}", snap.stage2_sync.latest_denoised_amp[0][12]);
    }

    #[test]
    fn stage1_handles_tdm_decimation_without_false_loss_and_detects_udp_drop() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let (amps, p) = synthetic_csi(20.0, 2.0, 64);

        // Simulate ESP32 TDM decimation + Wi-Fi beacon beat (alternating 50ms/100ms gaps).
        let mut t = 1_000u64;
        for i in 0..20u64 {
            t += if i == 0 { 0 } else if i % 2 == 0 { 50 } else { 100 };
            let seq = (i as u32 + 1) * 4;
            analyzer.ingest_csi_frame_with_seq("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -39, -95, &amps, &p, Some(seq), t);
        }
        let s1 = analyzer.compute_snapshot(t + 40);
        let n1 = s1.nodes.iter().find(|n| n.node_id == 1).unwrap();
        assert_eq!(n1.packets_lost_total, 0, "TDM + beacon beat (50/100ms) must not report false UDP loss");
        assert_eq!(n1.packet_loss_pct, 0.0);

        // Now drop real UDP packets (next packet arrives 210ms later -> missed slot above 165ms threshold).
        analyzer.ingest_csi_frame_with_seq("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -39, -95, &amps, &p, Some(88), t + 210);
        let s2 = analyzer.compute_snapshot(t + 250);
        let n1_after = s2.nodes.iter().find(|n| n.node_id == 1).unwrap();
        assert!(n1_after.packets_lost_total >= 1, "expected >= 1 missed UDP slot when dt=210ms");
        assert!(n1_after.packet_loss_pct > 4.0);
    }

    #[test]
    fn spatial_anchors_lock_node1_and_node3_despite_node2_fresnel_shadowing() {
        let mut cfg = RoomConfig::default();
        cfg.width_m = 5.0;
        cfg.height_m = 4.0;
        cfg.nodes = vec![
            NodePlacement { node_id: 1, label: "N1".into(), x_m: 1.83, y_m: 0.57, z_m: 1.2 },
            NodePlacement { node_id: 2, label: "N2".into(), x_m: 1.37, y_m: 2.78, z_m: 1.2 },
            NodePlacement { node_id: 3, label: "N3".into(), x_m: 3.53, y_m: 1.98, z_m: 1.2 },
        ];
        let mut analyzer = MultiNodeAnalyzer::new(cfg);
        analyzer.persist_calibration_to_disk = false;

        let (base1, phase) = synthetic_csi(20.0, 1.2, 64);
        let (base2, _) = synthetic_csi(16.0, 1.2, 64);
        let (base3, _) = synthetic_csi(18.0, 1.2, 64);

        // Warm empty baseline over full 4s calibration window (duration_secs clamped to [3, 60]).
        analyzer.start_calibration("empty".into(), 4, 1_000);
        for step in 0..34u64 {
            let t = 1_000 + step * 140;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -38, -95, &base1, &phase, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -41, -95, &base2, &phase, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -41, -95, &base3, &phase, t + 30);
        }
        let _ = analyzer.compute_snapshot(6_000);

        // Per-vertex patterns where Node 2 gets stronger Fresnel shadow than the actual vertex when sitting at N1 or N3.
        let (sit_n1_n1, _) = synthetic_csi(21.4, 2.2, 64);
        let (sit_n1_n2, _) = synthetic_csi(20.2, 3.8, 64);
        let (sit_n2_n2, _) = synthetic_csi(19.6, 3.4, 64);
        let (sit_n3_n3, _) = synthetic_csi(19.6, 2.4, 64);
        let (sit_n3_n2, _) = synthetic_csi(19.8, 3.6, 64);

        // Capture Mốc N1 (2s duration, 0s warmup)
        let mut t = 7_000u64;
        analyzer.start_anchor_capture(1, 0, 2, t);
        for step in 0..24u64 {
            t += 100;
            let a1 = if step % 2 == 0 { &sit_n1_n1 } else { &base1 };
            let a2 = if step % 2 == 0 { &sit_n1_n2 } else { &base2 };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -38, -95, a1, &phase, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -41, -95, a2, &phase, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -41, -95, &base3, &phase, t + 30);
            let _ = analyzer.compute_snapshot(t + 40);
        }

        // Capture Mốc N2 (2s duration, 0s warmup in test)
        analyzer.start_anchor_capture(2, 0, 2, t);
        for step in 0..24u64 {
            t += 100;
            let a2 = if step % 2 == 0 { &sit_n2_n2 } else { &base2 };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -38, -95, &base1, &phase, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -41, -95, a2, &phase, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -41, -95, &base3, &phase, t + 30);
            let _ = analyzer.compute_snapshot(t + 40);
        }

        // Capture Mốc N3 (2s duration, 0s warmup in test)
        analyzer.start_anchor_capture(3, 0, 2, t);
        for step in 0..24u64 {
            t += 100;
            let a3 = if step % 2 == 0 { &sit_n3_n3 } else { &base3 };
            let a2 = if step % 2 == 0 { &sit_n3_n2 } else { &base2 };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -38, -95, &base1, &phase, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -41, -95, a2, &phase, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -41, -95, a3, &phase, t + 30);
            let _ = analyzer.compute_snapshot(t + 40);
        }

        let status = analyzer.anchor_status(t + 50);
        assert!(status.active, "expected all 3 spatial anchors active: {:?}", status.anchored_node_ids);
        assert_eq!(status.anchored_node_ids, vec![1, 2, 3]);

        // Sit at Node 1 while Node 2 has strong Fresnel shadow: should lock near Node 1 (y < 1.35)
        for step in 0..28u64 {
            t += 100;
            let a1 = if step % 2 == 0 { &sit_n1_n1 } else { &base1 };
            let a2 = if step % 2 == 0 { &sit_n1_n2 } else { &base2 };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -38, -95, a1, &phase, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -41, -95, a2, &phase, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -41, -95, &base3, &phase, t + 30);
            let _ = analyzer.compute_snapshot(t + 40);
        }
        let snap_n1 = analyzer.compute_snapshot(t + 50);
        assert!(!snap_n1.tracked_persons.is_empty(), "expected tracked person when sitting at Node 1");
        let p1 = &snap_n1.tracked_persons[0];
        assert!(p1.y_m < 1.35, "Node 1 sitting pulled too low toward Node 2! got ({:.2}, {:.2})", p1.x_m, p1.y_m);

        // Sit at Node 3 while Node 2 has Fresnel shadow: should lock near Node 3 (x > 2.65)
        for step in 0..28u64 {
            t += 100;
            let a3 = if step % 2 == 0 { &sit_n3_n3 } else { &base3 };
            let a2 = if step % 2 == 0 { &sit_n3_n2 } else { &base2 };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -38, -95, &base1, &phase, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -41, -95, a2, &phase, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -41, -95, a3, &phase, t + 30);
            let _ = analyzer.compute_snapshot(t + 40);
        }
        let snap_n3 = analyzer.compute_snapshot(t + 50);
        assert!(!snap_n3.tracked_persons.is_empty(), "expected tracked person when sitting at Node 3");
        let p3 = &snap_n3.tracked_persons[0];
        assert!(p3.x_m > 2.65, "Node 3 sitting pulled left toward Node 2! got ({:.2}, {:.2})", p3.x_m, p3.y_m);
    }

    #[test]
    fn overnight_static_shift_drift_on_node2_never_overrides_node1_motion_leader() {
        let mut cfg = RoomConfig::default();
        cfg.width_m = 5.0;
        cfg.height_m = 4.0;
        cfg.nodes = vec![
            NodePlacement { node_id: 1, label: "N1".into(), x_m: 1.83, y_m: 0.57, z_m: 1.2 },
            NodePlacement { node_id: 2, label: "N2".into(), x_m: 1.37, y_m: 2.78, z_m: 1.2 },
            NodePlacement { node_id: 3, label: "N3".into(), x_m: 3.53, y_m: 1.98, z_m: 1.2 },
        ];
        let mk = |nid: u8, pos: [f64; 3], mot: f64, sh: f64, db: f64, edge: f32| NodeHealthSummary {
            node_id: nid,
            source_addr: format!("192.168.110.{nid}:5005"),
            position: pos,
            rssi_dbm: -36.0,
            noise_floor_dbm: -95.0,
            snr_db: 59.0,
            packet_rate_hz: 13.0,
            frames_received: 100,
            last_seen_ms: 10_000,
            age_ms: 20,
            online: true,
            motion_score: mot,
            static_shift: sh,
            activity_score: mot + sh,
            subcarrier_count: 64,
            amplitude: Vec::new(),
            edge_fall_flag: false,
            edge_motion_energy: edge,
            db_motion_energy: db,
            last_sequence: 100,
            packets_lost_total: 0,
            packet_loss_pct: 0.0,
            inter_arrival_jitter_ms: 2.0,
        };

        // Exact live observation from room: sitting at Node 1 while Node 2 has overnight static_shift=0.3716 & db=0.
        let n1 = mk(1, [1.83, 0.57, 1.2], 0.0339, 0.0557, 0.0149, 1.444);
        let n2 = mk(2, [1.37, 2.78, 1.2], 0.0242, 0.3716, 0.0000, 0.838);
        let n3 = mk(3, [3.53, 1.98, 1.2], 0.0248, 0.1516, 0.0000, 0.000);
        let active = [&n1, &n2, &n3];

        // 1. Pure RTI (without any anchors) must favor Node 1 instead of pulling down to Node 2 (y=2.78).
        let (cx, cy, _) = weighted_centroid(&cfg, &active, 0);
        assert!(cy < 1.35, "Pure RTI pulled down toward Node 2 despite Node 1 leading motion+edge+db! got ({:.2}, {:.2})", cx, cy);

        // 2. 15-d drift-resistant signature must stay invariant even if Node 2's static_shift jumps from 0.08 to 0.37!
        let n2_no_drift = mk(2, [1.37, 2.78, 1.2], 0.0242, 0.0800, 0.0000, 0.838);
        let n3_no_drift = mk(3, [3.53, 1.98, 1.2], 0.0248, 0.0600, 0.0000, 0.000);
        let sig_before = MultiNodeAnalyzer::extract_spatial_signature(&[&n1, &n2_no_drift, &n3_no_drift]);
        let sig_after = MultiNodeAnalyzer::extract_spatial_signature(&active);
        let d2: f64 = sig_before.iter().zip(sig_after.iter()).map(|(a, b)| (a - b).powi(2)).sum();
        assert!(d2 < 1e-9, "15-d spatial signature drifted on static_shift change: d2={d2}");
    }

    #[test]
    fn still_sitting_for_long_duration_never_drops_presence_or_jumps_dot() {
        let mut cfg = RoomConfig::default();
        cfg.width_m = 5.0;
        cfg.height_m = 4.0;
        cfg.nodes = vec![
            NodePlacement { node_id: 1, label: "N1".into(), x_m: 1.83, y_m: 0.57, z_m: 1.2 },
            NodePlacement { node_id: 2, label: "N2".into(), x_m: 1.37, y_m: 2.78, z_m: 1.2 },
            NodePlacement { node_id: 3, label: "N3".into(), x_m: 3.53, y_m: 1.98, z_m: 1.2 },
        ];
        let mut analyzer = MultiNodeAnalyzer::new(cfg);
        analyzer.persist_calibration_to_disk = false;

        let (empty1, phase) = synthetic_csi(20.0, 1.2, 64);
        let (empty2, _) = synthetic_csi(16.0, 1.2, 64);
        let (empty3, _) = synthetic_csi(18.0, 1.2, 64);

        analyzer.start_calibration("empty".into(), 4, 1_000);
        for step in 0..34u64 {
            let t = 1_000 + step * 140;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -38, -95, &empty1, &phase, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -41, -95, &empty2, &phase, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -41, -95, &empty3, &phase, t + 30);
        }
        let _ = analyzer.compute_snapshot(6_000);

        // User sits down near Node 1 with realistic calm ~5% body shift & subtle chest ripple for 15s (150 ticks).
        let (sit_still, _) = synthetic_csi(21.4, 3.8, 64);
        let (sit_alt, _) = synthetic_csi(21.2, 3.6, 64);
        let mut init_pos: Option<(f64, f64)> = None;
        for step in 0..150u64 {
            let t = 7_000 + step * 100;
            let f1 = if step % 6 == 0 { &sit_alt } else { &sit_still };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -38, -95, f1, &phase, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -41, -95, &empty2, &phase, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -41, -95, &empty3, &phase, t + 30);
            // Inject an occasional random stray edge blip on Node 3 to test Dead-Still Relocation Guard.
            if step == 80 || step == 81 {
                analyzer.ingest_edge_vitals("192.168.110.34".into(), "192.168.110.34:5005".into(), EdgeVitalsInfo {
                    node_id: 3, presence: true, fall_detected: false, motion: false,
                    breathing_rate_bpm: 15.0, heartrate_bpm: 72.0, rssi: -41, n_persons: 1,
                    motion_energy: 1.6, presence_score: 2.0, timestamp_ms: t as u32, received_at_ms: t + 35,
                });
            }
            let snap = analyzer.compute_snapshot(t + 40);
            if step >= 15 {
                assert!(snap.presence, "long quiet sitting dropped to 0 at step {}", step);
                assert_eq!(snap.person_count, 1);
                let tp = &snap.tracked_persons[0];
                if let Some((px0, py0)) = init_pos {
                    let jump = ((tp.x_m - px0).powi(2) + (tp.y_m - py0).powi(2)).sqrt();
                    assert!(jump < 0.25, "dot jumped {}m while sitting still at step {} ({:.2}, {:.2})", jump, step, tp.x_m, tp.y_m);
                } else {
                    init_pos = Some((tp.x_m, tp.y_m));
                }
            }
        }
    }

    #[test]
    fn single_node_rf_glitch_while_sitting_never_triggers_fall_alert() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let (calm1, p) = synthetic_csi(20.0, 1.5, 64);
        let (calm2, _) = synthetic_csi(16.0, 1.5, 64);
        let (calm3, _) = synthetic_csi(18.0, 1.5, 64);
        // Single noisy spike ONLY on Node 2 (e.g., chair adjustment / AP AGC artifact).
        let (glitch2, _) = synthetic_csi(19.0, 3.8, 64);

        for step in 0..35u64 {
            let t = 1_000 + step * 100;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -38, -95, &calm1, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -41, -95, &calm2, &p, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -41, -95, &calm3, &p, t + 30);
            let _ = analyzer.compute_snapshot(t + 40);
        }

        // Lonely 2-frame glitch on Node 2 ONLY while Node 1 and Node 3 stay completely calm.
        for k in 0..2u64 {
            let t = 5_000 + k * 100;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -38, -95, &calm1, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -41, -95, &glitch2, &p, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -41, -95, &calm3, &p, t + 30);
            let _ = analyzer.compute_snapshot(t + 40);
        }

        for step in 0..25u64 {
            let t = 5_300 + step * 100;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -38, -95, &calm1, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -41, -95, &calm2, &p, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -41, -95, &calm3, &p, t + 30);
            let snap = analyzer.compute_snapshot(t + 40);
            assert_ne!(snap.fall.status, "alert", "lonely Node 2 glitch triggered false fall alert: {:?}", snap.fall);
        }
    }

    #[test]
    fn real_fall_triggers_alert_and_auto_recovers_when_person_stands_up() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let (stand_a, p_calm) = synthetic_csi(22.0, 2.0, 64);
        let p_shock: Vec<f64> = p_calm.iter().enumerate().map(|(k, v)| v + if k % 2 == 0 { 1.4 } else { -1.4 }).collect();
        let (drop1_a, _) = synthetic_csi(18.0, 4.2, 64);
        let (drop2_a, _) = synthetic_csi(15.0, 5.5, 64);
        let (floor_a, _) = synthetic_csi(17.0, 4.8, 64);
        let (walk_recover_a, _) = synthetic_csi(24.0, 5.6, 64);

        let mut t = 1_000u64;
        for _ in 0..32 {
            t += 120;
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -42, -98, &stand_a, &p_calm, t + nid as u64 * 15);
            }
            let _ = analyzer.compute_snapshot(t + 50);
        }

        // Fall impact with multi-node shock & phase jump.
        for (k, frame) in [&drop1_a, &drop2_a, &floor_a].iter().enumerate() {
            t += 120;
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                let ph = if k < 2 { &p_shock } else { &p_calm };
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -49 - k as i8 * 2, -98, frame, ph, t + nid as u64 * 15);
            }
            let _ = analyzer.compute_snapshot(t + 50);
        }

        let mut alerted = false;
        for _ in 0..22 {
            t += 120;
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -47, -98, &floor_a, &p_calm, t + nid as u64 * 15);
            }
            let snap = analyzer.compute_snapshot(t + 50);
            if snap.fall.status == "alert" {
                alerted = true;
                assert!(snap.fall.corroboration_nodes >= 2);
                assert!(snap.fall.impact_component > 0.3);
                break;
            }
        }
        assert!(alerted, "expected multi-node 4-phase fall alert");

        // Keep floor posture for >= 6.5s so Phase 4 auto-recovery window is eligible, then stand up & walk actively.
        for _ in 0..56 {
            t += 120;
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -47, -98, &floor_a, &p_calm, t + nid as u64 * 15);
            }
            let _ = analyzer.compute_snapshot(t + 50);
        }
        let mut recovered = false;
        for step in 0..32u64 {
            t += 120;
            let f = if step % 2 == 0 { &walk_recover_a } else { &stand_a };
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -42, -98, f, &p_calm, t + nid as u64 * 15);
            }
            let snap = analyzer.compute_snapshot(t + 50);
            if snap.fall.status == "normal" && snap.fall.auto_recovered_count >= 1 {
                recovered = true;
                break;
            }
        }
        assert!(recovered, "expected Phase 4 auto-recovery after person gets up and walks");
    }

    #[test]
    fn weak_distant_node3_multipath_spike_never_pulls_calm_node1_occupant() {
        let mut cfg = RoomConfig::default();
        cfg.width_m = 5.0;
        cfg.height_m = 4.0;
        cfg.nodes = vec![
            NodePlacement { node_id: 1, label: "N1".into(), x_m: 1.83, y_m: 0.57, z_m: 1.2 },
            NodePlacement { node_id: 2, label: "N2".into(), x_m: 1.37, y_m: 2.78, z_m: 1.2 },
            NodePlacement { node_id: 3, label: "N3".into(), x_m: 3.53, y_m: 1.98, z_m: 1.2 },
        ];
        let mk = |nid: u8, pos: [f64; 3], mot: f64, sh: f64, db: f64, rssi: f64| NodeHealthSummary {
            node_id: nid,
            source_addr: format!("192.168.110.{nid}:5005"),
            position: pos,
            rssi_dbm: rssi,
            noise_floor_dbm: -95.0,
            snr_db: rssi + 95.0,
            packet_rate_hz: 13.0,
            frames_received: 100,
            last_seen_ms: 10_000,
            age_ms: 20,
            online: true,
            motion_score: mot,
            static_shift: sh,
            activity_score: mot + sh,
            subcarrier_count: 64,
            amplitude: Vec::new(),
            edge_fall_flag: false,
            edge_motion_energy: 0.0,
            db_motion_energy: db,
            last_sequence: 100,
            packets_lost_total: 0,
            packet_loss_pct: 0.0,
            inter_arrival_jitter_ms: 2.0,
        };

        // Live observed asymmetric room telemetry: N1 at -34 dBm, weak distant N3 at -50 dBm spiking.
        let n1 = mk(1, [1.83, 0.57, 1.2], 0.0548, 0.0341, 0.0706, -34.0);
        let n2 = mk(2, [1.37, 2.78, 1.2], 0.0396, 0.0394, 0.0312, -36.0);
        let n3_burst = mk(3, [3.53, 1.98, 1.2], 0.0895, 0.3323, 1.3101, -50.0);
        let (cx, cy, _) = weighted_centroid(&cfg, &[&n1, &n2, &n3_burst], 0);
        assert!(cx < 2.65 && cy < 1.85, "weak -50 dBm Node 3 burst pulled Node 1 occupant over! got ({:.2}, {:.2})", cx, cy);

        // When person genuinely walks over to Node 3 (motion >= 0.16 at N3 while N1/N2 are quiet), N3 still leads cleanly.
        let n1_quiet = mk(1, [1.83, 0.57, 1.2], 0.025, 0.020, 0.0, -34.0);
        let n2_quiet = mk(2, [1.37, 2.78, 1.2], 0.024, 0.020, 0.0, -36.0);
        let n3_active = mk(3, [3.53, 1.98, 1.2], 0.210, 0.180, 1.20, -49.0);
        let (nx, ny, _) = weighted_centroid(&cfg, &[&n1_quiet, &n2_quiet, &n3_active], 0);
        assert!(nx > 2.85 && ny > 1.35, "real occupancy at Node 3 suppressed too hard! got ({:.2}, {:.2})", nx, ny);
    }

    #[test]
    fn standing_up_walking_with_cfo_phase_and_sitting_never_triggers_fall_alert() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let (sit_a, base_p) = synthetic_csi(20.0, 1.8, 64);
        let (walk_a, _) = synthetic_csi(24.0, 6.0, 64);
        let (walk_b, _) = synthetic_csi(18.0, 4.2, 64);
        // Packet-by-packet random CFO offset + SFO linear slope across 64 subcarriers (real ESP32 hardware artifact).
        let mk_cfo_phase = |step: u64| -> Vec<f64> {
            let offset = (step as f64) * 1.17;
            let slope = 0.08 * ((step % 5) as f64 - 2.0);
            base_p
                .iter()
                .enumerate()
                .map(|(k, &v)| ((v + offset + slope * k as f64).sin()).atan2((v + offset + slope * k as f64).cos()))
                .collect()
        };

        let mut t = 1_000u64;
        // 1. Sitting quietly at desk for 4s with linear CFO/SFO phase drift: phase_shock must stay near 0!
        for step in 0..40u64 {
            t += 100;
            let ph = mk_cfo_phase(step);
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -35, -95, &sit_a, &ph, t + nid as u64 * 15);
            }
            let snap = analyzer.compute_snapshot(t + 40);
            if step >= 10 {
                assert!(snap.fall.phase_shock_component < 0.25, "CFO/SFO linear phase drift inflated phase_shock={}", snap.fall.phase_shock_component);
                assert_ne!(snap.fall.status, "alert");
            }
        }

        // 2. Stand up and walk briskly for 6s (`T4->T5` live waveform), then stop and sit down at desk (`T1`).
        for step in 40..100u64 {
            t += 100;
            let ph = mk_cfo_phase(step);
            let f1 = if step % 2 == 0 { &walk_a } else { &walk_b };
            let f2 = if step % 3 == 0 { &walk_a } else { &sit_a };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -37, -95, f1, &ph, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -46, -95, f2, &ph, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -49, -95, &sit_a, &ph, t + 30);
            let snap = analyzer.compute_snapshot(t + 40);
            assert_ne!(snap.fall.status, "alert", "walking fired false fall alert at step {}", step);
        }

        // Stop walking and sit still for 5s -> must NOT latch leftover walking into fake post-fall stillness!
        for step in 100..150u64 {
            t += 100;
            let ph = mk_cfo_phase(step);
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -35, -95, &sit_a, &ph, t + nid as u64 * 15);
            }
            let snap = analyzer.compute_snapshot(t + 40);
            assert_ne!(snap.fall.status, "alert", "stopping after walk triggered false fall alert at step {}: {:?}", step, snap.fall);
        }
    }

    #[test]
    fn real_fall_recording_waveform_triggers_alert() {
        // Reproduces exact physical timeline recorded in data/recordings/train_fall_1795963121.jsonl:
        // Stand calm -> crash with N1 mot surge + edge=23.4 & N2 edge=15.7 -> collapse onto floor (db drops to 0.0)
        // while smoothed_motion EMA slowly settles from ~0.23 -> 0.085 over ~1.5s.
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let (stand_1, p) = synthetic_csi(20.0, 1.5, 64);
        let (stand_2, _) = synthetic_csi(18.0, 1.5, 64);
        let (crash_1, _) = synthetic_csi(15.0, 4.8, 64);
        let (floor_1, _) = synthetic_csi(17.5, 3.6, 64);

        let mut t = 1_000u64;
        for _ in 0..32 {
            t += 100;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -40, -95, &stand_1, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -41, -95, &stand_2, &p, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -43, -95, &stand_2, &p, t + 30);
            let _ = analyzer.compute_snapshot(t + 40);
        }

        // Crash frames (~0.6s) matching train_fall_1795963121 (N1 edge=23.4, N2 edge=15.7).
        for k in 0..6u64 {
            t += 100;
            let f1 = if k % 2 == 0 { &crash_1 } else { &stand_1 };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -46, -95, f1, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -44, -95, &stand_2, &p, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -45, -95, &stand_2, &p, t + 30);
            analyzer.ingest_edge_vitals("192.168.110.19".into(), "192.168.110.19:5005".into(), EdgeVitalsInfo {
                node_id: 1, presence: true, fall_detected: true, motion: true,
                breathing_rate_bpm: 15.0, heartrate_bpm: 75.0, rssi: -46, n_persons: 1,
                motion_energy: 23.4, presence_score: 5.0, timestamp_ms: t as u32, received_at_ms: t,
            });
            analyzer.ingest_edge_vitals("192.168.110.111".into(), "192.168.110.111:5005".into(), EdgeVitalsInfo {
                node_id: 2, presence: true, fall_detected: false, motion: true,
                breathing_rate_bpm: 15.0, heartrate_bpm: 75.0, rssi: -44, n_persons: 1,
                motion_energy: 15.7, presence_score: 4.5, timestamp_ms: t as u32, received_at_ms: t + 15,
            });
            let _ = analyzer.compute_snapshot(t + 40);
        }

        // Immediate stillness on floor for 2.6s (EMA motion still decaying over first ~1.5s while db drops to 0).
        let mut alerted = false;
        let mut last_f = None;
        for _ in 0..26 {
            t += 100;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -48, -95, &floor_1, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -41, -95, &stand_2, &p, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -43, -95, &stand_2, &p, t + 30);
            let snap = analyzer.compute_snapshot(t + 40);
            if snap.fall.status == "alert" {
                alerted = true;
                break;
            }
            last_f = Some(snap.fall);
        }
        assert!(alerted, "real recorded fall waveform failed to trigger alert: {:?}", last_f);
    }

    #[test]
    fn esp32_null_subcarriers_with_cfo_sfo_and_desk_fidget_never_inflates_phase_shock_or_alerts() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let (mut calm1, base_p) = synthetic_csi(23.5, 1.5, 64);
        let (mut calm2, _) = synthetic_csi(24.0, 1.5, 64);
        let (mut calm3, _) = synthetic_csi(22.5, 1.5, 64);
        let (mut shift1, _) = synthetic_csi(21.2, 2.2, 64);
        // Zero out HT-LTF null/DC guard subcarriers [0] and [27..=37] just like live ESP32 hardware.
        for buf in [&mut calm1, &mut calm2, &mut calm3, &mut shift1] {
            buf[0] = 0.0;
            for k in 27..=37 {
                buf[k] = 0.0;
            }
        }
        let mk_esp32_phase = |step: u64, cfo_mult: f64| -> Vec<f64> {
            let cfo = (step as f64) * cfo_mult;
            let sfo = 0.09 * ((step % 7) as f64 - 3.0);
            (0..64)
                .map(|k| {
                    if k == 0 || (27..=37).contains(&k) {
                        0.0
                    } else {
                        let fk = if k >= 38 { k as isize - 64 } else { k as isize } as f64;
                        let v = base_p[k] + cfo + sfo * fk;
                        v.sin().atan2(v.cos())
                    }
                })
                .collect()
        };

        let mut t = 1_000u64;
        for step in 0..36u64 {
            t += 100;
            let p1 = mk_esp32_phase(step, 1.31);
            let p2 = mk_esp32_phase(step, 1.97);
            let p3 = mk_esp32_phase(step, 2.23);
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -35, -99, &calm1, &p1, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -46, -99, &calm2, &p2, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -45, -99, &calm3, &p3, t + 30);
            // Also interleave an unrelated weak stream on Node 1 (-56 dBm) so stream isolation is exercised.
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -56, -99, &shift1, &p3, t + 40);
            let snap = analyzer.compute_snapshot(t + 50);
            if step >= 12 {
                assert!(snap.fall.phase_shock_component < 0.05, "ESP32 null-carrier CFO/SFO inflated phase_shock={} at step {}", snap.fall.phase_shock_component, step);
                assert_ne!(snap.fall.status, "alert");
            }
        }

        // Single slight desk shift/glitch (low db_energy) followed by stillness must never fire fall alert.
        t += 100;
        let ph_shift = mk_esp32_phase(50, 1.31);
        analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -37, -99, &shift1, &ph_shift, t);
        analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -46, -99, &calm2, &ph_shift, t + 15);
        analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -45, -99, &calm3, &ph_shift, t + 30);
        let _ = analyzer.compute_snapshot(t + 50);

        for step in 51..80u64 {
            t += 100;
            let p1 = mk_esp32_phase(step, 1.31);
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -35, -99, &calm1, &p1, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -46, -99, &calm2, &p1, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -45, -99, &calm3, &p1, t + 30);
            let snap = analyzer.compute_snapshot(t + 50);
            assert_ne!(snap.fall.status, "alert", "minor desk shift + stillness triggered false fall alert: {:?}", snap.fall);
        }
    }

    #[test]
    fn lying_still_after_fall_with_noisy_node3_edge_never_cancels_before_countdown() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let (stand_a, p_calm) = synthetic_csi(22.0, 2.0, 64);
        let p_shock: Vec<f64> = p_calm.iter().enumerate().map(|(k, v)| v + if k % 2 == 0 { 1.4 } else { -1.4 }).collect();
        let (drop1_a, _) = synthetic_csi(18.0, 4.2, 64);
        let (drop2_a, _) = synthetic_csi(15.0, 5.5, 64);
        let (floor_a, _) = synthetic_csi(17.0, 4.8, 64);
        let (twitch_a, _) = synthetic_csi(17.8, 4.9, 64);

        let mut t = 1_000u64;
        for _ in 0..32 {
            t += 120;
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -42, -98, &stand_a, &p_calm, t + nid as u64 * 15);
            }
            let _ = analyzer.compute_snapshot(t + 50);
        }

        for (k, frame) in [&drop1_a, &drop2_a, &floor_a].iter().enumerate() {
            t += 120;
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                let ph = if k < 2 { &p_shock } else { &p_calm };
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -49 - k as i8 * 2, -98, frame, ph, t + nid as u64 * 15);
            }
            let _ = analyzer.compute_snapshot(t + 50);
        }

        let mut alerted = false;
        for _ in 0..22 {
            t += 120;
            for (nid, ip) in [(1u8, "192.168.110.19"), (2u8, "192.168.110.111"), (3u8, "192.168.110.34")] {
                analyzer.ingest_csi_frame(ip.into(), format!("{ip}:5005"), nid, -47, -98, &floor_a, &p_calm, t + nid as u64 * 15);
            }
            let snap = analyzer.compute_snapshot(t + 50);
            if snap.fall.status == "alert" {
                alerted = true;
                break;
            }
        }
        assert!(alerted, "expected fall alert before lying stillness test");

        // Lie on floor for 25s (> 20s Telegram countdown) with occasional Node 3 noisy edge=8.5 & slight limb twitch:
        // alert MUST remain active so Telegram escalation completes instead of self-canceling at ~17s!
        for step in 0..250u64 {
            t += 100;
            let n3_frame = if step % 22 == 0 { &twitch_a } else { &floor_a };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -47, -98, &floor_a, &p_calm, t + 10);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -57, -98, &floor_a, &p_calm, t + 25);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -56, -98, n3_frame, &p_calm, t + 40);
            if step % 6 == 0 {
                analyzer.ingest_edge_vitals("192.168.110.34".into(), "192.168.110.34:5005".into(), EdgeVitalsInfo {
                    node_id: 3, presence: true, fall_detected: false, motion: true,
                    breathing_rate_bpm: 15.0, heartrate_bpm: 75.0, rssi: -56, n_persons: 1,
                    motion_energy: 8.5, presence_score: 4.0, timestamp_ms: t as u32, received_at_ms: t + 40,
                });
            }
            let snap = analyzer.compute_snapshot(t + 60);
            assert_eq!(snap.fall.status, "alert", "lying motionless prematurely cleared alert at step {} ({:.1}s): {:?}", step, step as f64 * 0.1, snap.fall);
            assert_eq!(snap.fall.auto_recovered_count, 0);
        }
    }

    #[test]
    fn active_lower_rssi_node2_pulls_dot_into_left_sector() {
        let mut cfg = RoomConfig::default();
        cfg.width_m = 5.0;
        cfg.height_m = 4.0;
        cfg.nodes = vec![
            NodePlacement { node_id: 1, label: "N1".into(), x_m: 1.83, y_m: 0.57, z_m: 1.2 },
            NodePlacement { node_id: 2, label: "N2".into(), x_m: 0.99, y_m: 2.63, z_m: 1.2 },
            NodePlacement { node_id: 3, label: "N3".into(), x_m: 3.03, y_m: 2.90, z_m: 1.2 },
        ];
        let mk = |nid: u8, pos: [f64; 3], rssi: f64, mot: f64, db: f64, edge: f32, sh: f64| NodeHealthSummary {
            node_id: nid,
            source_addr: format!("192.168.110.{nid}:5005"),
            position: pos,
            rssi_dbm: rssi,
            noise_floor_dbm: -99.0,
            snr_db: (rssi + 99.0).max(10.0),
            packet_rate_hz: 12.0,
            frames_received: 500,
            last_seen_ms: 10_000,
            age_ms: 20,
            online: true,
            motion_score: mot,
            static_shift: sh,
            activity_score: mot + sh,
            subcarrier_count: 64,
            amplitude: Vec::new(),
            edge_fall_flag: false,
            edge_motion_energy: edge,
            db_motion_energy: db,
            last_sequence: 100,
            packets_lost_total: 0,
            packet_loss_pct: 0.0,
            inter_arrival_jitter_ms: 5.0,
        };

        // Exact room RSSI gap (-35 vs -57/-56 -> 22 dB gap): person stands/walks at Node 2 (left).
        let n1 = mk(1, [1.83, 0.57, 1.2], -35.0, 0.035, 0.02, 0.2, 0.06);
        let n2 = mk(2, [0.99, 2.63, 1.2], -57.0, 0.185, 1.35, 2.1, 0.34);
        let n3 = mk(3, [3.03, 2.90, 1.2], -56.0, 0.085, 0.40, 1.4, 0.18);
        let (cx, cy, _) = weighted_centroid(&cfg, &[&n1, &n2, &n3], 0);
        assert!(cx < 1.80 && cy > 1.75, "lower-RSSI active Node 2 failed to pull left sector: got ({:.2}, {:.2})", cx, cy);
    }

    #[test]
    fn standing_up_from_node1_and_walking_past_node2_node3_never_triggers_fall_alert() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let (sit_1, p) = synthetic_csi(20.0, 1.5, 64);
        let (sit_2, _) = synthetic_csi(18.0, 1.5, 64);
        let (stand_shift_1, _) = synthetic_csi(17.5, 2.8, 64);
        let (walk_hi, _) = synthetic_csi(23.5, 5.2, 64);
        let (walk_lo, _) = synthetic_csi(18.5, 3.4, 64);

        let mut t = 1_000u64;
        for _ in 0..30 {
            t += 100;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -33, -98, &sit_1, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -46, -98, &sit_2, &p, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -45, -98, &sit_2, &p, t + 30);
            let _ = analyzer.compute_snapshot(t + 50);
        }

        // Stand up at Node 1 (creates Node 1 spike + permanent empty-chair shift) then walk past Node 2 & Node 3
        // so Node 1 goes quiet while Node 2 & Node 3 keep moving!
        for step in 0..45u64 {
            t += 100;
            let f1 = if step < 4 { &walk_hi } else { &stand_shift_1 };
            let f2 = if step >= 4 && step % 2 == 0 { &walk_hi } else { &walk_lo };
            let f3 = if step >= 8 && step % 2 == 1 { &walk_hi } else { &walk_lo };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -34, -98, f1, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -46, -98, f2, &p, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -45, -98, f3, &p, t + 30);
            let snap = analyzer.compute_snapshot(t + 50);
            assert_ne!(snap.fall.status, "alert", "walking across N2/N3 triggered false alert at step {}: {:?}", step, snap.fall);
        }
    }

    #[test]
    fn sitting_still_with_latched_edge_fall_flags_and_desk_stretch_never_triggers_fall_alert() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let (sit_1, p) = synthetic_csi(22.0, 1.5, 64);
        let (sit_2, _) = synthetic_csi(18.0, 1.5, 64);
        let (stretch_1, _) = synthetic_csi(20.6, 2.2, 64);

        let mut t = 1_000u64;
        for step in 0..70u64 {
            t += 100;
            let f1 = if (30..33).contains(&step) { &stretch_1 } else { &sit_1 };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -33, -98, f1, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -46, -98, &sit_2, &p, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -45, -98, &sit_2, &p, t + 30);
            // Match exact live hardware observation: Node 2 & Node 3 send edge_fall_flag=true with low energy while sitting still.
            for (nid, ip, en) in [(2u8, "192.168.110.111", 1.4_f32), (3u8, "192.168.110.34", 3.2_f32)] {
                analyzer.ingest_edge_vitals(ip.into(), format!("{ip}:5005"), EdgeVitalsInfo {
                    node_id: nid, presence: true, fall_detected: true, motion: true,
                    breathing_rate_bpm: 15.0, heartrate_bpm: 72.0, rssi: -45, n_persons: 1,
                    motion_energy: en, presence_score: 2.0, timestamp_ms: t as u32, received_at_ms: t + 35,
                });
            }
            let snap = analyzer.compute_snapshot(t + 50);
            assert_ne!(snap.fall.status, "alert", "sitting with latched edge_fall_flag + stretch falsely alerted at step {}: {:?}", step, snap.fall);
        }
    }

    #[test]
    fn sitting_at_node1_plus_second_person_moving_at_node2_and_node3_detects_two_persons() {
        let mut rc = RoomConfig::default();
        rc.width_m = 5.0;
        rc.height_m = 4.0;
        rc.nodes = vec![
            NodePlacement { node_id: 1, label: "N1".into(), x_m: 1.83, y_m: 0.57, z_m: 1.2 },
            NodePlacement { node_id: 2, label: "N2".into(), x_m: 1.37, y_m: 2.78, z_m: 1.2 },
            NodePlacement { node_id: 3, label: "N3".into(), x_m: 3.53, y_m: 1.98, z_m: 1.2 },
        ];
        let mut analyzer = MultiNodeAnalyzer::new(rc);
        let (empty_a, p) = synthetic_csi(18.0, 1.2, 64);
        let (sit_1a, _) = synthetic_csi(21.1, 4.2, 64); // ~9% calibrated shift at Node 1
        let (sit_1b, _) = synthetic_csi(20.6, 4.0, 64); // living chest breath + minor splash (~0.028 motion)
        let (walk_a, _) = synthetic_csi(23.5, 5.4, 64);
        let (walk_b, _) = synthetic_csi(17.5, 3.0, 64);

        // 1. Calibrate empty room (compact triangle matching live room)
        analyzer.start_calibration("empty".into(), 4, 1_000);
        for step in 0..32u64 {
            let t = 1_000 + step * 140;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -33, -98, &empty_a, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -46, -98, &empty_a, &p, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -46, -98, &empty_a, &p, t + 30);
        }
        let _ = analyzer.compute_snapshot(5_800);

        // 2. Person A sits calmly at Node 1 -> stably tracked as 1 person ("Ngồi yên") near Node 1
        let mut s_one = None;
        for step in 0..20u64 {
            let t = 6_200 + step * 150;
            let f1 = if step % 2 == 0 { &sit_1a } else { &sit_1b };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -33, -98, f1, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -46, -98, &empty_a, &p, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -46, -98, &empty_a, &p, t + 30);
            s_one = Some(analyzer.compute_snapshot(t + 50));
        }
        let s1 = s_one.unwrap();
        assert_eq!(s1.person_count, 1);
        assert!(s1.tracked_persons[0].y_m < 1.25, "Person A should sit near N1 (y<1.25), got ({:.2}, {:.2})", s1.tracked_persons[0].x_m, s1.tracked_persons[0].y_m);

        // 3. Second person walks/moves across Node 2 AND Node 3 while Person A remains seated at Node 1
        let mut s_two = None;
        for step in 0..24u64 {
            let t = 9_500 + step * 150;
            let f1 = if step % 2 == 0 { &sit_1a } else { &sit_1b };
            let f2 = if step % 2 == 0 { &walk_a } else { &walk_b };
            let f3 = if step % 2 == 1 { &walk_a } else { &walk_b };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -33, -98, f1, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -46, -98, f2, &p, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -46, -98, f3, &p, t + 30);
            s_two = Some(analyzer.compute_snapshot(t + 50));
        }
        let s2 = s_two.unwrap();
        assert_eq!(s2.person_count, 2, "expected 2 people (1 seated at N1 + 1 moving across N2/N3), nodes={:?}", s2.nodes);
        assert_eq!(s2.tracked_persons.len(), 2);
        let p_sit = &s2.tracked_persons[0];
        let p_mov = &s2.tracked_persons[1];
        assert!(p_sit.y_m < 1.25, "Person 0 should stay locked at N1 seat (y<1.25), got ({:.2}, {:.2})", p_sit.x_m, p_sit.y_m);
        assert_eq!(p_sit.posture_state, "Ngồi yên");
        assert!(p_mov.y_m > 1.75, "Person 1 should track moving N2/N3 zone (y>1.75), got ({:.2}, {:.2})", p_mov.x_m, p_mov.y_m);
        assert!(
            p_mov.posture_state == "Đang di chuyển" || p_mov.posture_state == "Di chuyển nhanh",
            "expected moving posture for Person 1, got {}",
            p_mov.posture_state
        );
    }

    #[test]
    fn promiscuous_weak_60dbm_packets_never_hijack_strong_node1_rssi_or_dot() {
        let mut rc = RoomConfig::default();
        rc.nodes = vec![
            NodePlacement { node_id: 1, label: "N1".into(), x_m: 1.83, y_m: 0.57, z_m: 1.2 },
            NodePlacement { node_id: 2, label: "N2".into(), x_m: 0.99, y_m: 2.63, z_m: 1.2 },
            NodePlacement { node_id: 3, label: "N3".into(), x_m: 3.03, y_m: 2.90, z_m: 1.2 },
        ];
        let mut analyzer = MultiNodeAnalyzer::new(rc);
        let (quiet, p) = synthetic_csi(20.0, 1.4, 64);
        let (sit_1, _) = synthetic_csi(21.4, 3.0, 64);
        let (weak_neighbor_ap, _) = synthetic_csi(12.0, 5.5, 64);

        analyzer.start_calibration("empty".into(), 4, 1_000);
        for step in 0..32u64 {
            let t = 1_000 + step * 140;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -29, -98, &quiet, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -47, -98, &quiet, &p, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -50, -98, &quiet, &p, t + 30);
        }
        let _ = analyzer.compute_snapshot(5_800);

        // User sits at Node 1 (-29 dBm) while promiscuous -62 dBm packets flood Node 1 even across a 1.3s primary gap.
        let mut t = 6_200u64;
        for _step in 0..20u64 {
            t += 150;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -29, -98, &sit_1, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -47, -98, &quiet, &p, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -50, -98, &quiet, &p, t + 30);
            let _ = analyzer.compute_snapshot(t + 40);
        }
        for step in 0..14u64 {
            t += 100;
            if step == 13 {
                // Strong -29 dBm resumes after 1.3s TDM gap
                analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -29, -98, &sit_1, &p, t);
            } else {
                // Weak neighbor AP frames hit Node 1 continuously at -62 dBm
                analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -62, -98, &weak_neighbor_ap, &p, t);
            }
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -47, -98, &quiet, &p, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -50, -98, &quiet, &p, t + 30);
            let s = analyzer.compute_snapshot(t + 40);
            let n1 = s.nodes.iter().find(|n| n.node_id == 1).unwrap();
            assert!(n1.rssi_dbm > -36.0, "weak -62 dBm promiscuous beacon hijacked Node 1 RSSI ({:.1} dBm) at step {}", n1.rssi_dbm, step);
            assert!(n1.motion_score < 0.08, "promiscuous beacon inflated Node 1 motion to {:.3} at step {}", n1.motion_score, step);
            if let Some(tp) = s.tracked_persons.first() {
                assert!(tp.y_m < 1.25, "Node 1 occupant dragged toward N2/N3: ({:.2}, {:.2})", tp.x_m, tp.y_m);
            }
        }
    }

    #[test]
    fn live_weak_node2_node3_notch_multipath_never_pulls_calm_node1_dot() {
        let mut cfg = RoomConfig::default();
        cfg.width_m = 5.0;
        cfg.height_m = 4.0;
        cfg.nodes = vec![
            NodePlacement { node_id: 1, label: "N1".into(), x_m: 1.83, y_m: 0.57, z_m: 1.2 },
            NodePlacement { node_id: 2, label: "N2".into(), x_m: 0.99, y_m: 2.63, z_m: 1.2 },
            NodePlacement { node_id: 3, label: "N3".into(), x_m: 3.03, y_m: 2.90, z_m: 1.2 },
        ];
        let mk = |nid: u8, pos: [f64; 3], rssi: f64, mot: f64, sh: f64, db: f64, edge: f32| NodeHealthSummary {
            node_id: nid,
            source_addr: format!("192.168.110.{nid}:5005"),
            position: pos,
            rssi_dbm: rssi,
            noise_floor_dbm: -98.0,
            snr_db: rssi + 98.0,
            packet_rate_hz: 13.0,
            frames_received: 200,
            last_seen_ms: 10_000,
            age_ms: 20,
            online: true,
            motion_score: mot,
            static_shift: sh,
            activity_score: mot + sh,
            subcarrier_count: 64,
            amplitude: Vec::new(),
            edge_fall_flag: false,
            edge_motion_energy: edge,
            db_motion_energy: db,
            last_sequence: 100,
            packets_lost_total: 0,
            packet_loss_pct: 0.0,
            inter_arrival_jitter_ms: 4.0,
        };

        // Exact observed live room telemetry while sitting at Node 1 (-30 dBm)
        let n1 = mk(1, [1.83, 0.57, 1.2], -30.0, 0.031, 0.035, 0.0, 0.0);
        let n2 = mk(2, [0.99, 2.63, 1.2], -47.0, 0.031, 0.085, 0.018, 2.11);
        let n3 = mk(3, [3.03, 2.90, 1.2], -50.0, 0.076, 0.348, 0.461, 2.22);
        let (cx, cy, _) = weighted_centroid(&cfg, &[&n1, &n2, &n3], 0);
        assert!(cx < 2.25 && cy < 1.15, "weak -47/-50 dBm Node 2+3 notch noise pulled Node 1 occupant to ({:.2}, {:.2})", cx, cy);

        // Uncorroborated N2 raw motion flicker (db=0.03, edge=0.0) also stays suppressed vs calm Node 1
        let n2_flicker = mk(2, [0.99, 2.63, 1.2], -51.0, 0.122, 0.044, 0.033, 0.0);
        let n3_idle = mk(3, [3.03, 2.90, 1.2], -50.0, 0.039, 0.250, 0.080, 0.0);
        let (fx, fy, _) = weighted_centroid(&cfg, &[&n1, &n2_flicker, &n3_idle], 0);
        assert!(fx < 2.20 && fy < 1.10, "uncorroborated weak -51 dBm N2 flicker pulled Node 1 dot to ({:.2}, {:.2})", fx, fy);

        // Live L5 spike: N3 at -49 dBm (-14.7 dB gap) spikes mot=0.343 while db=0.255 < 0.40 and edge=3.39 < 4.8
        let n1_l5 = mk(1, [1.83, 0.57, 1.2], -34.3, 0.0993, 0.081, 0.1405, 3.67);
        let n2_l5 = mk(2, [0.99, 2.63, 1.2], -39.0, 0.0324, 0.042, 0.0, 0.35);
        let n3_l5 = mk(3, [3.03, 2.90, 1.2], -49.0, 0.3428, 0.2372, 0.2546, 3.39);
        let (lx, ly, _) = weighted_centroid(&cfg, &[&n1_l5, &n2_l5, &n3_l5], 0);
        assert!(lx < 2.25 && ly < 1.20, "weak -49 dBm N3 spike (db=0.25, edge=3.39) pulled desk N1 dot to ({:.2}, {:.2})", lx, ly);

        // Live room bug (2026-12-08): sitting at Node 1 (-31.2 dBm, sh=0.187) while Node 2 (-38.1 dBm, db=0.005)
        // has minor ripple and Node 3 (-52.6 dBm, -21.4 dB gap) bursts with db=1.937, ed=2.52, sh=0.368.
        let n1_desk = mk(1, [1.83, 0.57, 1.2], -31.2, 0.038, 0.187, 0.000, 0.12);
        let n2_idle = mk(2, [0.99, 2.63, 1.2], -38.1, 0.085, 0.100, 0.005, 0.75);
        let n3_fade = mk(3, [3.03, 2.90, 1.2], -52.6, 0.238, 0.368, 1.937, 2.52);
        let (dx, dy, _) = weighted_centroid(&cfg, &[&n1_desk, &n2_idle, &n3_fade], 0);
        assert!(
            dx < 2.25 && dy < 1.35,
            "deep-fade -52.6 dBm N3 burst + calm N2 ripple pulled seated desk N1 dot to ({:.2}, {:.2})",
            dx,
            dy
        );

        // Spatial anchors with a noisy Node 2 anchor signature must not hijack calm seated Node 1 toward Node 2.
        let mut analyzer = MultiNodeAnalyzer::new(cfg.clone());
        analyzer.persist_calibration_to_disk = false;
        analyzer.spatial_anchors.insert(1, SpatialAnchor {
            node_id: 1,
            features: vec![0.58, 0.48, 0.14, 0.52, 1.04, 0.60, 0.39, 0.16, 0.62, -0.28, 0.81, 0.03, 0.85, 0.81, -0.76],
            sample_count: 50,
            updated_at_ms: 1_000,
        });
        analyzer.spatial_anchors.insert(2, SpatialAnchor {
            node_id: 2,
            features: vec![0.17, 0.73, 0.003, 0.31, 0.72, 0.15, 0.05, 0.02, 0.27, 0.001, 1.68, 0.12, 1.12, 2.37, -0.72],
            sample_count: 50,
            updated_at_ms: 1_000,
        });
        analyzer.spatial_anchors.insert(3, SpatialAnchor {
            node_id: 3,
            features: vec![0.36, 0.06, 0.03, 0.40, 0.85, 1.02, 0.18, 0.54, 1.16, -0.56, 0.63, 0.66, 0.58, 0.71, -0.29],
            sample_count: 50,
            updated_at_ms: 1_000,
        });
        let anchor_res = analyzer.predict_spatial_anchor_smoothed(&[&n1_desk, &n2_idle, &n3_fade]);
        assert!(
            anchor_res.map_or(true, |(_, ay, aconf)| aconf < 0.44 || ay < 1.35),
            "deep-fade N3 burst hijacked spatial anchor toward Node 2: {:?}",
            anchor_res
        );

        // Live room regression (2026-12-08 22:11): seated calmly at Node 1 while Node 2 & Node 3
        // carry resting static_shift drift (0.17..0.39) + minor idle dB/edge ripples at 3..8 dB gap.
        let n1_live_a = mk(1, [1.83, 0.57, 1.2], -53.1, 0.044, 0.127, 0.003, 6.58);
        let n2_live_a = mk(2, [0.99, 2.63, 1.2], -56.2, 0.060, 0.170, 0.237, 2.58);
        let n3_live_a = mk(3, [3.03, 2.90, 1.2], -59.8, 0.049, 0.154, 0.025, 1.47);
        let (ax, ay, _) = weighted_centroid(&cfg, &[&n1_live_a, &n2_live_a, &n3_live_a], 0);
        assert!(ax < 2.25 && ay < 1.25, "moderate-gap N2/N3 resting drift pulled Node 1 dot to ({:.2}, {:.2})", ax, ay);

        let n1_live_b = mk(1, [1.83, 0.57, 1.2], -40.9, 0.030, 0.146, 0.000, 4.11);
        let n2_live_b = mk(2, [0.99, 2.63, 1.2], -48.9, 0.059, 0.391, 0.260, 2.28);
        let n3_live_b = mk(3, [3.03, 2.90, 1.2], -37.2, 0.036, 0.378, 0.000, 0.00);
        let (bx, by, _) = weighted_centroid(&cfg, &[&n1_live_b, &n2_live_b, &n3_live_b], 0);
        assert!(bx < 2.35 && by < 1.35, "high idle shift N2(0.39)/N3(0.38) pulled Node 1 dot to ({:.2}, {:.2})", bx, by);

        // Live room regression (N2 m=0.077, db=0.027, sh=0.334 at -43.5 dBm; N3 sh=0.399 at -35.7 dBm)
        let n1_live_c = mk(1, [1.83, 0.57, 1.2], -35.0, 0.062, 0.097, 0.054, 1.50);
        let n2_live_c = mk(2, [0.99, 2.63, 1.2], -43.5, 0.077, 0.334, 0.027, 1.00);
        let n3_live_c = mk(3, [3.03, 2.90, 1.2], -35.7, 0.042, 0.399, 0.000, 0.00);
        let (cx2, cy2, _) = weighted_centroid(&cfg, &[&n1_live_c, &n2_live_c, &n3_live_c], 0);
        assert!(cx2 > 1.35 && cx2 < 2.35 && cy2 < 1.35, "N2 jitter 0.077 + N3 idle drift pulled Node 1 dot to ({:.2}, {:.2})", cx2, cy2);

        // Live room ZUPT escape regression: N3 stronger RSSI (-33.3 dBm, calm) must not freeze dot
        // at N3 while credible N1 (-45.1 dBm, -11.8 dB gap) is actively perturbed (mot=0.326, db=2.883).
        let n1_act = mk(1, [1.83, 0.57, 1.2], -45.16, 0.326, 0.280, 2.883, 2.27);
        let n2_calm = mk(2, [0.99, 2.63, 1.2], -40.33, 0.044, 0.385, 0.042, 1.03);
        let n3_calm = mk(3, [3.03, 2.90, 1.2], -33.31, 0.049, 0.348, 0.000, 0.00);
        let (dx2, dy2, _) = weighted_centroid(&cfg, &[&n1_act, &n2_calm, &n3_calm], 0);
        assert!(dy2 < 1.35, "active Node 1 at -45 dBm should win over calm N2/N3 drift, got ({:.2}, {:.2})", dx2, dy2);
    }

    #[test]
    fn moving_across_n1_center_n2_n3_tracks_direction_smoothly_without_erratic_jumps() {
        let mut cfg = RoomConfig::default();
        cfg.width_m = 5.0;
        cfg.height_m = 4.0;
        cfg.nodes = vec![
            NodePlacement { node_id: 1, label: "N1".into(), x_m: 1.83, y_m: 0.57, z_m: 1.2 },
            NodePlacement { node_id: 2, label: "N2".into(), x_m: 0.99, y_m: 2.63, z_m: 1.2 },
            NodePlacement { node_id: 3, label: "N3".into(), x_m: 3.03, y_m: 2.90, z_m: 1.2 },
        ];
        let mut analyzer = MultiNodeAnalyzer::new(cfg);
        analyzer.persist_calibration_to_disk = false;
        let (empty, p) = synthetic_csi(18.0, 1.2, 64);
        let (sit1, _) = synthetic_csi(21.1, 4.0, 64);
        let (walk_hi, _) = synthetic_csi(23.5, 5.4, 64);
        let (walk_mid, _) = synthetic_csi(19.5, 3.3, 64);

        // 1. Calibrate empty room
        analyzer.start_calibration("empty".into(), 4, 1_000);
        for step in 0..32u64 {
            let t = 1_000 + step * 140;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -34, -98, &empty, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -45, -98, &empty, &p, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -46, -98, &empty, &p, t + 30);
        }
        let _ = analyzer.compute_snapshot(5_800);

        let mut prev_pos: Option<(f64, f64)> = None;
        let mut check_step = |snap: MultiNodeSnapshot, label: &str, require_present: bool| {
            if require_present {
                assert_eq!(snap.person_count, 1, "{} spawned false person_count={}!", label, snap.person_count);
            } else {
                assert!(snap.person_count <= 1, "{} spawned false person_count={}!", label, snap.person_count);
            }
            if let Some(tp) = snap.tracked_persons.first() {
                if let Some((px, py)) = prev_pos {
                    let d = ((tp.x_m - px).powi(2) + (tp.y_m - py).powi(2)).sqrt();
                    assert!(d <= 0.35, "{} jumped erratically by {:.2}m ({:.2},{:.2}) -> ({:.2},{:.2})", label, d, px, py, tp.x_m, tp.y_m);
                }
                prev_pos = Some((tp.x_m, tp.y_m));
            }
        };

        // 2. Sit at Node 1 -> pinned near Node 1
        let mut t = 6_200u64;
        let mut last_n1 = None;
        for step in 0..16u64 {
            t += 120;
            let f1 = if step % 2 == 0 { &sit1 } else { &walk_mid };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -34, -98, f1, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -45, -98, &empty, &p, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -46, -98, &empty, &p, t + 30);
            let s = analyzer.compute_snapshot(t + 40);
            check_step(s.clone(), "sit_n1", step >= 5);
            last_n1 = Some(s);
        }
        let p_n1 = &last_n1.unwrap().tracked_persons[0];
        assert!(p_n1.y_m < 1.30, "expected near N1 (y<1.30), got ({:.2}, {:.2})", p_n1.x_m, p_n1.y_m);

        // 3. Walk to middle of room (all 3 nodes share balanced perturbation) -> must display near center, NOT stuck at N1!
        let mut last_center = None;
        for step in 0..24u64 {
            t += 120;
            let fm = if step % 2 == 0 { &walk_hi } else { &walk_mid };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -38, -98, fm, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -40, -98, fm, &p, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -41, -98, fm, &p, t + 30);
            let s = analyzer.compute_snapshot(t + 40);
            check_step(s.clone(), "center", true);
            last_center = Some(s);
        }
        let p_mid = &last_center.unwrap().tracked_persons[0];
        assert!(
            p_mid.x_m > 1.45 && p_mid.x_m < 2.55 && p_mid.y_m > 1.45 && p_mid.y_m < 2.45,
            "center standing failed to show in room center! got ({:.2}, {:.2})", p_mid.x_m, p_mid.y_m
        );

        // 4. Continue toward Node 2 -> dot must track leftward & rear toward Node 2 (0.99, 2.63)
        let mut last_n2 = None;
        for step in 0..24u64 {
            t += 120;
            let f2 = if step % 2 == 0 { &walk_hi } else { &walk_mid };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -42, -98, &empty, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -41, -98, f2, &p, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -46, -98, &empty, &p, t + 30);
            let s = analyzer.compute_snapshot(t + 40);
            check_step(s.clone(), "walk_n2", true);
            last_n2 = Some(s);
        }
        let p_n2 = &last_n2.unwrap().tracked_persons[0];
        assert!(p_n2.x_m < 1.85 && p_n2.y_m > 1.90, "expected movement toward N2 (x<1.85, y>1.90), got ({:.2}, {:.2})", p_n2.x_m, p_n2.y_m);
    }

    #[test]
    fn weak_single_node_n3_6db_edge_spike_never_spawns_ghost_second_person() {
        let mut cfg = RoomConfig::default();
        cfg.nodes = vec![
            NodePlacement { node_id: 1, label: "N1".into(), x_m: 1.83, y_m: 0.57, z_m: 1.2 },
            NodePlacement { node_id: 2, label: "N2".into(), x_m: 0.99, y_m: 2.63, z_m: 1.2 },
            NodePlacement { node_id: 3, label: "N3".into(), x_m: 3.03, y_m: 2.90, z_m: 1.2 },
        ];
        let mut analyzer = MultiNodeAnalyzer::new(cfg);
        analyzer.persist_calibration_to_disk = false;
        let (empty, p) = synthetic_csi(18.0, 1.2, 64);
        let (sit1, _) = synthetic_csi(21.1, 4.0, 64);
        let (n3_burst_a, _) = synthetic_csi(21.5, 4.4, 64);
        let (n3_burst_b, _) = synthetic_csi(19.0, 2.2, 64);

        analyzer.start_calibration("empty".into(), 4, 1_000);
        for step in 0..32u64 {
            let t = 1_000 + step * 140;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -33, -98, &empty, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -49, -98, &empty, &p, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -51, -98, &empty, &p, t + 30);
        }
        let _ = analyzer.compute_snapshot(5_800);

        // User sits alone at Node 1 (-33 dBm) while weak -52 dBm Node 3 emits noisy bursts + edge=6.5 and Node 2 stays quiet.
        let mut t = 6_200u64;
        for step in 0..40u64 {
            t += 120;
            let f3 = if step >= 15 && step % 2 == 0 { &n3_burst_a } else if step >= 15 { &n3_burst_b } else { &empty };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -33, -98, &sit1, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -50, -98, &empty, &p, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -52, -98, f3, &p, t + 30);
            if step >= 15 {
                analyzer.ingest_edge_vitals("192.168.110.34".into(), "192.168.110.34:5005".into(), EdgeVitalsInfo {
                    node_id: 3, presence: true, fall_detected: false, motion: true,
                    breathing_rate_bpm: 16.0, heartrate_bpm: 75.0, rssi: -52, n_persons: 1,
                    motion_energy: 6.53, presence_score: 4.0, timestamp_ms: t as u32, received_at_ms: t + 35,
                });
            }
            let s = analyzer.compute_snapshot(t + 40);
            if step >= 5 {
                assert_eq!(s.person_count, 1, "weak single-node N3 spike spawned count={} at step {}", s.person_count, step);
            } else {
                assert!(s.person_count <= 1, "weak single-node N3 spike spawned ghost 2nd person at step {}", step);
            }
        }
    }

    #[test]
    fn walking_out_of_calibrated_room_after_impact_cancels_and_never_alerts() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        analyzer.persist_calibration_to_disk = false;
        let (empty, p) = synthetic_csi(18.0, 1.2, 64);
        let (walk_a, _) = synthetic_csi(25.0, 6.2, 64);
        let (door_spike, _) = synthetic_csi(33.0, 11.5, 64);

        analyzer.start_calibration("empty".into(), 4, 1_000);
        for step in 0..32u64 {
            let t = 1_000 + step * 140;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -36, -98, &empty, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -45, -98, &empty, &p, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -46, -98, &empty, &p, t + 30);
        }
        let _ = analyzer.compute_snapshot(5_800);

        // User walks toward door and emits an exit spike, then leaves the room completely empty.
        let mut t = 6_200u64;
        for step in 0..8u64 {
            t += 100;
            let f = if step >= 5 { &door_spike } else { &walk_a };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -39, -98, f, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -45, -98, f, &p, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -46, -98, f, &p, t + 30);
            let snap = analyzer.compute_snapshot(t + 40);
            assert_ne!(snap.fall.status, "alert", "walking to door alerted early at step {}", step);
        }

        // Room is now completely empty -> fall monitoring MUST cancel and never alert.
        for step in 0..45u64 {
            t += 100;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -36, -98, &empty, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -45, -98, &empty, &p, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -46, -98, &empty, &p, t + 30);
            let snap = analyzer.compute_snapshot(t + 40);
            assert_ne!(snap.fall.status, "alert", "leaving room empty triggered false fall alert at step {}: {:?}", step, snap.fall);
        }
    }

    #[test]
    fn tripping_and_falling_while_walking_with_rssi_drop_triggers_fall_alert() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        analyzer.persist_calibration_to_disk = false;
        let (empty, p_calm) = synthetic_csi(18.0, 1.2, 64);
        let (walk_a, _) = synthetic_csi(20.5, 3.0, 64);
        let (walk_b, _) = synthetic_csi(21.2, 3.4, 64);
        let (crash1, _) = synthetic_csi(29.0, 8.8, 64);
        let (crash2, _) = synthetic_csi(34.0, 12.0, 64);
        let (floor_a, _) = synthetic_csi(14.5, 4.5, 64);
        let p_shock: Vec<f64> = p_calm.iter().enumerate().map(|(k, v)| v + if k % 2 == 0 { 1.45 } else { -1.45 }).collect();

        analyzer.start_calibration("empty".into(), 4, 1_000);
        for step in 0..32u64 {
            let t = 1_000 + step * 140;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -36, -98, &empty, &p_calm, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -45, -98, &empty, &p_calm, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -46, -98, &empty, &p_calm, t + 30);
        }
        let _ = analyzer.compute_snapshot(5_800);

        // Steady walking across room (~1.5s) arms walking shield.
        let mut t = 6_000u64;
        for step in 0..15u64 {
            t += 100;
            let fw = if step % 2 == 0 { &walk_a } else { &walk_b };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -38, -98, fw, &p_calm, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -45, -98, fw, &p_calm, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -46, -98, fw, &p_calm, t + 30);
            let _ = analyzer.compute_snapshot(t + 40);
        }

        // Trip & crash hard onto floor with RSSI occlusion (-38 -> -56 dBm) + phase shock.
        for (k, fc) in [&crash1, &crash2, &floor_a].iter().enumerate() {
            t += 100;
            let ph = if k < 2 { &p_shock } else { &p_calm };
            let rssi_drop = -48 - (k as i8) * 4;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, rssi_drop, -98, fc, ph, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -49 - (k as i8) * 3, -98, fc, ph, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -50 - (k as i8) * 2, -98, fc, ph, t + 30);
            let _ = analyzer.compute_snapshot(t + 40);
        }

        // Lying motionless on floor inside room across RSSI shift.
        let mut alerted = false;
        let mut last_snap = None;
        for _ in 0..32u64 {
            t += 100;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -56, -98, &floor_a, &p_calm, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -55, -98, &floor_a, &p_calm, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -54, -98, &floor_a, &p_calm, t + 30);
            let snap = analyzer.compute_snapshot(t + 40);
            if snap.fall.status == "alert" {
                alerted = true;
                break;
            }
            last_snap = Some(snap);
        }
        assert!(alerted, "tripping/falling while walking with RSSI shift failed to trigger alert: {:?}", last_snap.map(|s| s.fall));
    }

    #[test]
    fn sitting_calm_at_strong_node1_with_distant_weak_node2_noise_never_triggers_fall() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        analyzer.persist_calibration_to_disk = false;
        let (empty, p) = synthetic_csi(18.0, 1.2, 64);
        let (sit1, _) = synthetic_csi(20.5, 2.2, 64);
        let (glitch_a, _) = synthetic_csi(25.0, 6.0, 64);
        let (glitch_b, _) = synthetic_csi(14.0, 1.8, 64);

        analyzer.start_calibration("empty".into(), 4, 1_000);
        for step in 0..32u64 {
            let t = 1_000 + step * 140;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -29, -98, &empty, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -47, -98, &empty, &p, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -49, -98, &empty, &p, t + 30);
        }
        let _ = analyzer.compute_snapshot(5_800);

        let mut t = 6_200u64;
        for step in 0..60u64 {
            t += 100;
            let f2 = if (10..=15).contains(&step) && step % 2 == 0 {
                &glitch_a
            } else if (10..=15).contains(&step) {
                &glitch_b
            } else {
                &empty
            };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -29, -98, &sit1, &p, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -47, -98, f2, &p, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -49, -98, &empty, &p, t + 30);
            if (10..=16).contains(&step) {
                analyzer.ingest_edge_vitals("192.168.110.111".into(), "192.168.110.111:5005".into(), EdgeVitalsInfo {
                    node_id: 2, presence: true, fall_detected: true, motion: true,
                    breathing_rate_bpm: 16.0, heartrate_bpm: 75.0, rssi: -47, n_persons: 1,
                    motion_energy: 3.5, presence_score: 3.0, timestamp_ms: t as u32, received_at_ms: t + 20,
                });
            }
            let snap = analyzer.compute_snapshot(t + 40);
            assert_ne!(snap.fall.status, "alert", "distant weak N2 glitch while N1 calm fired false fall alert at step {}: {:?}", step, snap.fall);
        }
    }

    #[test]
    fn fall_confidence_is_reduced_when_node_is_offline() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        analyzer.persist_calibration_to_disk = false;
        let (empty, p_calm) = synthetic_csi(18.0, 1.2, 64);
        let (stand, _) = synthetic_csi(20.0, 2.0, 64);
        let (crash_hi, p_shock) = synthetic_csi(33.0, 9.0, 64);
        let (crash_lo, _) = synthetic_csi(11.0, 1.0, 64);
        let (floor_a, _) = synthetic_csi(15.2, 3.6, 64);

        // Calibrate with 3 nodes online, then drop Node 3 before the fall occurs.
        analyzer.start_calibration("empty".into(), 4, 1_000);
        for step in 0..32u64 {
            let t = 1_000 + step * 140;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -45, -98, &empty, &p_calm, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -46, -98, &empty, &p_calm, t + 15);
            analyzer.ingest_csi_frame("192.168.110.34".into(), "192.168.110.34:5005".into(), 3, -47, -98, &empty, &p_calm, t + 30);
        }
        let _ = analyzer.compute_snapshot(5_800);

        // Let Node 3 go offline (> NODE_ACTIVE_WINDOW_MS) while Node 1 & Node 2 stay online.
        let mut t = 12_000u64;
        for _ in 0..25u64 {
            t += 100;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -45, -98, &stand, &p_calm, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -46, -98, &stand, &p_calm, t + 15);
            let _ = analyzer.compute_snapshot(t + 30);
        }

        // Sharp impact burst on Node 1 & Node 2.
        for step in 0..6u64 {
            t += 100;
            let amp = if step % 2 == 0 { &crash_hi } else { &crash_lo };
            let ph = if step % 2 == 0 { &p_shock } else { &p_calm };
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -52, -98, amp, ph, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -53, -98, amp, ph, t + 15);
            let _ = analyzer.compute_snapshot(t + 30);
        }

        // Floor stillness on 2/3 nodes -> triggers alert with degraded confidence.
        let mut alert_snap = None;
        for _ in 0..32u64 {
            t += 100;
            analyzer.ingest_csi_frame("192.168.110.19".into(), "192.168.110.19:5005".into(), 1, -55, -98, &floor_a, &p_calm, t);
            analyzer.ingest_csi_frame("192.168.110.111".into(), "192.168.110.111:5005".into(), 2, -56, -98, &floor_a, &p_calm, t + 15);
            let snap = analyzer.compute_snapshot(t + 30);
            if snap.fall.status == "alert" {
                alert_snap = Some(snap);
                break;
            }
        }
        let snap = alert_snap.expect("fall alert should still trigger with 2/3 nodes online");
        assert_eq!(snap.fall.online_nodes, 2);
        assert_eq!(snap.fall.expected_nodes, 3);
        assert!((snap.fall.node_coverage_factor - 0.78).abs() < 1e-6);
        assert!(
            snap.fall.confidence <= 0.78,
            "2/3 node confidence must be penalized (got {})",
            snap.fall.confidence
        );
        assert!(
            snap.fall.confidence < snap.fall.raw_confidence,
            "penalized confidence ({}) should be strictly below raw confidence ({})",
            snap.fall.confidence,
            snap.fall.raw_confidence
        );
        assert!(
            snap.fall.reason.contains("2/3 node"),
            "reason should note degraded node count: {}",
            snap.fall.reason
        );
    }

    #[test]
    fn false_positive_can_be_undone_cleanly() {
        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        analyzer.persist_calibration_to_disk = false;

        let initial = analyzer.compute_snapshot(1_000).fall;
        assert_eq!(initial.false_positives_logged, 0);
        assert!((initial.sensitivity_scale - 1.0).abs() < 1e-6);
        assert!(!initial.can_undo_false_positive);

        analyzer.report_fall_false_positive(2_000);
        let after_fp = analyzer.compute_snapshot(2_100).fall;
        assert_eq!(after_fp.false_positives_logged, 1);
        assert!((after_fp.sensitivity_scale - 1.04).abs() < 1e-6);
        assert!(after_fp.can_undo_false_positive);

        assert!(analyzer.undo_fall_false_positive());
        let after_undo = analyzer.compute_snapshot(2_200).fall;
        assert_eq!(after_undo.false_positives_logged, 0);
        assert!((after_undo.sensitivity_scale - 1.0).abs() < 1e-6);
        assert!(!after_undo.can_undo_false_positive);

        // Second undo must be a no-op returning false.
        assert!(!analyzer.undo_fall_false_positive());
    }

    #[test]
    fn fall_reason_matches_actual_active_phase_components() {
        let mut engine = FallEngine::new();
        engine.impact_component = 0.98;
        engine.phase_shock_component = 0.0;
        engine.stillness_component = 1.0;
        engine.posture_shift_component = 0.85;
        let summary_no_shock = engine.format_active_phase_summary();
        assert!(
            !summary_no_shock.contains("sốc pha"),
            "must not claim phase shock when phase_shock_component=0%: {summary_no_shock}"
        );
        assert!(summary_no_shock.contains("va chạm 98%"), "{summary_no_shock}");
        assert!(summary_no_shock.contains("bất động 100%"), "{summary_no_shock}");
        assert!(summary_no_shock.contains("đổi tư thế 85%"), "{summary_no_shock}");

        engine.phase_shock_component = 0.62;
        let summary_with_shock = engine.format_active_phase_summary();
        assert!(
            summary_with_shock.contains("sốc pha 62%"),
            "must include phase shock when active: {summary_with_shock}"
        );
    }

    #[test]
    fn fall_params_and_sensitivity_scale_persist_across_restarts() {
        let dir = tempfile::tempdir().expect("tempdir");
        let params_path = dir.path().join("fall_params.json");

        let mut analyzer = MultiNodeAnalyzer::new(RoomConfig::default());
        let mut custom = FallTuningParams::default();
        custom.impact_thresh = 0.084;
        custom.min_still_frames = 5;
        custom.room_walk_shield_ticks = 6;
        custom.sensitivity_scale = 1.05;
        analyzer.set_fall_params(custom.clone(), 1.05);
        analyzer.report_fall_false_positive(5_000);
        let before = analyzer.compute_snapshot(5_100).fall;
        assert_eq!(before.false_positives_logged, 1);
        assert!((before.sensitivity_scale - (1.05 * 1.04)).abs() < 1e-6);
        analyzer.save_fall_params_to_path(&params_path).expect("save fall_params");

        // Simulate clean server restart reading saved fall_params.json back into fresh analyzer.
        let mut restarted = MultiNodeAnalyzer::new(RoomConfig::default());
        assert!(restarted.load_fall_params_from_path(&params_path));
        let after = restarted.compute_snapshot(6_000).fall;
        assert_eq!(after.false_positives_logged, 1);
        assert!((after.sensitivity_scale - before.sensitivity_scale).abs() < 1e-6);
        let exported = restarted.export_fall_params_file();
        assert!((exported.params.impact_thresh - 0.084).abs() < 1e-6);
        assert_eq!(exported.params.min_still_frames, 5);
        assert_eq!(exported.params.room_walk_shield_ticks, 6);
        assert!((exported.tuned_baseline_scale - 1.05).abs() < 1e-6);

        // Reset restores tuned_baseline_scale (1.05), not hardcoded 1.00.
        restarted.reset_fall(7_000);
        let after_reset = restarted.compute_snapshot(7_100).fall;
        assert_eq!(after_reset.false_positives_logged, 0);
        assert!((after_reset.sensitivity_scale - 1.05).abs() < 1e-6);
    }

    #[test]
    fn stale_pre_cancel_peak_never_rearms_fall_after_walk_cancellation() {
        let mut engine = FallEngine::new();
        let make_node = |node_id: u8, now_ms: u64, last_peak_ms: u64, short_motion: f64, db_motion_energy: f64, peak_m: f64, peak_j: f64, peak_db: f64| FallNodeInput {
            key: (format!("192.168.1.{node_id}"), node_id),
            node_id,
            last_seen_ms: now_ms,
            frames_received: 60,
            rssi_dbm: -38.0,
            snr_db: 57.0,
            dom_stream_id: 1,
            raw_motion: short_motion * 0.7,
            smoothed_motion: short_motion * 0.8,
            short_motion,
            calibrated_noise_floor: Some(0.025),
            baseline_motion: 0.025,
            db_motion_energy,
            impact_jerk: if now_ms == last_peak_ms { peak_j } else { 0.01 },
            peak_motion_1s: peak_m,
            peak_jerk_1s: peak_j,
            peak_energy_spike_1s: 0.20,
            peak_db_energy_1s: peak_db,
            last_rssi_spike_db: 0.5,
            last_peak_ms,
            inst_phase_shock: 0.0,
            edge_vitals: None,
            has_baseline_amp: true,
            amp_ema: vec![20.0; 16],
            fallback_pre_amp: Some(vec![20.0; 16]),
        };

        // Strong impact peak at t = 6_900 ms arms monitoring.
        let peak_inputs = vec![
            make_node(1, 6_900, 6_900, 0.25, 1.4, 0.34, 0.14, 1.8),
            make_node(2, 6_900, 6_800, 0.09, 0.4, 0.14, 0.04, 0.5),
            make_node(3, 6_900, 6_800, 0.08, 0.35, 0.12, 0.03, 0.4),
        ];
        let snap1 = engine.update_from_inputs(&peak_inputs, Some("Zone".to_string()), true, 6_900);
        assert_eq!(snap1.phase, "post_fall_observation");

        // Sustained walking across global_walk_cancel_ms (~2.3s later -> 9_200..9_700) cancels monitoring.
        let mut t = 7_500;
        let mut saw_cancel = false;
        while t <= 9_900 {
            t += 100;
            // Held peak timestamp was refreshed at 9_200 BEFORE cancellation at ~9_700.
            let held_peak_ts = 9_200;
            let walk_inputs = vec![
                make_node(1, t, held_peak_ts, 0.12, 0.45, 0.32, 0.13, 1.5),
                make_node(2, t, 6_800, 0.10, 0.38, 0.14, 0.04, 0.4),
                make_node(3, t, 6_800, 0.09, 0.32, 0.12, 0.03, 0.3),
            ];
            let s = engine.update_from_inputs(&walk_inputs, Some("Zone".to_string()), true, t);
            if s.reason.contains("hủy theo dõi") {
                saw_cancel = true;
            }
            if saw_cancel && t > 9_700 {
                assert_eq!(
                    s.phase, "idle",
                    "stale peak from t={held_peak_ts} must not re-arm fall monitoring at t={t}"
                );
                assert_ne!(s.status, "alert");
            }
        }
        assert!(saw_cancel, "expected global room walking cancellation");
    }
}
