# CLAUDE.md — SafeWave

## Project Overview

**SafeWave** is a privacy-first, camera-free indoor safety and fall-detection prototype using 2.4 GHz Wi-Fi Channel State Information (CSI) from three ESP32-S3 nodes and a local Rust processing server.

## Repository Structure

- `firmware/esp32-csi-node/` — ESP-IDF v5.2 C firmware for ESP32-S3 nodes (NVS runtime node ID `1..3`, BSSID lock, 64-subcarrier LLTF CSI capture, TDM UDP scheduling, CPU1 edge DSP) and `provision.py`
- `rust-port/wifi-densepose-rs/` — Rust workspace containing 2 crates:
  - `crates/wifi-densepose-sensing-server/` — Axum HTTP/WebSocket server (`sensing-server`), UDP port `5005` receiver, multi-node fusion & 6-step fall detector (`multinode.rs`), offline replay tuner (`fall_tuner.rs`, binary `fall-tuner`), Random Forest room-context classifier (`stage3_ml.rs`), Telegram bridge (`telegram.rs`), and FFT vital signs (`vital_signs.rs`)
  - `crates/wifi-densepose-wifiscan/` — Multi-BSSID RSSI acquisition and scanning adapters (`netsh`, `iw`, CoreWLAN, WLAN API)
- `ui/live-focus.html` — Single-file Realtime Focus web dashboard (HTTP `:8080`, WS `:8765`)
- `scripts/` — Two-way Telegram notifier/listener (`telegram_alert.py`), alert template (`message_template.txt`), and live hardware soak/tap verification tool (`measure_sync_and_tap.py`)
- `data/` — Calibration, room layout, tuned fall parameters, Random Forest bundle, and `.jsonl` CSI recordings (`data/telegram_config.json` is gitignored)
- `typst/` — KHKT report (`main.typ`) and project summary (`tom_tat_du_an.typ`)
- `docs/` — Research log, technical change log, figure generation notebook, and report figures

## Build & Verification Commands

```bash
# Rust tests (235 unit/integration tests + 1 compile doc-test)
cd rust-port/wifi-densepose-rs
cargo test --workspace --no-default-features

# Start sensing server (ESP32 UDP source)
cargo run -p wifi-densepose-sensing-server --no-default-features -- \
  --source esp32 --udp-port 5005 --http-port 8080 --ws-port 8765 \
  --tick-ms 100 --ui-path ../../ui --bind-addr 0.0.0.0

# Offline fall-tuner replay
cargo run -p wifi-densepose-sensing-server --bin fall-tuner --no-default-features -- replay --split all

# Python syntax check
python3 -m py_compile scripts/telegram_alert.py scripts/measure_sync_and_tap.py firmware/esp32-csi-node/provision.py
```

## Security & Repo Rules

- Never commit `data/telegram_config.json`, `nvs*.bin`, `sdkconfig*`, or Wi-Fi credentials.
- Public repository: `https://github.com/tdat27/Safewave`
