//! Fiyat kaynakları. Ham yanıtlar `private/raw/<sha256>.json` altında saklanır.

use std::{collections::BTreeMap, fs, path::Path, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde_json::Value;

use crate::ledger::sha256_hex;

pub type Closes = BTreeMap<Date, f64>;

pub struct Fetched {
    pub closes: Closes,
    pub raw_sha256: String,
}

pub fn http() -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(60))
        .user_agent("Mozilla/5.0")
        .build()?)
}

fn fetch(url: &str, raw_dir: &Path) -> Result<(Vec<u8>, String)> {
    let body = http()?
        .get(url)
        .send()?
        .error_for_status()?
        .bytes()?
        .to_vec();
    let sha = sha256_hex(&body);
    fs::create_dir_all(raw_dir)?;
    fs::write(raw_dir.join(format!("{sha}.json")), &body)?;
    Ok((body, sha))
}

pub fn yahoo_daily(symbol: &str, from: Date, to: Date, raw_dir: &Path) -> Result<Fetched> {
    let epoch = |d: Date| -> Result<i64> {
        Ok(d.to_zoned_datetime(TimeZone::UTC)?.timestamp().as_second())
    };
    let url = format!(
        "https://query1.finance.yahoo.com/v8/finance/chart/{}?period1={}&period2={}&interval=1d",
        symbol.replace('^', "%5E"),
        epoch(from)?,
        epoch(to.tomorrow()?)?
    );
    let (body, raw_sha256) = fetch(&url, raw_dir).with_context(|| format!("Yahoo {symbol}"))?;
    Ok(Fetched {
        closes: parse_yahoo(&body)?,
        raw_sha256,
    })
}

/// Aynı seans için birden çok satır gelirse sonuncusu (canlı satır) kalır; bugünün
/// satırı bu yüzden kesinleşmiş kapanış sayılmaz, çağıran geçmiş tarihleri kullanmalıdır.
pub fn parse_yahoo(body: &[u8]) -> Result<Closes> {
    let json: Value = serde_json::from_slice(body)?;
    let result = &json["chart"]["result"][0];
    let tz = result["meta"]["exchangeTimezoneName"]
        .as_str()
        .context("Yahoo yanıtında saat dilimi yok")?;
    let tz = TimeZone::get(tz)?;
    let stamps = result["timestamp"].as_array().context("Yahoo: timestamp")?;
    let closes = result["indicators"]["quote"][0]["close"]
        .as_array()
        .context("Yahoo: close")?;
    ensure!(stamps.len() == closes.len(), "Yahoo: satır sayıları farklı");
    let mut out = Closes::new();
    for (stamp, close) in stamps.iter().zip(closes) {
        let Some(close) = close.as_f64() else {
            continue;
        };
        let stamp = Timestamp::from_second(stamp.as_i64().context("Yahoo: zaman")?)?;
        out.insert(stamp.to_zoned_datetime(tz.clone()).date(), close);
    }
    Ok(out)
}

pub fn is_yatirim_xu100(from: Date, to: Date, raw_dir: &Path) -> Result<Fetched> {
    let url = format!(
        "https://www.isyatirim.com.tr/_Layouts/15/IsYatirim.Website/Common/ChartData.aspx/IndexHistoricalAll?period=1440&from={}000000&to={}235959&endeks=XU100",
        from.strftime("%Y%m%d"),
        to.strftime("%Y%m%d")
    );
    // Sunucu aynı isteğe bazen ortası boş yanıt veriyor; boşluklu yanıt kullanılmaz.
    let mut gap = None;
    for _ in 0..4 {
        let (body, raw_sha256) = fetch(&url, raw_dir).context("İş Yatırım XU100")?;
        let closes = parse_is_yatirim(&body)?;
        gap = first_gap(&closes);
        if gap.is_none() {
            return Ok(Fetched { closes, raw_sha256 });
        }
    }
    bail!("İş Yatırım: yanıtta veri boşluğu var: {gap:?}")
}

/// Bayram tatillerinden uzun ilk boşluk.
fn first_gap(closes: &Closes) -> Option<(Date, Date)> {
    let days = closes.keys().copied();
    days.clone()
        .zip(days.skip(1))
        .find(|(a, b)| (*b - *a).get_days() > 14)
}

pub fn parse_is_yatirim(body: &[u8]) -> Result<Closes> {
    let json: Value = serde_json::from_slice(body)?;
    let tz = TimeZone::get("Europe/Istanbul")?;
    json["data"]
        .as_array()
        .context("İş Yatırım: data")?
        .iter()
        .map(|row| {
            let ms = row[0].as_i64().context("İş Yatırım: zaman")?;
            let close = row[1].as_f64().context("İş Yatırım: kapanış")?;
            let day = Timestamp::from_millisecond(ms)?
                .to_zoned_datetime(tz.clone())
                .date();
            Ok((day, close))
        })
        .collect()
}
