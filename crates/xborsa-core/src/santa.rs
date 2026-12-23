//! Noel Baba rallisi: tarihsel oran tahmini.

use std::{collections::BTreeMap, fs, path::Path};

use anyhow::{Context, Result, ensure};
use jiff::{
    Timestamp,
    civil::{Date, date},
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{
    calendar,
    ledger::{Event, Ledger, list_of, public_pem, sha256_hex, str_of},
    prices::{self, Closes},
};

pub const CONFIG: &str = "configs/santa-2026.json";
const PLAN: &str = "docs/analysis-plan-santa.md";

#[derive(Deserialize)]
pub struct Config {
    pub series: String,
    pub forecaster: String,
    pub deadline: Timestamp,
    pub settle_after: Timestamp,
    pub settle_due: Timestamp,
    pub p0: f64,
    pub december_sessions: usize,
    pub january_sessions: usize,
    pub history_file: String,
    pub markets: Vec<Market>,
}

#[derive(Deserialize)]
pub struct Market {
    pub forecast_id: String,
    pub asset: String,
    pub first_season: i16,
    pub last_season: i16,
    pub holidays: Vec<Date>,
}

#[derive(Serialize, Deserialize, PartialEq, Debug)]
pub struct Season {
    pub asset: String,
    pub season: i16,
    pub base_date: Date,
    pub base_close: f64,
    pub end_date: Date,
    pub end_close: f64,
    pub up: u8,
    pub source: String,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Count {
    pub up: u32,
    pub years: u32,
}

impl Count {
    pub fn p_up(self) -> f64 {
        f64::from(self.up + 1) / f64::from(self.years + 2)
    }
}

pub fn config(root: &Path) -> Result<Config> {
    Ok(serde_json::from_slice(&fs::read(root.join(CONFIG))?)?)
}

/// Geçmişi yeniden indirir ve sezon sezon hesaplar.
pub fn download(root: &Path, cfg: &Config) -> Result<(Vec<Season>, BTreeMap<String, String>)> {
    let raw = root.join("private/raw");
    let mut rows = Vec::new();
    let mut hashes = BTreeMap::new();
    for m in &cfg.markets {
        let from = date(m.first_season, 12, 1);
        let to = date(m.last_season + 1, 1, 31);
        match m.asset.as_str() {
            "SP500" => {
                let got = prices::yahoo_daily("^GSPC", from, to, &raw)?;
                hashes.insert("yahoo:^GSPC".into(), got.raw_sha256);
                rows.extend(seasons(
                    cfg,
                    m,
                    m.first_season..=m.last_season,
                    &got.closes,
                    "yahoo",
                )?);
            }
            "BIST100" => {
                let old = prices::yahoo_daily("XU100.IS", from, to, &raw)?;
                // Yahoo, 25 Aralık 2017'den itibaren açık olan 25 Aralık seanslarını boş verir.
                let new = prices::is_yatirim_xu100(date(2017, 12, 1), to, &raw)?;
                hashes.insert("yahoo:XU100.IS".into(), old.raw_sha256);
                hashes.insert("isyatirim:XU100".into(), new.raw_sha256);
                rows.extend(seasons(
                    cfg,
                    m,
                    m.first_season..=2016,
                    &old.closes,
                    "yahoo",
                )?);
                rows.extend(seasons(
                    cfg,
                    m,
                    2017..=m.last_season,
                    &new.closes,
                    "isyatirim",
                )?);
            }
            other => anyhow::bail!("bilinmeyen varlık: {other}"),
        }
    }
    Ok((rows, hashes))
}

fn seasons(
    cfg: &Config,
    m: &Market,
    years: std::ops::RangeInclusive<i16>,
    closes: &Closes,
    source: &str,
) -> Result<Vec<Season>> {
    years
        .map(|season| {
            let days: Vec<Date> = closes
                .range(date(season, 12, 1)..=date(season + 1, 1, 31))
                .map(|(d, _)| *d)
                .collect();
            let (base_date, end_date) =
                calendar::rally_window(&days, season, cfg.december_sessions, cfg.january_sessions)?;
            let (base_close, end_close) = (closes[&base_date], closes[&end_date]);
            Ok(Season {
                asset: m.asset.clone(),
                season,
                base_date,
                base_close,
                end_date,
                end_close,
                up: (end_close > base_close).into(),
                source: source.into(),
            })
        })
        .collect()
}

pub fn write_history(root: &Path, cfg: &Config, rows: &[Season]) -> Result<()> {
    let mut out = csv::Writer::from_path(root.join(&cfg.history_file))?;
    for row in rows {
        out.serialize(row)?;
    }
    Ok(out.flush()?)
}

pub fn read_history(root: &Path, cfg: &Config) -> Result<Vec<Season>> {
    let mut file = csv::Reader::from_path(root.join(&cfg.history_file))?;
    Ok(file.deserialize().collect::<Result<_, _>>()?)
}

/// Dosyadaki `up` sütununa güvenmez; kapanışlardan yeniden sayar.
pub fn count(rows: &[Season], m: &Market) -> Result<Count> {
    let mine: Vec<&Season> = rows.iter().filter(|r| r.asset == m.asset).collect();
    ensure!(
        mine.iter()
            .map(|r| r.season)
            .eq(m.first_season..=m.last_season),
        "{}: sezon listesi eksik veya sırasız",
        m.asset
    );
    let mut up = 0;
    for r in &mine {
        let rose = r.end_close > r.base_close;
        ensure!(
            u8::from(rose) == r.up,
            "{} {}: `up` yanlış",
            m.asset,
            r.season
        );
        up += u32::from(rose);
    }
    Ok(Count {
        up,
        years: u32::try_from(mine.len())?,
    })
}

pub fn register(ledger: &Ledger) -> Result<String> {
    let root = &ledger.root;
    let cfg = config(root)?;
    ensure!(
        Timestamp::now() < cfg.deadline,
        "son an geçti: {}",
        cfg.deadline
    );
    let saved = read_history(root, &cfg)?;
    let (fresh, raw) = download(root, &cfg)?;
    let shape = |rows: &[Season]| -> Vec<_> {
        let key = |r: &Season| (r.asset.clone(), r.season, r.base_date, r.end_date, r.up);
        rows.iter().map(key).collect()
    };
    ensure!(
        shape(&fresh) == shape(&saved),
        "yeniden indirilen sezonlar dosyadan farklı"
    );
    let mut counts = BTreeMap::new();
    for m in &cfg.markets {
        let (a, b) = (count(&saved, m)?, count(&fresh, m)?);
        ensure!(
            a == b,
            "{}: yeniden indirilen veri {b:?}, dosya {a:?}",
            m.asset
        );
        counts.insert(&m.asset, json!({"up": a.up, "years": a.years}));
    }
    let targets = cfg
        .markets
        .iter()
        .map(|m| {
            let year = m.last_season + 1;
            let days = calendar::sessions(date(year, 12, 1), date(year + 1, 1, 31), &m.holidays);
            let (base, end) =
                calendar::rally_window(&days, year, cfg.december_sessions, cfg.january_sessions)?;
            Ok(json!({
                "forecast_id": m.forecast_id,
                "asset": m.asset,
                "base_session": base,
                "end_session": end,
                "deadline": cfg.deadline,
                "settle_after": cfg.settle_after,
                "settle_due": cfg.settle_due,
            }))
        })
        .collect::<Result<Vec<_>>>()?;
    let files = [
        CONFIG,
        PLAN,
        &cfg.history_file,
        "ledger/trust/digicert.pem",
        "ledger/trust/freetsa.pem",
        "ledger/trust/rekor.pub",
    ]
    .map(|path| Ok(json!({"path": path, "sha256": sha256_hex(&fs::read(root.join(path))?)})))
    .into_iter()
    .collect::<Result<Vec<_>>>()?;
    let matrix: Vec<_> = cfg
        .markets
        .iter()
        .map(|m| json!([m.forecast_id, cfg.forecaster]))
        .collect();
    let payload = json!({
        "series": cfg.series,
        "public_key_pem": public_pem(ledger.signing_key()?.verifying_key())?,
        "targets": targets,
        "matrix": matrix,
        "files": files,
        "history": {"counts": counts, "raw_sha256": raw},
        "rules": {
            "outcome": "end_close > base_close",
            "p_up": "(up + 1) / (years + 2)",
            "p0": cfg.p0,
            "brier": "(p - y)^2",
            "bet": "p >= p0: up, else not_up; win up (1-p0)/p0, win not_up p0/(1-p0), loss -1, missed -1",
            "timely": "min(TSA genTime) < deadline and Rekor integratedTime < deadline",
        },
    });
    ledger.append("registration", payload)
}

pub fn forecast(ledger: &Ledger) -> Result<String> {
    ledger.resume()?;
    let root = &ledger.root;
    let cfg = config(root)?;
    let state = ledger.state()?;
    ensure!(
        state.series.contains(&cfg.series),
        "önce `xborsa santa register`"
    );
    let done = |m: &Market| {
        state
            .cells
            .contains_key(&(m.forecast_id.clone(), cfg.forecaster.clone()))
    };
    if cfg.markets.iter().all(done) {
        return Ok("tahminler zaten defterde".into());
    }
    if Timestamp::now() >= cfg.deadline {
        let cells: Vec<_> = cfg
            .markets
            .iter()
            .filter(|m| !done(m))
            .map(|m| json!([m.forecast_id, cfg.forecaster]))
            .collect();
        return ledger.append(
            "missed",
            json!({"cells": cells, "reason": "deadline_passed"}),
        );
    }
    let rows = read_history(root, &cfg)?;
    let items = cfg
        .markets
        .iter()
        .map(|m| {
            let c = count(&rows, m)?;
            let p = c.p_up();
            Ok(json!({
                "forecast_id": m.forecast_id,
                "asset": m.asset,
                "contract": null,
                "features": {"up": c.up, "years": c.years},
                "p_up": {&cfg.forecaster: p},
                "p0": cfg.p0,
                "bet": if p >= cfg.p0 { "up" } else { "not_up" },
            }))
        })
        .collect::<Result<Vec<_>>>()?;
    let payload = json!({
        "series": cfg.series,
        "data_cutoff": date(cfg.markets[0].last_season + 1, 1, 31),
        "history_sha256": sha256_hex(&fs::read(root.join(&cfg.history_file))?),
        "items": items,
    });
    ledger.append("forecast", payload)
}

/// Ralli tahminlerini depodaki sezon dosyasından yeniden hesaplar.
pub fn audit(root: &Path, events: &[Event]) -> Vec<String> {
    let mine = |e: &&Event| {
        e.kind == "forecast"
            && e.payload()["series"]
                .as_str()
                .is_some_and(|s| s.starts_with("santa-"))
    };
    events
        .iter()
        .filter(mine)
        .filter_map(|ev| {
            audit_one(root, ev)
                .err()
                .map(|e| format!("{}: {e:#}", ev.dir_name()))
        })
        .collect()
}

fn audit_one(root: &Path, ev: &Event) -> Result<()> {
    let cfg = config(root)?;
    let rows = read_history(root, &cfg)?;
    for item in list_of(ev.payload(), "items")? {
        let id = str_of(item, "forecast_id")?;
        let m = cfg
            .markets
            .iter()
            .find(|m| m.forecast_id == id)
            .context("yapılandırmada olmayan ralli hedefi")?;
        let c = count(&rows, m)?;
        let p = c.p_up();
        let bet = if p >= cfg.p0 { "up" } else { "not_up" };
        ensure!(
            item["features"] == json!({"up": c.up, "years": c.years})
                && item["p_up"][&cfg.forecaster] == p
                && item["p0"] == cfg.p0
                && item["bet"] == bet,
            "{id}: tahmin tarihsel orandan yeniden üretilemedi"
        );
    }
    Ok(())
}
