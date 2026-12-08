//! SafeWave / WiFi-DensePose Sensing Server library.
//!
//! Core runtime modules:
//! - `vital_signs`: FFT-based breathing & heart-rate estimator
//! - `multinode`: 3-node ESP32-S3 CSI fusion, 2D RTI, and 3-phase fall detection
//! - `stage3_ml`: Synchronized 3-node feature extraction, Random Forest count & zone classifier
//! - `telegram`: Telegram escalation state machine & remote acknowledgment integration
//! - `fall_tuner`: Fall session manifest, CSI replay engine & parameter optimizer

pub mod vital_signs;
pub mod multinode;
pub mod stage3_ml;
pub mod telegram;
pub mod fall_tuner;
