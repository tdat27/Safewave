//! Stage 3 ML Pipeline: Synchronized 3-Node Dataset Collector, Random Forest
//! Person Counter (0..3), and Zone Classifier (empty / desk / center / rear).

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::time::Instant;

use serde::{Deserialize, Serialize};

pub const STAGE3_FEATURE_DIM: usize = 42;
pub const STAGE3_DATASET_PATH: &str = "data/stage3_dataset/samples.jsonl";
pub const STAGE3_MODEL_PATH: &str = "data/models/stage3_rf_bundle.json";

pub const COUNT_LABELS: [&str; 4] = ["0", "1", "2", "3"];
pub const ZONE_LABELS: [&str; 4] = ["empty", "desk", "center", "rear"];

/// Human-friendly Vietnamese names for the 4 room zones.
pub fn zone_display_name(zone_id: &str) -> &'static str {
    match zone_id {
        "empty" => "Phòng trống",
        "desk" => "Khu bàn máy",
        "center" => "Trung tâm phòng",
        "rear" => "Khu phía sau",
        _ => "Không xác định",
    }
}

/// Normalize user/UI zone input into canonical Stage 3 zone IDs.
pub fn canonical_zone_id(raw: &str) -> String {
    let trimmed = raw.trim().to_lowercase();
    match trimmed.as_str() {
        "empty" | "none" | "absent" | "phòng trống" | "phong trong" => "empty".into(),
        "desk" | "khu bàn máy" | "khu ban may" | "node1" => "desk".into(),
        "center" | "trung tâm phòng" | "trung tam phong" => "center".into(),
        "rear" | "khu phía sau" | "khu phia sau" | "back" => "rear".into(),
        _ => "center".into(),
    }
}

/// Feature names matching the 42-dimensional vector returned by `extract_stage3_features`.
pub fn feature_names() -> Vec<String> {
    let mut names = Vec::with_capacity(STAGE3_FEATURE_DIM);
    for nid in 1..=3 {
        for metric in [
            "motion_score",
            "static_shift",
            "activity_score",
            "db_motion_energy",
            "edge_motion_energy",
            "temporal_rms",
            "spectral_spread",
            "peak_to_avg_diff",
            "subband_decorr",
            "active_z_ratio",
        ] {
            names.push(format!("n{nid}_{metric}"));
        }
    }
    for inter in [
        "sum_motion",
        "max_motion",
        "second_motion",
        "min_motion",
        "motion_contrast",
        "sum_static_shift",
        "max_static_shift",
        "second_static_shift",
        "perturbed_nodes",
        "xcorr_n1_n2",
        "xcorr_n2_n3",
        "xcorr_n1_n3",
    ] {
        names.push(inter.to_string());
    }
    names
}

#[derive(Debug, Clone, Copy, Default)]
pub struct NodeFeatureInput {
    pub motion_score: f64,
    pub static_shift: f64,
    pub activity_score: f64,
    pub db_motion_energy: f64,
    pub edge_motion_energy: f64,
}

fn node_temporal_delta_series(tensor_norm: &[Vec<Vec<f64>>], ni: usize) -> Vec<f64> {
    if tensor_norm.len() < 2 {
        return Vec::new();
    }
    let mut series = Vec::with_capacity(tensor_norm.len() - 1);
    for t in 1..tensor_norm.len() {
        let prev = tensor_norm[t - 1].get(ni).map(|v| v.as_slice()).unwrap_or(&[]);
        let curr = tensor_norm[t].get(ni).map(|v| v.as_slice()).unwrap_or(&[]);
        let len = prev.len().min(curr.len());
        if len == 0 {
            series.push(0.0);
            continue;
        }
        let sq: f64 = (0..len).map(|k| (curr[k] - prev[k]).powi(2)).sum();
        series.push((sq / len as f64).sqrt());
    }
    series
}

fn pearson_corr(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len().min(b.len());
    if n < 3 {
        return 0.0;
    }
    let ma = a[..n].iter().sum::<f64>() / n as f64;
    let mb = b[..n].iter().sum::<f64>() / n as f64;
    let mut num = 0.0;
    let mut da = 0.0;
    let mut db = 0.0;
    for i in 0..n {
        let xa = a[i] - ma;
        let xb = b[i] - mb;
        num += xa * xb;
        da += xa * xa;
        db += xb * xb;
    }
    let denom = (da * db).sqrt();
    if denom < 1e-9 {
        0.0
    } else {
        (num / denom).clamp(-1.0, 1.0)
    }
}

/// Extract a hardware-invariant 42-dimensional feature vector from the synchronized
/// `[T, 3, 64]` tensor and per-node runtime summary values.
pub fn extract_stage3_features(
    tensor_norm: &[Vec<Vec<f64>>],
    nodes: &[NodeFeatureInput; 3],
) -> Vec<f64> {
    let mut feats = Vec::with_capacity(STAGE3_FEATURE_DIM);
    let mut delta_series: Vec<Vec<f64>> = Vec::with_capacity(3);

    for ni in 0..3 {
        let inp = &nodes[ni];
        let deltas = node_temporal_delta_series(tensor_norm, ni);
        let d_len = deltas.len().max(1) as f64;
        let temporal_rms = (deltas.iter().map(|d| d * d).sum::<f64>() / d_len).sqrt();
        let mean_d = deltas.iter().sum::<f64>() / d_len;
        let max_d = deltas.iter().copied().fold(0.0_f64, f64::max);
        let peak_to_avg = if mean_d > 1e-6 {
            (max_d / mean_d).clamp(0.0, 10.0)
        } else {
            0.0
        };

        let last_vec = tensor_norm
            .last()
            .and_then(|step| step.get(ni))
            .map(|v| v.as_slice())
            .unwrap_or(&[]);
        let active_z_ratio = if last_vec.is_empty() {
            0.0
        } else {
            last_vec.iter().filter(|&&z| z.abs() > 1.2).count() as f64 / last_vec.len() as f64
        };

        // Temporal variance across subcarriers gives spectral dispersion of human perturbation.
        let mut sc_vars = Vec::new();
        let n_sc = last_vec.len();
        if tensor_norm.len() >= 2 && n_sc > 0 {
            let t_cnt = tensor_norm.len() as f64;
            for k in 0..n_sc {
                let mut m = 0.0;
                for step in tensor_norm {
                    m += step.get(ni).and_then(|v| v.get(k)).copied().unwrap_or(0.0);
                }
                m /= t_cnt;
                let mut var = 0.0;
                for step in tensor_norm {
                    let v = step.get(ni).and_then(|vv| vv.get(k)).copied().unwrap_or(0.0);
                    var += (v - m).powi(2);
                }
                sc_vars.push(var / t_cnt);
            }
        }
        let spectral_spread = if sc_vars.is_empty() {
            0.0
        } else {
            let mv = sc_vars.iter().sum::<f64>() / sc_vars.len() as f64;
            (sc_vars.iter().map(|v| (v - mv).powi(2)).sum::<f64>() / sc_vars.len() as f64).sqrt()
        };

        let subband_decorr = if sc_vars.len() >= 16 {
            let mid = sc_vars.len() / 2;
            1.0 - pearson_corr(&sc_vars[..mid], &sc_vars[mid..]).abs()
        } else {
            0.0
        };

        feats.push(inp.motion_score.clamp(0.0, 5.0));
        feats.push(inp.static_shift.clamp(0.0, 2.0));
        feats.push(inp.activity_score.clamp(0.0, 5.0));
        feats.push(inp.db_motion_energy.clamp(0.0, 40.0));
        feats.push(inp.edge_motion_energy.clamp(0.0, 40.0));
        feats.push(temporal_rms.clamp(0.0, 5.0));
        feats.push(spectral_spread.clamp(0.0, 5.0));
        feats.push(peak_to_avg);
        feats.push(subband_decorr.clamp(0.0, 1.0));
        feats.push(active_z_ratio.clamp(0.0, 1.0));
        delta_series.push(deltas);
    }

    let mut motions = [nodes[0].motion_score, nodes[1].motion_score, nodes[2].motion_score];
    motions.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
    let sum_motion: f64 = motions.iter().sum();
    let max_motion = motions[0];
    let second_motion = motions[1];
    let min_motion = motions[2];
    let motion_contrast = (max_motion - min_motion) / (max_motion + 1e-4);

    let mut shifts = [nodes[0].static_shift, nodes[1].static_shift, nodes[2].static_shift];
    shifts.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
    let sum_shift: f64 = shifts.iter().sum();
    let max_shift = shifts[0];
    let second_shift = shifts[1];
    let perturbed_nodes = nodes
        .iter()
        .filter(|n| n.static_shift >= 0.085 || n.motion_score >= 0.025 || n.activity_score >= 0.085)
        .count() as f64;

    let xc_12 = pearson_corr(&delta_series[0], &delta_series[1]);
    let xc_23 = pearson_corr(&delta_series[1], &delta_series[2]);
    let xc_13 = pearson_corr(&delta_series[0], &delta_series[2]);

    feats.extend_from_slice(&[
        sum_motion,
        max_motion,
        second_motion,
        min_motion,
        motion_contrast,
        sum_shift,
        max_shift,
        second_shift,
        perturbed_nodes,
        xc_12,
        xc_23,
        xc_13,
    ]);
    feats
}

// ── Labeled Sample Persistence & Collector State ─────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Stage3Sample {
    pub sample_id: String,
    pub session_id: String,
    pub recorded_at_ms: u64,
    pub split: String, // "train" | "test"
    pub true_count: usize,
    pub true_zone: String,
    pub tensor_shape: [usize; 3],
    pub synced_ratio_pct: f64,
    pub features: Vec<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Stage3DatasetStats {
    pub total_samples: usize,
    pub train_samples: usize,
    pub test_samples: usize,
    pub session_count: usize,
    pub count_distribution: BTreeMap<String, usize>,
    pub zone_distribution: BTreeMap<String, usize>,
    pub test_count_distribution: BTreeMap<String, usize>,
    pub test_zone_distribution: BTreeMap<String, usize>,
    pub ready_for_training: bool,
    pub missing_notes: Vec<String>,
}

pub struct Stage3Collector {
    pub active: bool,
    pub session_id: String,
    pub split: String,
    pub true_count: usize,
    pub true_zone: String,
    pub warmup_secs: u64,
    pub duration_secs: u64,
    pub started_at: Instant,
    pub last_capture_ms: u64,
    pub captured_count: usize,
    pub skipped_unsynced: usize,
}

impl Default for Stage3Collector {
    fn default() -> Self {
        Self {
            active: false,
            session_id: String::new(),
            split: "train".into(),
            true_count: 0,
            true_zone: "empty".into(),
            warmup_secs: 5,
            duration_secs: 10,
            started_at: Instant::now(),
            last_capture_ms: 0,
            captured_count: 0,
            skipped_unsynced: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Stage3CollectorStatus {
    pub active: bool,
    pub session_id: String,
    pub split: String,
    pub true_count: usize,
    pub true_zone: String,
    pub warmup_secs: u64,
    pub in_warmup: bool,
    pub warmup_remaining_secs: f64,
    pub duration_secs: u64,
    pub remaining_secs: f64,
    pub captured_count: usize,
    pub skipped_unsynced: usize,
}

impl Stage3Collector {
    pub fn start(
        &mut self,
        session_id: String,
        split: String,
        true_count: usize,
        true_zone: String,
        warmup_secs: u64,
        duration_secs: u64,
    ) {
        self.active = true;
        self.session_id = session_id;
        self.split = if split == "test" { "test".into() } else { "train".into() };
        self.true_count = true_count.min(3);
        self.true_zone = canonical_zone_id(&true_zone);
        self.warmup_secs = warmup_secs.min(15);
        self.duration_secs = duration_secs.clamp(3, 120);
        self.started_at = Instant::now();
        self.last_capture_ms = 0;
        self.captured_count = 0;
        self.skipped_unsynced = 0;
    }

    pub fn is_in_warmup(&self) -> bool {
        self.active && self.started_at.elapsed().as_secs_f64() < (self.warmup_secs as f64)
    }

    pub fn is_finished(&self) -> bool {
        self.active
            && self.started_at.elapsed().as_secs_f64() >= (self.warmup_secs + self.duration_secs) as f64
    }

    pub fn stop(&mut self) {
        self.active = false;
    }

    pub fn status(&self) -> Stage3CollectorStatus {
        let elapsed = if self.active {
            self.started_at.elapsed().as_secs_f64()
        } else {
            0.0
        };
        let warmup_f = self.warmup_secs as f64;
        let in_warmup = self.active && elapsed < warmup_f;
        let warmup_rem = if in_warmup {
            (warmup_f - elapsed).max(0.0)
        } else {
            0.0
        };
        let capture_elapsed = (elapsed - warmup_f).max(0.0);
        let remaining = if self.active {
            (self.duration_secs as f64 - capture_elapsed).max(0.0)
        } else {
            0.0
        };
        Stage3CollectorStatus {
            active: self.active,
            session_id: self.session_id.clone(),
            split: self.split.clone(),
            true_count: self.true_count,
            true_zone: self.true_zone.clone(),
            warmup_secs: self.warmup_secs,
            in_warmup,
            warmup_remaining_secs: (warmup_rem * 10.0).round() / 10.0,
            duration_secs: self.duration_secs,
            remaining_secs: (remaining * 10.0).round() / 10.0,
            captured_count: self.captured_count,
            skipped_unsynced: self.skipped_unsynced,
        }
    }
}

pub fn append_stage3_sample(path: &Path, sample: &Stage3Sample) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    let line = serde_json::to_string(sample)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
    writeln!(file, "{line}")
}

pub fn load_stage3_samples(path: &Path) -> std::io::Result<Vec<Stage3Sample>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let file = std::fs::File::open(path)?;
    let reader = BufReader::new(file);
    let mut out = Vec::new();
    for line in reader.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if let Ok(s) = serde_json::from_str::<Stage3Sample>(&line) {
            if s.features.len() == STAGE3_FEATURE_DIM {
                out.push(s);
            }
        }
    }
    Ok(out)
}

pub fn clear_stage3_samples(path: &Path, session_id: Option<&str>) -> std::io::Result<usize> {
    let samples = load_stage3_samples(path)?;
    match session_id {
        None => {
            let removed = samples.len();
            if path.exists() {
                std::fs::remove_file(path)?;
            }
            Ok(removed)
        }
        Some(sid) => {
            let kept: Vec<&Stage3Sample> = samples.iter().filter(|s| s.session_id != sid).collect();
            let removed = samples.len().saturating_sub(kept.len());
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut f = std::fs::File::create(path)?;
            for s in kept {
                let line = serde_json::to_string(s)
                    .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
                writeln!(f, "{line}")?;
            }
            Ok(removed)
        }
    }
}

pub fn compute_dataset_stats(samples: &[Stage3Sample]) -> Stage3DatasetStats {
    let mut stats = Stage3DatasetStats::default();
    let mut sessions = std::collections::HashSet::new();
    for s in samples {
        stats.total_samples += 1;
        sessions.insert(s.session_id.as_str());
        if s.split == "test" {
            stats.test_samples += 1;
            *stats
                .test_count_distribution
                .entry(s.true_count.to_string())
                .or_insert(0) += 1;
            *stats
                .test_zone_distribution
                .entry(s.true_zone.clone())
                .or_insert(0) += 1;
        } else {
            stats.train_samples += 1;
            *stats
                .count_distribution
                .entry(s.true_count.to_string())
                .or_insert(0) += 1;
            *stats
                .zone_distribution
                .entry(s.true_zone.clone())
                .or_insert(0) += 1;
        }
    }
    stats.session_count = sessions.len();
    for c in COUNT_LABELS {
        if stats.count_distribution.get(c).copied().unwrap_or(0) < 5 {
            stats.missing_notes.push(format!("Cần thêm mẫu train '{c} người' (>=5 mẫu)"));
        }
    }
    for z in ZONE_LABELS {
        if stats.zone_distribution.get(z).copied().unwrap_or(0) < 5 {
            stats
                .missing_notes
                .push(format!("Cần thêm mẫu train vùng '{}' (>=5 mẫu)", zone_display_name(z)));
        }
    }
    let distinct_counts = stats.count_distribution.values().filter(|&&v| v >= 2).count();
    let distinct_zones = stats.zone_distribution.values().filter(|&&v| v >= 2).count();
    stats.ready_for_training = stats.train_samples >= 12 && distinct_counts >= 2 && distinct_zones >= 2;
    stats
}

// ── Deterministic PRNG & Pure-Rust Random Forest Classifier ──────────────────

struct SplitMix64(u64);

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }

    fn gen_range(&mut self, bound: usize) -> usize {
        if bound <= 1 {
            return 0;
        }
        (self.next_u64() as usize) % bound
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum TreeNode {
    Leaf {
        probs: Vec<f64>,
    },
    Split {
        feature_idx: usize,
        threshold: f64,
        left: Box<TreeNode>,
        right: Box<TreeNode>,
    },
}

impl TreeNode {
    fn predict_probs(&self, features: &[f64]) -> &[f64] {
        match self {
            TreeNode::Leaf { probs } => probs.as_slice(),
            TreeNode::Split {
                feature_idx,
                threshold,
                left,
                right,
            } => {
                let v = features.get(*feature_idx).copied().unwrap_or(0.0);
                if v <= *threshold {
                    left.predict_probs(features)
                } else {
                    right.predict_probs(features)
                }
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RandomForestModel {
    pub classes: Vec<String>,
    pub n_trees: usize,
    pub max_depth: usize,
    pub min_samples_leaf: usize,
    pub trees: Vec<TreeNode>,
    pub feature_importances: Vec<f64>,
}

fn gini_from_counts(counts: &[usize], total: usize) -> f64 {
    if total == 0 {
        return 0.0;
    }
    let inv = 1.0 / total as f64;
    let sum_sq: f64 = counts.iter().map(|&c| (c as f64 * inv).powi(2)).sum();
    1.0 - sum_sq
}

fn build_cart_tree(
    x: &[Vec<f64>],
    y: &[usize],
    indices: &[usize],
    n_classes: usize,
    depth: usize,
    max_depth: usize,
    min_samples_leaf: usize,
    m_try: usize,
    rng: &mut SplitMix64,
    importances: &mut [f64],
) -> TreeNode {
    let mut class_counts = vec![0usize; n_classes];
    for &idx in indices {
        if let Some(&c) = y.get(idx) {
            if c < n_classes {
                class_counts[c] += 1;
            }
        }
    }
    let total = indices.len().max(1);
    let make_leaf = || {
        let probs: Vec<f64> = class_counts.iter().map(|&c| c as f64 / total as f64).collect();
        TreeNode::Leaf { probs }
    };

    let non_zero_classes = class_counts.iter().filter(|&&c| c > 0).count();
    if depth >= max_depth || non_zero_classes <= 1 || indices.len() < min_samples_leaf * 2 {
        return make_leaf();
    }

    let n_features = x[0].len();
    let mut feat_pool: Vec<usize> = (0..n_features).collect();
    // Partial Fisher-Yates shuffle to pick m_try features uniformly without replacement.
    let take = m_try.min(n_features);
    for i in 0..take {
        let j = i + rng.gen_range(n_features - i);
        feat_pool.swap(i, j);
    }

    let parent_gini = gini_from_counts(&class_counts, total);
    let mut best_gain = 1e-9;
    let mut best_feat = 0usize;
    let mut best_thresh = 0.0_f64;

    for &f_idx in &feat_pool[..take] {
        let mut pairs: Vec<(f64, usize)> = indices.iter().map(|&i| (x[i][f_idx], y[i])).collect();
        pairs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        if (pairs.last().unwrap().0 - pairs.first().unwrap().0).abs() < 1e-12 {
            continue;
        }

        let mut left_counts = vec![0usize; n_classes];
        let mut right_counts = class_counts.clone();
        for pos in 0..(pairs.len() - 1) {
            let (val, cls) = pairs[pos];
            left_counts[cls] += 1;
            right_counts[cls] -= 1;

            let next_val = pairs[pos + 1].0;
            if (next_val - val).abs() < 1e-12 {
                continue;
            }
            let n_left = pos + 1;
            let n_right = pairs.len() - n_left;
            if n_left < min_samples_leaf || n_right < min_samples_leaf {
                continue;
            }
            let g_left = gini_from_counts(&left_counts, n_left);
            let g_right = gini_from_counts(&right_counts, n_right);
            let weighted = (n_left as f64 * g_left + n_right as f64 * g_right) / total as f64;
            let gain = parent_gini - weighted;
            if gain > best_gain {
                best_gain = gain;
                best_feat = f_idx;
                best_thresh = 0.5 * (val + next_val);
            }
        }
    }

    if best_gain <= 1e-9 {
        return make_leaf();
    }

    let mut left_idx = Vec::new();
    let mut right_idx = Vec::new();
    for &i in indices {
        if x[i][best_feat] <= best_thresh {
            left_idx.push(i);
        } else {
            right_idx.push(i);
        }
    }
    if left_idx.is_empty() || right_idx.is_empty() {
        return make_leaf();
    }

    importances[best_feat] += best_gain * total as f64;

    let left = build_cart_tree(
        x,
        y,
        &left_idx,
        n_classes,
        depth + 1,
        max_depth,
        min_samples_leaf,
        m_try,
        rng,
        importances,
    );
    let right = build_cart_tree(
        x,
        y,
        &right_idx,
        n_classes,
        depth + 1,
        max_depth,
        min_samples_leaf,
        m_try,
        rng,
        importances,
    );
    TreeNode::Split {
        feature_idx: best_feat,
        threshold: best_thresh,
        left: Box::new(left),
        right: Box::new(right),
    }
}

impl RandomForestModel {
    pub fn fit(
        x: &[Vec<f64>],
        y_labels: &[String],
        classes: &[&str],
        n_trees: usize,
        max_depth: usize,
        min_samples_leaf: usize,
        seed: u64,
    ) -> Result<Self, String> {
        if x.is_empty() || x.len() != y_labels.len() {
            return Err("Empty or mismatched training data".into());
        }
        let class_vec: Vec<String> = classes.iter().map(|s| (*s).to_string()).collect();
        let class_map: HashMap<&str, usize> = classes
            .iter()
            .enumerate()
            .map(|(i, &name)| (name, i))
            .collect();
        let mut y_idx = Vec::with_capacity(y_labels.len());
        for lbl in y_labels {
            let idx = class_map
                .get(lbl.as_str())
                .copied()
                .ok_or_else(|| format!("Unknown class label: {lbl}"))?;
            y_idx.push(idx);
        }

        let n_classes = class_vec.len();
        let n_features = x[0].len();
        let m_try = ((n_features as f64).sqrt().round() as usize).max(1);
        let mut rng = SplitMix64(seed);
        let mut trees = Vec::with_capacity(n_trees);
        let mut importances = vec![0.0_f64; n_features];

        // Class-balanced stratified bootstrap: give every populated class equal vote weight
        // per tree so majority classes (e.g. 1p=124) cannot drown out minority classes (0p=13, 2p=22).
        let mut by_class: Vec<Vec<usize>> = vec![Vec::new(); n_classes];
        for (i, &c) in y_idx.iter().enumerate() {
            by_class[c].push(i);
        }
        let non_empty_lens: Vec<usize> = by_class
            .iter()
            .filter(|v| !v.is_empty())
            .map(|v| v.len())
            .collect();
        let max_cls = non_empty_lens.iter().copied().max().unwrap_or(16);
        let min_cls = non_empty_lens.iter().copied().min().unwrap_or(1);
        let target_per_class = max_cls.min(min_cls.saturating_mul(4)).max(16);

        for _ in 0..n_trees {
            let mut boot = Vec::with_capacity(target_per_class * non_empty_lens.len().max(1));
            for cls_indices in &by_class {
                if cls_indices.is_empty() {
                    continue;
                }
                for _ in 0..target_per_class {
                    let pick = cls_indices[rng.gen_range(cls_indices.len())];
                    boot.push(pick);
                }
            }
            let tree = build_cart_tree(
                x,
                &y_idx,
                &boot,
                n_classes,
                0,
                max_depth,
                min_samples_leaf,
                m_try,
                &mut rng,
                &mut importances,
            );
            trees.push(tree);
        }

        let imp_sum: f64 = importances.iter().sum();
        if imp_sum > 1e-12 {
            for v in &mut importances {
                *v /= imp_sum;
            }
        }

        Ok(Self {
            classes: class_vec,
            n_trees,
            max_depth,
            min_samples_leaf,
            trees,
            feature_importances: importances,
        })
    }

    pub fn predict_proba(&self, features: &[f64]) -> Vec<f64> {
        let n_c = self.classes.len().max(1);
        let mut avg = vec![0.0_f64; n_c];
        if self.trees.is_empty() {
            return avg;
        }
        for tree in &self.trees {
            let p = tree.predict_probs(features);
            for (i, &val) in p.iter().enumerate().take(n_c) {
                avg[i] += val;
            }
        }
        let inv = 1.0 / self.trees.len() as f64;
        for v in &mut avg {
            *v *= inv;
        }
        avg
    }

    pub fn predict(&self, features: &[f64]) -> (String, f64, Vec<f64>) {
        let probs = self.predict_proba(features);
        let (best_i, &best_p) = probs
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
            .unwrap_or((0, &0.0));
        let label = self.classes.get(best_i).cloned().unwrap_or_default();
        (label, best_p, probs)
    }
}

// ── Evaluation Metrics & Confusion Matrix ────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClassificationMetrics {
    pub total: usize,
    pub accuracy: f64,
    pub macro_f1: f64,
    pub classes: Vec<String>,
    pub per_class_precision: Vec<f64>,
    pub per_class_recall: Vec<f64>,
    pub per_class_f1: Vec<f64>,
    pub confusion_matrix: Vec<Vec<usize>>,
}

pub fn evaluate_classifier(
    model: &RandomForestModel,
    x: &[Vec<f64>],
    y_true: &[String],
) -> ClassificationMetrics {
    let n_c = model.classes.len();
    let idx_map: HashMap<&str, usize> = model
        .classes
        .iter()
        .enumerate()
        .map(|(i, s)| (s.as_str(), i))
        .collect();
    let mut cm = vec![vec![0usize; n_c]; n_c];
    let mut correct = 0usize;
    let mut total = 0usize;

    for (feat, truth) in x.iter().zip(y_true.iter()) {
        let Some(&ti) = idx_map.get(truth.as_str()) else {
            continue;
        };
        let (pred, _, _) = model.predict(feat);
        let pi = idx_map.get(pred.as_str()).copied().unwrap_or(0);
        cm[ti][pi] += 1;
        if ti == pi {
            correct += 1;
        }
        total += 1;
    }

    let mut precs = vec![0.0_f64; n_c];
    let mut recs = vec![0.0_f64; n_c];
    let mut f1s = vec![0.0_f64; n_c];
    let mut active_classes = 0usize;

    for c in 0..n_c {
        let tp = cm[c][c];
        let fn_sum: usize = cm[c].iter().sum::<usize>() - tp;
        let fp_sum: usize = (0..n_c).map(|r| cm[r][c]).sum::<usize>() - tp;
        let p = if tp + fp_sum > 0 {
            tp as f64 / (tp + fp_sum) as f64
        } else {
            0.0
        };
        let r = if tp + fn_sum > 0 {
            tp as f64 / (tp + fn_sum) as f64
        } else {
            0.0
        };
        let f1 = if p + r > 0.0 {
            2.0 * p * r / (p + r)
        } else {
            0.0
        };
        precs[c] = (p * 1000.0).round() / 1000.0;
        recs[c] = (r * 1000.0).round() / 1000.0;
        f1s[c] = (f1 * 1000.0).round() / 1000.0;
        if tp + fn_sum > 0 {
            active_classes += 1;
        }
    }

    let macro_f1 = if active_classes > 0 {
        let sum_f1: f64 = (0..n_c)
            .filter(|&c| cm[c].iter().sum::<usize>() > 0)
            .map(|c| f1s[c])
            .sum();
        (sum_f1 / active_classes as f64 * 1000.0).round() / 1000.0
    } else {
        0.0
    };
    let acc = if total > 0 {
        (correct as f64 / total as f64 * 1000.0).round() / 1000.0
    } else {
        0.0
    };

    ClassificationMetrics {
        total,
        accuracy: acc,
        macro_f1,
        classes: model.classes.clone(),
        per_class_precision: precs,
        per_class_recall: recs,
        per_class_f1: f1s,
        confusion_matrix: cm,
    }
}

// ── Saved Stage 3 Model Bundle (Random Forest + Zone Classifier) ─────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeatureImportanceItem {
    pub name: String,
    pub importance: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Stage3EvaluationReport {
    pub split_used: String,
    pub sample_count: usize,
    pub count_metrics: ClassificationMetrics,
    pub zone_metrics: ClassificationMetrics,
    pub avg_inference_us: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Stage3ModelBundle {
    pub version: String,
    pub trained_at: String,
    pub feature_dim: usize,
    pub train_sample_count: usize,
    #[serde(default)]
    pub count_gate_active: bool,
    #[serde(default)]
    pub zone_gate_active: bool,
    pub count_rf: RandomForestModel,
    pub zone_rf: RandomForestModel,
    pub train_evaluation: Stage3EvaluationReport,
    pub holdout_evaluation: Option<Stage3EvaluationReport>,
    pub top_count_features: Vec<FeatureImportanceItem>,
    pub top_zone_features: Vec<FeatureImportanceItem>,
}

pub const STAGE3_ROBUST_DIM: usize = 40;

pub fn robust_feature_names() -> Vec<String> {
    vec![
        "n1_motion", "n2_motion", "n3_motion",
        "n1_db", "n2_db", "n3_db",
        "n1_motion_share", "n2_motion_share", "n3_motion_share",
        "front_vs_rear_motion", "left_vs_right_motion",
        "n1_db_share", "n2_db_share", "n3_db_share",
        "front_vs_rear_db", "left_vs_right_db",
        "second_to_max_motion", "second_to_max_db", "motion_contrast",
        "sum_motion", "max_motion", "second_motion", "min_motion",
        "n1_spread", "n2_spread", "n3_spread",
        "n1_decorr", "n2_decorr", "n3_decorr",
        "n1_active_z", "n2_active_z", "n3_active_z",
        "xcorr_n1_n2", "xcorr_n2_n3", "xcorr_n1_n3",
        "n1_shift", "n2_shift", "n3_shift",
        "second_shift", "front_vs_rear_shift",
    ]
    .into_iter()
    .map(|s| s.to_string())
    .collect()
}

/// Transform raw 42-d Stage 3 vector into 40 hardware/session-invariant features
/// (drops volatile edge_motion_energy / Z-amplified trms; keeps calibrated static_shift + spatial share & contrast ratios).
pub fn derive_robust_stage3_features(raw42: &[f64]) -> Vec<f64> {
    if raw42.len() == STAGE3_ROBUST_DIM {
        return raw42.to_vec();
    }
    let g = |idx: usize| -> f64 { raw42.get(idx).copied().unwrap_or(0.0) };
    let (m1, m2, m3) = (g(0), g(10), g(20));
    let (s1, s2, s3) = (g(1), g(11), g(21));
    let (d1, d2, d3) = (g(3), g(13), g(23));
    let sm = (m1 + m2 + m3).max(1e-4);
    let sd = (d1 + d2 + d3).max(1e-4);
    let ss = (s1 + s2 + s3).max(1e-4);
    let mut ms = [m1, m2, m3];
    ms.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
    let mut ds = [d1, d2, d3];
    ds.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));

    vec![
        m1, m2, m3,
        d1, d2, d3,
        m1 / sm, m2 / sm, m3 / sm,
        (m1 - 0.5 * (m2 + m3)) / sm, (m2 - m3) / (m2 + m3 + 1e-4),
        d1 / sd, d2 / sd, d3 / sd,
        (d1 - 0.5 * (d2 + d3)) / sd, (d2 - d3) / (d2 + d3 + 1e-4),
        ms[1] / (ms[0] + 1e-4), ds[1] / (ds[0] + 1e-4), g(34),
        g(30), g(31), g(32), g(33),
        g(6), g(16), g(26),
        g(8), g(18), g(28),
        g(9), g(19), g(29),
        g(39), g(40), g(41),
        s1, s2, s3,
        g(37), (s1 - 0.5 * (s2 + s3)) / ss,
    ]
}

fn top_features(importances: &[f64], top_k: usize) -> Vec<FeatureImportanceItem> {
    let names = if importances.len() == STAGE3_ROBUST_DIM {
        robust_feature_names()
    } else {
        feature_names()
    };
    let mut pairs: Vec<(usize, f64)> = importances.iter().copied().enumerate().collect();
    pairs.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    pairs
        .into_iter()
        .take(top_k)
        .map(|(i, imp)| FeatureImportanceItem {
            name: names.get(i).cloned().unwrap_or_else(|| format!("f{i}")),
            importance: (imp * 10_000.0).round() / 10_000.0,
        })
        .collect()
}

fn eval_bundle_on_samples(
    count_rf: &RandomForestModel,
    zone_rf: &RandomForestModel,
    samples: &[&Stage3Sample],
    split_name: &str,
) -> Stage3EvaluationReport {
    let x: Vec<Vec<f64>> = samples
        .iter()
        .map(|s| derive_robust_stage3_features(&s.features))
        .collect();
    let y_count: Vec<String> = samples.iter().map(|s| s.true_count.to_string()).collect();
    let y_zone: Vec<String> = samples.iter().map(|s| canonical_zone_id(&s.true_zone)).collect();

    let t0 = Instant::now();
    let count_metrics = evaluate_classifier(count_rf, &x, &y_count);
    let zone_metrics = evaluate_classifier(zone_rf, &x, &y_zone);
    let elapsed_us = t0.elapsed().as_secs_f64() * 1_000_000.0;
    let avg_inference_us = if samples.is_empty() {
        0.0
    } else {
        (elapsed_us / (samples.len() as f64 * 2.0) * 10.0).round() / 10.0
    };

    Stage3EvaluationReport {
        split_used: split_name.to_string(),
        sample_count: samples.len(),
        count_metrics,
        zone_metrics,
        avg_inference_us,
    }
}

impl Stage3ModelBundle {
    /// Train both Random Forest (0..3 persons) and Zone Classifier on collected samples.
    /// Explicit `split == "test"` sessions are reserved for independent holdout evaluation.
    /// If no explicit test session exists yet, holds out one session per label (when >=2 sessions exist).
    pub fn train_from_samples(
        samples: &[Stage3Sample],
        trained_at: String,
    ) -> Result<Self, String> {
        let stats = compute_dataset_stats(samples);
        if !stats.ready_for_training {
            return Err(format!(
                "Chưa đủ mẫu huấn luyện (cần >= 12 mẫu train và >= 2 lớp có mẫu; hiện có {} mẫu).",
                stats.train_samples
            ));
        }

        let explicit_test: Vec<&Stage3Sample> =
            samples.iter().filter(|s| s.split == "test").collect();
        let train_pool: Vec<&Stage3Sample> =
            samples.iter().filter(|s| s.split != "test").collect();

        let (train_refs, holdout_refs, holdout_label): (Vec<&Stage3Sample>, Vec<&Stage3Sample>, String) =
            if !explicit_test.is_empty() {
                (train_pool, explicit_test, "independent_test_session".into())
            } else {
                // Session-grouped holdout split: reserve the newest session for any class combo with >=2 sessions.
                let mut sessions_by_label: HashMap<(usize, String), Vec<String>> = HashMap::new();
                for s in &train_pool {
                    let key = (s.true_count, s.true_zone.clone());
                    let vec = sessions_by_label.entry(key).or_default();
                    if !vec.contains(&s.session_id) {
                        vec.push(s.session_id.clone());
                    }
                }
                let mut holdout_sessions = std::collections::HashSet::new();
                for (_, sids) in &sessions_by_label {
                    if sids.len() >= 2 {
                        if let Some(last_sid) = sids.last() {
                            holdout_sessions.insert(last_sid.clone());
                        }
                    }
                }
                if !holdout_sessions.is_empty() {
                    let (ho, tr): (Vec<&Stage3Sample>, Vec<&Stage3Sample>) = train_pool
                        .into_iter()
                        .partition(|s| holdout_sessions.contains(&s.session_id));
                    (tr, ho, "session_grouped_holdout".into())
                } else {
                    (train_pool, Vec::new(), "none".into())
                }
            };

        let x_train: Vec<Vec<f64>> = train_refs
            .iter()
            .map(|s| derive_robust_stage3_features(&s.features))
            .collect();
        let y_count: Vec<String> = train_refs.iter().map(|s| s.true_count.to_string()).collect();
        let y_zone: Vec<String> = train_refs
            .iter()
            .map(|s| canonical_zone_id(&s.true_zone))
            .collect();

        let count_rf = RandomForestModel::fit(&x_train, &y_count, &COUNT_LABELS, 64, 5, 4, 0x51A6_E301)?;
        let zone_rf = RandomForestModel::fit(&x_train, &y_zone, &ZONE_LABELS, 64, 5, 4, 0x51A6_E302)?;

        let train_evaluation = eval_bundle_on_samples(&count_rf, &zone_rf, &train_refs, "train");
        let holdout_evaluation = if holdout_refs.is_empty() {
            None
        } else {
            Some(eval_bundle_on_samples(
                &count_rf,
                &zone_rf,
                &holdout_refs,
                &holdout_label,
            ))
        };

        // Safety gating: only activate ML override when holdout covers EVERY class
        // that has meaningful training data (>=5 samples) AND passes generalization thresholds.
        let (count_gate_active, zone_gate_active) = match &holdout_evaluation {
            Some(ho) => {
                let mut tr_c = [0usize; 4];
                let mut ho_c = [0usize; 4];
                for s in &train_refs {
                    if s.true_count < 4 {
                        tr_c[s.true_count] += 1;
                    }
                }
                for s in &holdout_refs {
                    if s.true_count < 4 {
                        ho_c[s.true_count] += 1;
                    }
                }
                let all_trained_counts_tested =
                    (0..4).all(|i| tr_c[i] < 5 || ho_c[i] >= 5);

                let mut tr_z = HashMap::<String, usize>::new();
                let mut ho_z = HashMap::<String, usize>::new();
                for s in &train_refs {
                    *tr_z.entry(canonical_zone_id(&s.true_zone)).or_insert(0) += 1;
                }
                for s in &holdout_refs {
                    *ho_z.entry(canonical_zone_id(&s.true_zone)).or_insert(0) += 1;
                }
                let all_trained_zones_tested = ZONE_LABELS
                    .iter()
                    .all(|&z| tr_z.get(z).copied().unwrap_or(0) < 5 || ho_z.get(z).copied().unwrap_or(0) >= 5);

                (
                    all_trained_counts_tested
                        && ho.count_metrics.macro_f1 >= 0.68
                        && ho.count_metrics.accuracy >= 0.72,
                    all_trained_zones_tested
                        && ho.zone_metrics.accuracy >= 0.70
                        && ho.zone_metrics.macro_f1 >= 0.65,
                )
            }
            None => (false, false),
        };

        let top_count_features = top_features(&count_rf.feature_importances, 10);
        let top_zone_features = top_features(&zone_rf.feature_importances, 10);

        Ok(Self {
            version: "stage3-rf-zone-v2".into(),
            trained_at,
            feature_dim: STAGE3_ROBUST_DIM,
            train_sample_count: train_refs.len(),
            count_gate_active,
            zone_gate_active,
            count_rf,
            zone_rf,
            train_evaluation,
            holdout_evaluation,
            top_count_features,
            top_zone_features,
        })
    }

    pub fn evaluate_samples(
        &self,
        samples: &[Stage3Sample],
        only_test_split: bool,
    ) -> Result<Stage3EvaluationReport, String> {
        let filtered: Vec<&Stage3Sample> = if only_test_split {
            let explicit: Vec<&Stage3Sample> = samples.iter().filter(|s| s.split == "test").collect();
            if explicit.is_empty() {
                return Err("Chưa có mẫu thuộc phiên kiểm tra mới (split='test'). Hãy chọn 'Phiên mới (Test)' và thu mẫu để đánh giá!".into());
            }
            explicit
        } else {
            samples.iter().collect()
        };
        Ok(eval_bundle_on_samples(
            &self.count_rf,
            &self.zone_rf,
            &filtered,
            if only_test_split { "test" } else { "all" },
        ))
    }

    pub fn predict_live(&self, features: &[f64]) -> Stage3LiveOutput {
        let feat_in = if self.feature_dim == STAGE3_ROBUST_DIM {
            derive_robust_stage3_features(features)
        } else {
            features.to_vec()
        };
        let (c_str, c_conf, c_probs) = self.count_rf.predict(&feat_in);
        let pred_count = c_str.parse::<usize>().unwrap_or(0);
        let (z_id, z_conf, z_probs) = self.zone_rf.predict(&feat_in);
        let final_zone = if pred_count == 0 {
            "empty".to_string()
        } else if z_id == "empty" && c_conf >= 0.55 {
            // If RF confidently detects presence (>=1), pick best occupied room zone.
            ZONE_LABELS
                .iter()
                .enumerate()
                .skip(1)
                .max_by(|a, b| {
                    let pa = z_probs.get(a.0).copied().unwrap_or(0.0);
                    let pb = z_probs.get(b.0).copied().unwrap_or(0.0);
                    pa.partial_cmp(&pb).unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(|(_, &lbl)| lbl.to_string())
                .unwrap_or(z_id.clone())
        } else {
            z_id
        };
        Stage3LiveOutput {
            person_count: pred_count,
            count_confidence: (c_conf * 1000.0).round() / 1000.0,
            count_probs: c_probs.into_iter().map(|v| (v * 1000.0).round() / 1000.0).collect(),
            zone_id: final_zone.clone(),
            zone_name: zone_display_name(&final_zone).to_string(),
            zone_confidence: (z_conf * 1000.0).round() / 1000.0,
            zone_probs: z_probs.into_iter().map(|v| (v * 1000.0).round() / 1000.0).collect(),
        }
    }

    pub fn save_to_file(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        std::fs::write(path, json)
    }

    pub fn load_from_file(path: &Path) -> std::io::Result<Self> {
        let raw = std::fs::read_to_string(path)?;
        serde_json::from_str(&raw)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Stage3LiveOutput {
    pub person_count: usize,
    pub count_confidence: f64,
    pub count_probs: Vec<f64>,
    pub zone_id: String,
    pub zone_name: String,
    pub zone_confidence: f64,
    pub zone_probs: Vec<f64>,
}

/// Canonical reference anchor `(x_m, y_m)` inside the configured room for each classified zone.
pub fn zone_anchor_xy(zone_id: &str) -> Option<(f64, f64)> {
    match zone_id {
        "desk" => Some((2.15, 0.85)),
        "center" => Some((2.40, 2.25)),
        "rear" => Some((2.50, 3.35)),
        _ => None,
    }
}

// ── Unit Tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn synth_tensor(amp_scale: [f64; 3], seed_off: f64) -> Vec<Vec<Vec<f64>>> {
        let mut out = Vec::with_capacity(20);
        for t in 0..20 {
            let mut nodes = Vec::with_capacity(3);
            for ni in 0..3 {
                let mut sc = Vec::with_capacity(64);
                let wave = ((t as f64) * 0.7 + (ni as f64) * 1.1 + seed_off).sin() * amp_scale[ni];
                for k in 0..64 {
                    sc.push((wave * ((k as f64) * 0.25).cos()).clamp(-5.0, 5.0));
                }
                nodes.push(sc);
            }
            out.push(nodes);
        }
        out
    }

    fn make_sample(
        session_id: &str,
        split: &str,
        true_count: usize,
        true_zone: &str,
        motion: [f64; 3],
        shift: [f64; 3],
        amp_scale: [f64; 3],
        seed: f64,
    ) -> Stage3Sample {
        let t = synth_tensor(amp_scale, seed);
        let inputs = [
            NodeFeatureInput {
                motion_score: motion[0],
                static_shift: shift[0],
                activity_score: motion[0] * 1.5,
                db_motion_energy: motion[0] * 3.0,
                edge_motion_energy: motion[0] * 2.0,
            },
            NodeFeatureInput {
                motion_score: motion[1],
                static_shift: shift[1],
                activity_score: motion[1] * 1.5,
                db_motion_energy: motion[1] * 3.0,
                edge_motion_energy: motion[1] * 2.0,
            },
            NodeFeatureInput {
                motion_score: motion[2],
                static_shift: shift[2],
                activity_score: motion[2] * 1.5,
                db_motion_energy: motion[2] * 3.0,
                edge_motion_energy: motion[2] * 2.0,
            },
        ];
        Stage3Sample {
            sample_id: format!("{session_id}_{seed}"),
            session_id: session_id.into(),
            recorded_at_ms: 1_000,
            split: split.into(),
            true_count,
            true_zone: true_zone.into(),
            tensor_shape: [20, 3, 64],
            synced_ratio_pct: 100.0,
            features: extract_stage3_features(&t, &inputs),
        }
    }

    #[test]
    fn stage3_trains_rf_and_zone_classifier_and_generalizes_to_new_session() {
        let mut samples = Vec::new();
        for i in 0..16 {
            let split = if i >= 12 { "test" } else { "train" };
            let sid = if split == "test" { "test_s" } else { "train_s" };
            let f = (i as f64) * 0.03;
            samples.push(make_sample(
                &format!("{sid}_0"), split, 0, "empty",
                [0.01 + f * 0.02, 0.01, 0.01], [0.02, 0.02, 0.02], [0.08, 0.08, 0.08], f,
            ));
            samples.push(make_sample(
                &format!("{sid}_1d"), split, 1, "desk",
                [0.24 + f * 0.1, 0.04, 0.03], [0.22, 0.06, 0.05], [1.6, 0.25, 0.2], f + 1.0,
            ));
            samples.push(make_sample(
                &format!("{sid}_1c"), split, 1, "center",
                [0.14 + f * 0.05, 0.13, 0.12], [0.16, 0.15, 0.14], [1.1, 1.0, 0.9], f + 2.0,
            ));
            samples.push(make_sample(
                &format!("{sid}_2r"), split, 2, "rear",
                [0.05, 0.26 + f * 0.08, 0.24], [0.07, 0.24, 0.23], [0.3, 1.8, 1.7], f + 3.0,
            ));
            samples.push(make_sample(
                &format!("{sid}_3c"), split, 3, "center",
                [0.34 + f * 0.08, 0.31, 0.33], [0.29, 0.28, 0.30], [2.4, 2.2, 2.3], f + 4.0,
            ));
        }

        let stats = compute_dataset_stats(&samples);
        assert!(stats.ready_for_training);
        assert_eq!(stats.train_samples, 60);
        assert_eq!(stats.test_samples, 20);

        let bundle = Stage3ModelBundle::train_from_samples(&samples, "2026-11-30T22:35:00Z".into())
            .expect("Stage 3 bundle must train cleanly");
        let holdout = bundle.holdout_evaluation.as_ref().expect("holdout evaluation expected");
        assert!(holdout.count_metrics.accuracy >= 0.95, "count holdout acc too low: {}", holdout.count_metrics.accuracy);
        assert!(holdout.zone_metrics.accuracy >= 0.95, "zone holdout acc too low: {}", holdout.zone_metrics.accuracy);

        let tmp = std::path::PathBuf::from(format!("/tmp/stage3_bundle_test_{}.json", std::process::id()));
        bundle.save_to_file(&tmp).unwrap();
        let reloaded = Stage3ModelBundle::load_from_file(&tmp).unwrap();
        let _ = std::fs::remove_file(&tmp);

        let live_1p_desk = reloaded.predict_live(&samples[1].features);
        assert_eq!(live_1p_desk.person_count, 1);
        assert_eq!(live_1p_desk.zone_id, "desk");
    }
}
