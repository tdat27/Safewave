#!/usr/bin/env python3
"""SafeWave real-hardware verification helper (no simulation, live server only).

Reads live telemetry from wifi-densepose-sensing-server (`GET /api/v1/multinode/status`)
to collect real measurements for the two hardware-dependent report items:
1) `--mode soak`: 12-24 h continuous stability, per-node packet rate, packet loss,
   last_sequence reboot detection, inter-node arrival spread, and offline drops.
2) `--mode tap-test`: interactive 20-tap desk knock test logging false monitoring /
   alert triggers on 1-node vs 3-node operation.
"""

from __future__ import annotations

import argparse
import csv
import json
import math
import statistics
import time
import urllib.error
import urllib.request
from collections import defaultdict
from datetime import datetime, timezone
from pathlib import Path
from typing import Any


def fetch_status(base_url: str, timeout_s: float = 2.0) -> dict[str, Any]:
    url = base_url.rstrip("/") + "/api/v1/multinode/status"
    req = urllib.request.Request(url, headers={"Accept": "application/json"})
    with urllib.request.urlopen(req, timeout=timeout_s) as resp:
        data = json.loads(resp.read().decode("utf-8"))
    if "multinode" in data and isinstance(data["multinode"], dict):
        return data["multinode"]
    return data


def percentile(vals: list[float], p: float) -> float:
    if not vals:
        return math.nan
    s = sorted(vals)
    idx = min(len(s) - 1, max(0, int(round((len(s) - 1) * p))))
    return float(s[idx])


def summarize_soak_samples(samples: list[dict[str, Any]]) -> dict[str, Any]:
    if not samples:
        raise ValueError("No soak samples collected")

    per_node_rates: dict[int, list[float]] = defaultdict(list)
    per_node_loss: dict[int, list[float]] = defaultdict(list)
    per_node_jitter: dict[int, list[float]] = defaultdict(list)
    per_node_ages: dict[int, list[float]] = defaultdict(list)
    per_node_online_ticks: dict[int, int] = defaultdict(int)
    per_node_total_ticks: dict[int, int] = defaultdict(int)
    per_node_reboots: dict[int, int] = defaultdict(int)
    prev_seq: dict[int, int] = {}
    prev_frames: dict[int, int] = {}
    spreads_ms: list[float] = []
    false_alerts = 0
    in_alert = False

    for snap in samples:
        nodes = snap.get("nodes", [])
        online_last_seen: list[int] = []
        for n in nodes:
            nid = int(n.get("node_id", 0))
            if nid not in (1, 2, 3):
                continue
            per_node_total_ticks[nid] += 1
            if n.get("online"):
                per_node_online_ticks[nid] += 1
                ls = int(n.get("last_seen_ms", 0))
                if ls > 0:
                    online_last_seen.append(ls)
            per_node_rates[nid].append(float(n.get("packet_rate_hz", 0.0)))
            per_node_loss[nid].append(float(n.get("packet_loss_pct", 0.0)))
            per_node_jitter[nid].append(float(n.get("inter_arrival_jitter_ms", 0.0)))
            per_node_ages[nid].append(float(n.get("age_ms", 0.0)))

            seq = int(n.get("last_sequence", 0))
            fr = int(n.get("frames_received", 0))
            if nid in prev_seq and seq < prev_seq[nid] and prev_seq[nid] < 0xFFFFFF00:
                if fr > 0 and fr != prev_frames.get(nid, fr):
                    per_node_reboots[nid] += 1
            if seq > 0:
                prev_seq[nid] = seq
            prev_frames[nid] = fr

        if len(online_last_seen) == 3:
            spreads_ms.append(float(max(online_last_seen) - min(online_last_seen)))

        fall_status = snap.get("fall", {}).get("status", "normal")
        if fall_status == "alert" and not in_alert:
            false_alerts += 1
            in_alert = True
        elif fall_status != "alert":
            in_alert = False

    node_summary = {}
    for nid in (1, 2, 3):
        rates = per_node_rates[nid]
        losses = per_node_loss[nid]
        jitters = per_node_jitter[nid]
        ages = per_node_ages[nid]
        node_summary[nid] = {
            "samples": per_node_total_ticks[nid],
            "online_ticks": per_node_online_ticks[nid],
            "online_pct": (100.0 * per_node_online_ticks[nid] / per_node_total_ticks[nid])
            if per_node_total_ticks[nid]
            else 0.0,
            "rate_mean_hz": statistics.mean(rates) if rates else 0.0,
            "loss_mean_pct": statistics.mean(losses) if losses else 0.0,
            "loss_p95_pct": percentile(losses, 0.95) if losses else 0.0,
            "jitter_med_ms": statistics.median(jitters) if jitters else 0.0,
            "age_med_ms": statistics.median(ages) if ages else 0.0,
            "age_p95_ms": percentile(ages, 0.95) if ages else 0.0,
            "seq_resets": per_node_reboots[nid],
        }

    return {
        "total_samples": len(samples),
        "all_3_spread_samples": len(spreads_ms),
        "spread_med_ms": statistics.median(spreads_ms) if spreads_ms else math.nan,
        "spread_p95_ms": percentile(spreads_ms, 0.95) if spreads_ms else math.nan,
        "spread_max_ms": max(spreads_ms) if spreads_ms else math.nan,
        "alert_transitions": false_alerts,
        "nodes": node_summary,
    }


def run_soak(args: argparse.Namespace) -> None:
    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    ts_tag = datetime.now().strftime("%Y%m%d_%H%M%S")
    raw_path = out_dir / f"soak_{ts_tag}.jsonl"
    report_path = out_dir / f"soak_{ts_tag}_summary.json"

    end_time = time.monotonic() + args.hours * 3600.0
    samples: list[dict[str, Any]] = []
    errors = 0

    print(f"[soak] Polling {args.url} every {args.interval}s for {args.hours}h -> {raw_path}")
    with raw_path.open("w", encoding="utf-8") as fout:
        while time.monotonic() < end_time:
            try:
                snap = fetch_status(args.url)
                snap["_recorded_at"] = datetime.now(timezone.utc).isoformat()
                fout.write(json.dumps(snap, ensure_ascii=False) + "\n")
                fout.flush()
                samples.append(snap)
            except (urllib.error.URLError, TimeoutError, json.JSONDecodeError) as exc:
                errors += 1
                print(f"[soak] poll error #{errors}: {exc}")
            time.sleep(args.interval)

    summary = summarize_soak_samples(samples)
    summary["poll_errors"] = errors
    summary["hours_requested"] = args.hours
    report_path.write_text(json.dumps(summary, indent=2, ensure_ascii=False), encoding="utf-8")
    print(json.dumps(summary, indent=2, ensure_ascii=False))
    print(f"[soak] Summary saved to {report_path}")


def run_tap_test(args: argparse.Namespace) -> None:
    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    ts_tag = datetime.now().strftime("%Y%m%d_%H%M%S")
    csv_path = out_dir / f"tap_test_{args.config}_{ts_tag}.csv"

    print(
        f"[tap-test] Config={args.config}, trials={args.trials}, watch={args.watch_secs}s/trial -> {csv_path}"
    )
    fields = [
        "trial",
        "config",
        "peak_motion",
        "peak_fused_score",
        "entered_monitoring",
        "triggered_alert",
        "reasons",
    ]
    rows: list[dict[str, Any]] = []
    for trial in range(1, args.trials + 1):
        input(f"\n[Trial {trial}/{args.trials}] Press ENTER right before knocking the desk...")
        t_end = time.monotonic() + args.watch_secs
        peak_motion = 0.0
        peak_fused = 0.0
        entered_mon = False
        trig_alert = False
        reasons: list[str] = []
        while time.monotonic() < t_end:
            snap = fetch_status(args.url)
            nodes = snap.get("nodes", [])
            if nodes:
                peak_motion = max(peak_motion, max(float(n.get("motion_score", 0.0)) for n in nodes))
            fall = snap.get("fall", {})
            peak_fused = max(peak_fused, float(fall.get("fused_score", 0.0)))
            st = fall.get("status", "normal")
            if st == "monitoring":
                entered_mon = True
            elif st == "alert":
                entered_mon = True
                trig_alert = True
            r = fall.get("reason")
            if r and r not in reasons:
                reasons.append(str(r))
            time.sleep(0.1)

        row = {
            "trial": trial,
            "config": args.config,
            "peak_motion": round(peak_motion, 4),
            "peak_fused_score": round(peak_fused, 4),
            "entered_monitoring": int(entered_mon),
            "triggered_alert": int(trig_alert),
            "reasons": " | ".join(reasons),
        }
        rows.append(row)
        print(f"  -> trial {trial}: monitoring={entered_mon}, alert={trig_alert}, peak_fused={peak_fused:.3f}")

    with csv_path.open("w", newline="", encoding="utf-8") as f:
        w = csv.DictWriter(f, fieldnames=fields)
        w.writeheader()
        w.writerows(rows)

    n_mon = sum(r["entered_monitoring"] for r in rows)
    n_alt = sum(r["triggered_alert"] for r in rows)
    print(f"\n[tap-test] Finished {args.trials} trials ({args.config}): monitoring={n_mon}/{args.trials}, alert={n_alt}/{args.trials}")


def run_self_test() -> None:
    fake_samples = [
        {
            "nodes": [
                {"node_id": 1, "online": True, "last_seen_ms": 1000, "packet_rate_hz": 6.2, "packet_loss_pct": 0.0, "inter_arrival_jitter_ms": 18.0, "age_ms": 40, "last_sequence": 100, "frames_received": 10},
                {"node_id": 2, "online": True, "last_seen_ms": 1050, "packet_rate_hz": 6.1, "packet_loss_pct": 1.0, "inter_arrival_jitter_ms": 20.0, "age_ms": 50, "last_sequence": 101, "frames_received": 10},
                {"node_id": 3, "online": True, "last_seen_ms": 1105, "packet_rate_hz": 6.3, "packet_loss_pct": 0.5, "inter_arrival_jitter_ms": 19.0, "age_ms": 45, "last_sequence": 102, "frames_received": 10},
            ],
            "fall": {"status": "normal"},
        },
        {
            "nodes": [
                {"node_id": 1, "online": True, "last_seen_ms": 2000, "packet_rate_hz": 6.2, "packet_loss_pct": 0.0, "inter_arrival_jitter_ms": 18.0, "age_ms": 42, "last_sequence": 10, "frames_received": 11},
                {"node_id": 2, "online": True, "last_seen_ms": 2040, "packet_rate_hz": 6.2, "packet_loss_pct": 1.0, "inter_arrival_jitter_ms": 21.0, "age_ms": 48, "last_sequence": 105, "frames_received": 11},
                {"node_id": 3, "online": True, "last_seen_ms": 2090, "packet_rate_hz": 6.1, "packet_loss_pct": 0.5, "inter_arrival_jitter_ms": 17.0, "age_ms": 52, "last_sequence": 106, "frames_received": 11},
            ],
            "fall": {"status": "alert"},
        },
    ]
    res = summarize_soak_samples(fake_samples)
    assert res["total_samples"] == 2
    assert res["all_3_spread_samples"] == 2
    assert abs(res["spread_med_ms"] - 97.5) < 1e-6
    assert res["alert_transitions"] == 1
    assert res["nodes"][1]["seq_resets"] == 1
    assert res["nodes"][2]["seq_resets"] == 0
    print("SELF_TEST_OK")


def main() -> None:
    parser = argparse.ArgumentParser(description="SafeWave hardware soak & 20-tap verification runner")
    parser.add_argument("--mode", choices=["soak", "tap-test", "self-test"], default="self-test")
    parser.add_argument("--url", default="http://127.0.0.1:8080", help="Sensing server HTTP base URL")
    parser.add_argument("--out-dir", default="docs/evidence", help="Directory to write raw logs and summaries")
    parser.add_argument("--hours", type=float, default=12.0, help="Soak test duration in hours")
    parser.add_argument("--interval", type=float, default=1.0, help="Soak polling interval in seconds")
    parser.add_argument("--config", choices=["1-board", "3-board"], default="3-board", help="Tap-test board config label")
    parser.add_argument("--trials", type=int, default=20, help="Number of desk knock trials")
    parser.add_argument("--watch-secs", type=float, default=4.0, help="Observation window per knock trial")
    args = parser.parse_args()

    if args.mode == "self-test":
        run_self_test()
    elif args.mode == "soak":
        run_soak(args)
    else:
        run_tap_test(args)


if __name__ == "__main__":
    main()
