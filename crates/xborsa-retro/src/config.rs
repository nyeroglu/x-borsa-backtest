//! Sabitlenmiş kaynaklar ve test kuralları (`configs/retro-stocknet.json`).

use std::{collections::BTreeMap, fs, path::Path};

use anyhow::{Context, Result};
use jiff::civil::{Date, Time};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub stocknet: StockNet,
    pub finbert: FinBert,
    pub panel: Panel,
    pub alphas: Vec<f64>,
    pub portfolio: Portfolio,
    pub hac_lag: usize,
    pub bootstrap: Bootstrap,
    pub seed: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StockNet {
    pub repo: String,
    pub commit: String,
    pub license: String,
    pub price_manifest_sha256: String,
    pub tweet_manifest_sha256: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FinBert {
    pub repo: String,
    pub revision: String,
    pub license: String,
    pub max_length: usize,
    pub files: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Panel {
    pub first_day: Date,
    pub last_day: Date,
    /// New York saati.
    pub decision_time: Time,
    pub test_year: i16,
    pub validation_months: i32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Portfolio {
    pub fraction: f64,
    pub cost_bp: Vec<f64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bootstrap {
    pub block_days: usize,
    pub repeats: usize,
}

pub fn load(root: &Path) -> Result<Config> {
    let path = root.join("configs/retro-stocknet.json");
    let body = fs::read(&path).with_context(|| path.display().to_string())?;
    serde_json::from_slice(&body).with_context(|| path.display().to_string())
}
