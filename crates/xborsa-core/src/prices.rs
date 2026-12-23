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
    let sha = store_raw(&body, raw_dir)?;
    Ok((body, sha))
}

/// Sunucu "böyle bir sembol yok" dedi; ağ hatası veya hız sınırı değildir.
pub fn not_found(e: &anyhow::Error) -> bool {
    e.chain()
        .filter_map(|c| c.downcast_ref::<reqwest::Error>())
        .any(|c| c.status() == Some(reqwest::StatusCode::NOT_FOUND))
}

fn store_raw(body: &[u8], raw_dir: &Path) -> Result<String> {
    let sha = sha256_hex(body);
    fs::create_dir_all(raw_dir)?;
    fs::write(raw_dir.join(format!("{sha}.json")), body)?;
    Ok(sha)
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

/// Aynı seans için ikinci satır canlı fiyattır ve atılır. Tek başına duran canlı satır
/// burada ayırt edilemez; çağıran `finalized` ile denetlemelidir.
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
        out.entry(stamp.to_zoned_datetime(tz.clone()).date())
            .or_insert(close);
    }
    Ok(out)
}

pub fn is_yatirim_xu100(from: Date, to: Date, raw_dir: &Path) -> Result<Fetched> {
    let url = format!(
        "https://www.isyatirim.com.tr/_Layouts/15/IsYatirim.Website/Common/ChartData.aspx/IndexHistoricalAll?period=1440&from={}000000&to={}235959&endeks=XU100",
        from.strftime("%Y%m%d"),
        to.strftime("%Y%m%d")
    );
    // Sunucu aynı isteğe bazen ortası veya başı boş yanıt veriyor; boşluklu yanıt kullanılmaz.
    let mut gap = None;
    for _ in 0..4 {
        let (body, raw_sha256) = fetch(&url, raw_dir).context("İş Yatırım XU100")?;
        let closes = parse_is_yatirim(&body)?;
        gap = first_gap(from, &closes);
        if gap.is_none() {
            return Ok(Fetched { closes, raw_sha256 });
        }
    }
    bail!("İş Yatırım: yanıtta veri boşluğu var: {gap:?}")
}

/// Bayram tatillerinden uzun ilk boşluk.
fn first_gap(from: Date, closes: &Closes) -> Option<(Date, Date)> {
    let days = std::iter::once(from).chain(closes.keys().copied());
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

/// Kapanış, borsanın yerel saatiyle ertesi gün 01:00'den sonra kesinleşmiş sayılır.
/// Bütün borsalarda seans bitiminden en az 6 saat sonrasıdır.
pub fn finalized(session: Date, asset: &str, now: Timestamp) -> Result<bool> {
    let tz = if asset == "BIST100" {
        "Europe/Istanbul"
    } else {
        "America/New_York"
    };
    Ok(now >= session.tomorrow()?.at(1, 0, 0, 0).in_tz(tz)?.timestamp())
}

/// FRED yalnız `curl` User-Agent'ına yanıt veriyor.
pub fn fred_sp500(from: Date, raw_dir: &Path) -> Result<Fetched> {
    let url = format!("https://fred.stlouisfed.org/graph/fredgraph.csv?id=SP500&cosd={from}");
    let body = http()?
        .get(url)
        .header("User-Agent", "curl/8.7.1")
        .send()?
        .error_for_status()?
        .bytes()?;
    let raw_sha256 = store_raw(&body, raw_dir)?;
    Ok(Fetched {
        closes: parse_fred(&body)?,
        raw_sha256,
    })
}

pub fn parse_fred(body: &[u8]) -> Result<Closes> {
    let mut out = Closes::new();
    for row in csv::Reader::from_reader(body).records() {
        let row = row?;
        let (day, close) = (&row[0], &row[1]);
        // Tatil günleri boş veya nokta gelir.
        if let Ok(close) = close.parse() {
            out.insert(day.parse()?, close);
        }
    }
    ensure!(!out.is_empty(), "FRED: veri yok");
    Ok(out)
}

/// CNBC anlık yanıtından `session` gününün fiyatı: önce uzlaşma, yoksa son işlem.
pub fn cnbc_close(symbol: &str, session: Date, raw_dir: &Path) -> Result<(Option<f64>, String)> {
    let url = format!(
        "https://quote.cnbc.com/quote-html-webservice/restQuote/symbolType/symbol?symbols={}&requestMethod=itv&noform=1&fund=1&exthrs=1&output=json",
        symbol.replace('@', "%40")
    );
    let (body, sha) = fetch(&url, raw_dir).with_context(|| format!("CNBC {symbol}"))?;
    Ok((parse_cnbc(&body, session)?, sha))
}

pub fn parse_cnbc(body: &[u8], session: Date) -> Result<Option<f64>> {
    let json: Value = serde_json::from_slice(body)?;
    let quote = &json["FormattedQuoteResult"]["FormattedQuote"][0];
    let price = |field: &str| quote[field].as_str()?.replace(',', "").parse::<f64>().ok();
    let on = |field: &str| {
        quote[field]
            .as_str()
            .is_some_and(|t| t.starts_with(&session.to_string()))
    };
    Ok(if on("settleDate") {
        price("settlePrice")
    } else if on("last_time") {
        price("last")
    } else {
        None
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    #[test]
    fn live_duplicate_row_is_dropped() {
        let body = br#"{"chart":{"result":[{"meta":{"exchangeTimezoneName":"America/New_York"},
            "timestamp":[1797829200,1797915600,1797976800],
            "indicators":{"quote":[{"close":[10.0,11.0,99.0]}]}}]}}"#;
        let closes = parse_yahoo(body).unwrap();
        assert_eq!(closes[&date(2026, 12, 22)], 11.0);
        assert_eq!(closes.len(), 2);
    }

    #[test]
    fn cnbc_price_must_belong_to_the_session() {
        let body = br#"{"FormattedQuoteResult":{"FormattedQuote":[{"last":"3,613.20",
            "last_time":"2026-12-23T07:56:50.000-0500","settleDate":"2026-12-22","settlePrice":"3607.30"}]}}"#;
        assert_eq!(parse_cnbc(body, date(2026, 12, 22)).unwrap(), Some(3607.3));
        assert_eq!(parse_cnbc(body, date(2026, 12, 23)).unwrap(), Some(3613.2));
        assert_eq!(parse_cnbc(body, date(2026, 12, 18)).unwrap(), None);
    }

    #[test]
    fn close_is_final_only_after_local_night() {
        let at = |s: &str| s.parse::<Timestamp>().unwrap();
        let friday = date(2027, 1, 8);
        assert!(!finalized(friday, "GC", at("2027-01-09T05:59:59Z")).unwrap());
        assert!(finalized(friday, "GC", at("2027-01-09T06:00:00Z")).unwrap());
        assert!(finalized(friday, "BIST100", at("2027-01-08T22:00:00Z")).unwrap());
    }
}
