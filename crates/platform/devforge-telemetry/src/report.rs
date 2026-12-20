//! What is sent.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Facts about the product every report carries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
    pub version: String,
    pub os: String,
    pub arch: String,
    pub locale: String,
}

impl Meta {
    pub fn current(version: &str, locale: &str) -> Self {
        Self {
            version: version.to_string(),
            os: std::env::consts::OS.to_string(),
            arch: std::env::consts::ARCH.to_string(),
            locale: locale.to_string(),
        }
    }
}

/// Feature use and timings over a period.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageReport {
    pub schema: u32,
    pub installation: String,
    pub meta: Meta,
    pub from_ms: u64,
    pub to_ms: u64,
    pub counters: BTreeMap<String, u64>,
    /// Counts per bucket of [`BUCKETS_MS`](crate::BUCKETS_MS), the last for longer ones.
    pub histograms: BTreeMap<String, Vec<u64>>,
}

/// A panic, with paths and quoted text removed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrashReport {
    pub schema: u32,
    pub meta: Meta,
    pub at_ms: u64,
    pub thread: String,
    pub message: String,
    pub location: String,
    pub frames: Vec<String>,
}

/// A new random installation id: 16 random bytes in hex.
pub fn installation_id() -> String {
    let mut bytes = [0u8; 16];
    if getrandom::fill(&mut bytes).is_err() {
        // Without randomness reports cannot be told apart, which is anonymous too.
        return "0".repeat(32);
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
