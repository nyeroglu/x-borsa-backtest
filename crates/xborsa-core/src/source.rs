//! `verify --source`: kapanışları yeniden indirir; `private/` varsa ham girdileri denetler.

use std::{collections::BTreeMap, fs, path::Path};

use anyhow::{Context, Result, ensure};
use jiff::{ToSpan, civil::Date};
use serde_json::Value;

use crate::{
    ledger::{Event, State, list_of, sha256_hex, str_of},
    prices::{self, Closes},
    weekly,
};

#[derive(Default)]
pub struct Checks {
    pub errors: Vec<String>,
    /// İndirilemeyen veya eksik kaynaklar: geçti sayılmaz.
    pub failed: Vec<String>,
    pub notes: Vec<String>,
}

impl Checks {
    pub fn print(&self) {
        for n in &self.notes {
            println!("  {n}");
        }
        for e in &self.errors {
            println!("  HATA: {e}");
        }
        for e in &self.failed {
            println!("  DENETLENEMEDİ: {e}");
        }
        let verdict = if !self.errors.is_empty() {
            "BAŞARISIZ"
        } else if self.failed.is_empty() {
            "GEÇTİ"
        } else {
            "DENETLENEMEDİ"
        };
        println!("KAYNAK: {verdict}");
    }
}

/// Kaynaklar arasında kabul edilen göreli fark (yuvarlama payı).
const TOLERANCE: f64 = 1e-3;

pub fn audit(root: &Path, state: &State, events: &[Event]) -> Checks {
    let mut out = Checks::default();
    indexes(state, &mut out);
    let private = root.join("private");
    let weekly = |e: &&Event| e.kind == "forecast" && e.payload().get("week").is_some();
    if !events.iter().any(|e| weekly(&e)) {
        return out;
    }
    if !private.join("weeks").is_dir() {
        out.notes.push(
            "emtia sonuç fiyatları, ham X ve AI yanıtları: DENETLENMEDİ (`private/` verilmedi)"
                .into(),
        );
        return out;
    }
    for ev in events {
        let checked = match ev.kind.as_str() {
            "forecast" if weekly(&ev) => inputs(root, &private, ev),
            "settlement" | "correction" => outcomes(&private.join("raw"), ev, &mut out.notes),
            _ => Ok(()),
        };
        if let Err(e) = checked {
            out.errors.push(format!("{}: {e:#}", ev.dir_name()));
        }
    }
    out
}

/// Sonuçta yazılı kaynak fiyatları, özeti verilen ham yanıttan yeniden okunur.
fn outcomes(raw: &Path, ev: &Event, notes: &mut Vec<String>) -> Result<()> {
    for item in list_of(ev.payload(), "items")? {
        let id = str_of(item, "forecast_id")?;
        for (name, source) in item["sources"].as_object().context("`sources` yok")? {
            if name == "official" {
                notes.push(format!("{id}: resmî belge elle denetlenmeli"));
                continue;
            }
            let sha = str_of(source, "raw_sha256")?;
            let path = raw.join(format!("{sha}.json"));
            hash_is(&path, sha)?;
            let body = fs::read(&path)?;
            let same = if let Some(day) = name.strip_prefix("cnbc-") {
                prices::parse_cnbc(&body, day.parse()?)? == source["price"].as_f64()
            } else {
                let table = match name.as_str() {
                    "yahoo" => prices::parse_yahoo(&body)?,
                    "isyatirim" => prices::parse_is_yatirim(&body)?,
                    _ => prices::parse_fred(&body)?,
                };
                // Sonuçsuz kalan hedefte seans tarihleri yazılı değildir.
                ["base", "end"].iter().enumerate().all(|(i, end)| {
                    let day = item[end]["date"].as_str().and_then(|d| d.parse().ok());
                    let close = source["closes"][i].as_f64();
                    close.is_none() || day.is_none_or(|d: Date| table.get(&d).copied() == close)
                })
            };
            ensure!(same, "{id}: `{name}` fiyatı ham yanıttan farklı");
        }
    }
    Ok(())
}

/// Endeks sonuçlarını herkesin erişebildiği kaynaktan yeniden denetler.
fn indexes(state: &State, out: &mut Checks) {
    let raw = std::env::temp_dir().join("xborsa-source");
    for asset in ["SP500", "BIST100"] {
        let settled: Vec<(&String, &Value)> = state
            .settled
            .iter()
            .filter(|(id, s)| state.targets[*id].asset == asset && s.item.get("end").is_some())
            .map(|(id, s)| (id, &s.item))
            .collect();
        for (id, s) in &state.settled {
            if state.targets[id].asset == asset && s.item.get("end").is_none() {
                let status = &s.item["status"];
                out.notes
                    .push(format!("{id}: {status}, analiz dışında; elle bakılmalı"));
            }
        }
        let days: Result<Vec<Date>> = settled
            .iter()
            .flat_map(|(_, i)| [&i["base"], &i["end"]])
            .map(|v| Ok(str_of(v, "date")?.parse()?))
            .collect();
        let Some((from, to)) = days
            .ok()
            .and_then(|d| Some((*d.iter().min()?, *d.iter().max()?)))
        else {
            out.notes.push(format!("{asset}: sonuçlanan hedef yok"));
            continue;
        };
        let from = from.checked_sub(5.days()).unwrap_or(from);
        let mut tables: BTreeMap<&str, Closes> = BTreeMap::new();
        let got = if asset == "SP500" {
            [
                ("yahoo", prices::yahoo_daily("^GSPC", from, to, &raw)),
                ("fred", prices::fred_sp500(from, &raw)),
            ]
        } else {
            [
                ("isyatirim", prices::is_yatirim_xu100(from, to, &raw)),
                ("yahoo", prices::yahoo_daily("XU100.IS", from, to, &raw)),
            ]
        };
        let primary = got[0].0;
        for (name, table) in got {
            match table {
                Ok(t) => {
                    tables.insert(name, t.closes);
                }
                Err(e) => out.notes.push(format!("{asset} {name}: {e:#}")),
            }
        }
        for (id, item) in &settled {
            let used = match item["status"].as_str() {
                Some("official") => {
                    out.notes
                        .push(format!("{id}: resmî belge elle denetlenmeli"));
                    continue;
                }
                Some("secondary") => "fred",
                _ => primary,
            };
            // Tek kaynakla sonuçlanan hedefte hangi kaynağın kullanıldığı `closes` alanındadır.
            let used = [used, "fred", "yahoo"]
                .into_iter()
                .find(|n| item["sources"][*n]["closes"].is_array())
                .unwrap_or(used);
            let Some(table) = tables.get(used) else {
                out.failed.push(format!("{id}: {used} indirilemedi"));
                continue;
            };
            if let Err(e) = compare(item, table) {
                out.errors.push(format!("{id} ({used}): {e:#}"));
            }
        }
        out.notes.push(format!(
            "{asset}: {} sonuç yeniden indirildi",
            settled.len()
        ));
    }
}

fn compare(item: &Value, table: &Closes) -> Result<()> {
    let mut found = Vec::new();
    for end in ["base", "end"] {
        let day: Date = str_of(&item[end], "date")?.parse()?;
        let ours = item[end]["close"].as_f64().context("kapanış yok")?;
        let theirs = *table
            .get(&day)
            .with_context(|| format!("{day} kapanışı kaynakta yok"))?;
        ensure!(
            ((ours - theirs) / theirs).abs() < TOLERANCE,
            "{day}: defterde {ours}, kaynakta {theirs}"
        );
        found.push(theirs);
    }
    ensure!(
        item["y"] == u8::from(found[1] > found[0]),
        "yeniden indirilen fiyatların yönü farklı"
    );
    Ok(())
}

fn hash_is(path: &Path, expected: &str) -> Result<()> {
    let data = fs::read(path).with_context(|| path.display().to_string())?;
    ensure!(
        sha256_hex(&data) == expected,
        "{}: özet farklı",
        path.display()
    );
    Ok(())
}

fn inputs(root: &Path, private: &Path, ev: &Event) -> Result<()> {
    let payload = ev.payload();
    let week = str_of(payload, "week")?;
    let dir = private.join("weeks").join(week);
    for item in list_of(payload, "items")? {
        let id = str_of(item, "forecast_id")?;
        let raw = str_of(item, "raw_sha256")?;
        hash_is(&private.join("raw").join(format!("{raw}.json")), raw)?;
        weekly::audit_input(root, week, item).with_context(|| id.to_owned())?;
        if let Some(sha) = item["x_sha256"].as_str() {
            hash_is(&dir.join("x.json"), sha)?;
        }
    }
    if let Some(sha) = payload["prompt_sha256"].as_str() {
        hash_is(&private.join("llm").join(week).join("prompt.txt"), sha)?;
        let who = list_of(payload, "items")?[0]["p_up"]
            .as_object()
            .and_then(|m| m.keys().next())
            .context("tahminci yok")?;
        for (n, sha) in list_of(payload, "attempts_sha256")?.iter().enumerate() {
            let path = private.join("llm").join(week).join(who);
            let sha = sha.as_str().context("özet metin değil")?;
            hash_is(&path.join(format!("{}.json", n + 1)), sha)?;
        }
    }
    Ok(())
}
