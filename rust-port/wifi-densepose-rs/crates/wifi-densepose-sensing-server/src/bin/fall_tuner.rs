//! Standalone CLI for SafeWave Fall Detection Replay & Parameter Tuning (Hướng 1).
//!
//! Examples:
//!   cargo run --bin fall-tuner -- list
//!   cargo run --bin fall-tuner -- label --id train_plop_1 --label plop_sit --split test --day 2026-12-09
//!   cargo run --bin fall-tuner -- replay --split all
//!   cargo run --bin fall-tuner -- tune --save

use std::path::PathBuf;

use clap::{Parser, Subcommand};

use wifi_densepose_sensing_server::fall_tuner::{
    discover_fall_sessions, load_recording_events, recordings_dir, replay_recording_full,
    summarize_session_results, tune_fall_params, upsert_session_label, FallReplaySessionResult,
    ParsedRecording,
};
use wifi_densepose_sensing_server::multinode::{FallParamsFile, FallTuningParams, MultiNodeAnalyzer};

#[derive(Parser, Debug)]
#[command(
    name = "fall-tuner",
    about = "SafeWave Fall Detection Replay Engine & Parameter Tuner (Hướng 1)"
)]
struct Cli {
    /// Custom directory containing .jsonl CSI recordings and fall_manifest.json
    #[arg(long)]
    dir: Option<PathBuf>,

    /// Do not load data/calibration.json during replay (cold empty baseline mode)
    #[arg(long, default_value_t = false)]
    no_calib: bool,

    #[command(subcommand)]
    cmd: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// List discovered recording sessions paired with manifest labels & train/test splits
    List {
        #[arg(long, default_value_t = false)]
        json: bool,
    },
    /// Assign canonical fall/non-fall label and session/day split to a recording
    Label {
        #[arg(long)]
        id: String,
        #[arg(long)]
        label: String,
        #[arg(long, default_value = "train")]
        split: String,
        #[arg(long)]
        day: Option<String>,
        #[arg(long)]
        notes: Option<String>,
    },
    /// Replay recorded .jsonl files through FallEngine and report per-session triggers & metrics
    Replay {
        #[arg(long, default_value = "all")]
        split: String,
        #[arg(long)]
        params: Option<PathBuf>,
        #[arg(long, default_value_t = false)]
        baseline: bool,
        #[arg(long, default_value_t = false)]
        json: bool,
        #[arg(long)]
        trace_id: Option<String>,
    },
    /// Run grid + local parameter sweep on train sessions and evaluate before/after on train & test
    Tune {
        #[arg(long, default_value_t = 240)]
        max_random: usize,
        #[arg(long, default_value_t = false)]
        save: bool,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long, default_value_t = false)]
        json: bool,
    },
}

fn print_replay_table(title: &str, results: &[FallReplaySessionResult], params: &FallTuningParams) {
    println!("\n=== {title} ===");
    println!(
        "{:<34} {:<10} {:<6} {:<10} {:>6} {:>7} {:>8} {:>7} {:<5} {:<8}",
        "Session ID", "Label", "Split", "Mode", "Dur(s)", "Impact", "Alert(s)", "Lat(s)", "Res", "MonTks"
    );
    println!("{}", "-".repeat(110));
    for r in results {
        let imp = r
            .first_impact_secs
            .map(|v| format!("{v:.2}"))
            .unwrap_or_else(|| "-".into());
        let al = r
            .first_alert_secs
            .map(|v| format!("{v:.2}"))
            .unwrap_or_else(|| "-".into());
        let lat = r
            .alert_latency_secs
            .map(|v| format!("{v:.2}"))
            .unwrap_or_else(|| "-".into());
        let mode_short = if r.replay_mode == "raw_csi" {
            "raw_csi"
        } else {
            "legacy_su"
        };
        println!(
            "{:<34} {:<10} {:<6} {:<10} {:>6.2} {:>7} {:>8} {:>7} {:<5} {:>8}",
            r.session_id, r.label, r.split, mode_short, r.duration_secs, imp, al, lat, r.outcome, r.monitoring_ticks
        );
    }
    let metrics = summarize_session_results(title, results, params);
    println!(
        "Summary: TP={} FP={} TN={} FN={} | Precision={:.1}% Recall={:.1}% F1={:.1}% | Obj={:.3}",
        metrics.tp,
        metrics.fp,
        metrics.tn,
        metrics.fn_count,
        metrics.precision * 100.0,
        metrics.recall * 100.0,
        metrics.f1 * 100.0,
        metrics.objective_score
    );
}

fn main() {
    let cli = Cli::parse();
    let rec_dir = cli.dir.unwrap_or_else(recordings_dir);
    let load_calib = !cli.no_calib;

    match cli.cmd {
        Command::List { json } => {
            let sessions = discover_fall_sessions(&rec_dir);
            if json {
                println!("{}", serde_json::to_string_pretty(&sessions).unwrap());
                return;
            }
            println!("Recordings dir: {}", rec_dir.display());
            println!(
                "{:<34} {:<10} {:<6} {:<6} {:<11} {:>7} {:>7} {:<8}",
                "Session ID", "Label", "Fall?", "Split", "Day", "Dur(s)", "Frames", "RawCSI?"
            );
            println!("{}", "-".repeat(100));
            for s in &sessions {
                println!(
                    "{:<34} {:<10} {:<6} {:<6} {:<11} {:>7.2} {:>7} {:<8}",
                    s.session_id,
                    s.label,
                    if s.is_fall { "yes" } else { "no" },
                    s.split,
                    s.day,
                    s.duration_secs,
                    s.frame_count,
                    if s.has_raw_csi { "raw_csi" } else { "legacy" }
                );
            }
        }
        Command::Label {
            id,
            label,
            split,
            day,
            notes,
        } => {
            match upsert_session_label(&rec_dir, &id, &label, &split, day.as_deref(), notes.as_deref()) {
                Ok(entry) => {
                    println!(
                        "Updated label: id={} label={} is_fall={} split={} day={}",
                        entry.session_id, entry.label, entry.is_fall, entry.split, entry.day
                    );
                }
                Err(e) => {
                    eprintln!("Error updating label: {e}");
                    std::process::exit(1);
                }
            }
        }
        Command::Replay {
            split,
            params,
            baseline,
            json,
            trace_id,
        } => {
            let mut active_params = FallTuningParams::default();
            if !baseline {
                let path = params.unwrap_or_else(MultiNodeAnalyzer::fall_params_path);
                if let Ok(raw) = std::fs::read_to_string(&path) {
                    if let Ok(pf) = serde_json::from_str::<FallParamsFile>(&raw) {
                        active_params = pf.params.sanitized();
                    }
                }
            }
            let filter_split = split.trim().to_ascii_lowercase();
            let sessions = discover_fall_sessions(&rec_dir);
            let mut results = Vec::new();
            for meta in sessions {
                if meta.split == "ignore" {
                    continue;
                }
                if filter_split != "all" && meta.split != filter_split {
                    continue;
                }
                match load_recording_events(&meta) {
                    Ok(rec) => {
                        results.push(replay_recording_full(&rec, &active_params, load_calib));
                    }
                    Err(e) => eprintln!("Skipping {}: {e}", meta.file_name),
                }
            }
            if json {
                let metrics = summarize_session_results(&filter_split, &results, &active_params);
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "params": active_params,
                        "metrics": metrics,
                        "sessions": results,
                    }))
                    .unwrap()
                );
                return;
            }
            print_replay_table(&format!("Replay ({filter_split})"), &results, &active_params);
            if let Some(tid) = trace_id {
                for r in &results {
                    if r.session_id.contains(&tid) {
                        println!("\n--- TRACE {} ---", r.session_id);
                        for line in &r.trace_lines {
                            println!("{line}");
                        }
                    }
                }
            }
        }
        Command::Tune {
            max_random,
            save,
            out,
            json,
        } => {
            let sessions = discover_fall_sessions(&rec_dir);
            let mut parsed: Vec<ParsedRecording> = Vec::new();
            for meta in &sessions {
                if meta.split == "ignore" {
                    continue;
                }
                match load_recording_events(meta) {
                    Ok(rec) => parsed.push(rec),
                    Err(e) => eprintln!("Skipping {}: {e}", meta.file_name),
                }
            }
            if parsed.is_empty() {
                eprintln!("No replayable .jsonl files found in {}", rec_dir.display());
                std::process::exit(1);
            }
            let base = FallTuningParams::default();
            let target_path = out.unwrap_or_else(MultiNodeAnalyzer::fall_params_path);
            let save_opt = if save { Some(target_path.as_path()) } else { None };
            match tune_fall_params(&parsed, &base, max_random, load_calib, save_opt) {
                Ok(resp) => {
                    if json {
                        println!("{}", serde_json::to_string_pretty(&resp).unwrap());
                        return;
                    }
                    for w in &resp.warnings {
                        println!("[!] {w}");
                    }
                    println!(
                        "Split method: {} | Candidates evaluated: {}",
                        resp.evaluation.split_method, resp.evaluation.candidates_evaluated
                    );
                    print_replay_table(
                        "Train BEFORE (Default)",
                        &resp.train_sessions_before,
                        &resp.baseline_params,
                    );
                    print_replay_table(
                        "Train AFTER (Tuned)",
                        &resp.train_sessions_after,
                        &resp.best_params,
                    );
                    if !resp.test_sessions_after.is_empty() {
                        print_replay_table(
                            "Test BEFORE (Holdout)",
                            &resp.test_sessions_before,
                            &resp.baseline_params,
                        );
                        print_replay_table(
                            "Test AFTER (Holdout)",
                            &resp.test_sessions_after,
                            &resp.best_params,
                        );
                    }
                    println!("\nBest parameters:");
                    println!("{}", serde_json::to_string_pretty(&resp.best_params).unwrap());
                    if resp.saved_to_disk {
                        println!("\nSaved tuned fall params to {}", resp.params_path);
                    } else {
                        println!("\nDry run (not saved). Re-run with --save to write {}", target_path.display());
                    }
                }
                Err(e) => {
                    eprintln!("Tuning error: {e}");
                    std::process::exit(1);
                }
            }
        }
    }
}
