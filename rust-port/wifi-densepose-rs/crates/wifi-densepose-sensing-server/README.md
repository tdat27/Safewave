# wifi-densepose-sensing-server

[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-green.svg)](../../../../LICENSE)

Lightweight Axum server for SafeWave real-time Wi-Fi CSI sensing, multi-node fusion, fall detection, and Telegram escalation.

## Overview

`wifi-densepose-sensing-server` receives ESP32-S3 CSI UDP frames (`0xC5110001` / `0xC5110002`) on port `5005`, synchronizes up to three nodes onto a `10 Hz` grid, runs the 6-step fall detector and 2D RTI grid estimation, serves [`ui/live-focus.html`](../../../../ui/live-focus.html) over HTTP (`:8080`), and streams live updates over WebSocket (`:8765`).

## Modules & Binaries

| Item | Description |
|---|---|
| `src/main.rs` (`sensing-server`) | Axum HTTP/WS server, UDP CSI ingestion, calibration/recording endpoints |
| `src/multinode.rs` | 3-node synchronization, AGC/Hampel/EMA filtering, 16×16 RTI grid, 6-step fall detector |
| `src/fall_tuner.rs` & `src/bin/fall_tuner.rs` (`fall-tuner`) | Offline `.jsonl` session replay and threshold parameter sweep |
| `src/stage3_ml.rs` | 40-feature extraction and Random Forest presence / room-zone classifiers |
| `src/telegram.rs` | Countdown escalation (`10/20/30 s`) and bridge to `scripts/telegram_alert.py` |
| `src/vital_signs.rs` | Bandpass/FFT breathing (`0.1–0.5 Hz`) and heart-rate (`0.8–2.0 Hz`) estimation |

## Quick Start

```bash
cd rust-port/wifi-densepose-rs

# Run unit & integration tests
cargo test -p wifi-densepose-sensing-server --no-default-features

# Start sensing server for ESP32-S3 nodes
cargo run -p wifi-densepose-sensing-server --no-default-features -- \
  --source esp32 --udp-port 5005 --http-port 8080 --ws-port 8765 \
  --tick-ms 100 --ui-path ../../ui --bind-addr 0.0.0.0

# Run offline replay tuner
cargo run -p wifi-densepose-sensing-server --bin fall-tuner --no-default-features -- replay --split all
```

## Related Crate

- [`wifi-densepose-wifiscan`](../wifi-densepose-wifiscan) — Multi-BSSID Wi-Fi scanning adapters and pipeline
