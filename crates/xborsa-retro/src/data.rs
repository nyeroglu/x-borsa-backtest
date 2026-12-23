//! StockNet ham fiyatları ve gönderileri; gönderi → karar günü ataması.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::Path,
};

use anyhow::{Context, Result, ensure};
use jiff::{Timestamp, civil::Date, civil::Time, fmt::strtime, tz::TimeZone};
use serde::{Deserialize, Serialize, de::IgnoredAny};

use crate::{
    config::Config,
    fetch::{check, stocknet_dir, walk},
};

#[derive(Clone, Copy)]
pub struct Bar {
    pub adj_open: f64,
    pub adj_close: f64,
    pub volume: f64,
}

pub struct Prices {
    /// Kod sırasında.
    pub tickers: Vec<String>,
    /// Bütün hisselerdeki tarihlerin birleşimi.
    pub sessions: Vec<Date>,
    /// `bars[hisse][seans]`
    pub bars: Vec<Vec<Option<Bar>>>,
}

#[derive(Deserialize)]
struct PriceRow {
    #[serde(rename = "Date")]
    date: Date,
    #[serde(rename = "Open")]
    open: f64,
    #[serde(rename = "Close")]
    close: f64,
    #[serde(rename = "Adj Close")]
    adj_close: f64,
    #[serde(rename = "Volume")]
    volume: f64,
}

pub fn prices(root: &Path, cfg: &Config) -> Result<Prices> {
    let mut raw = BTreeMap::new();
    let found = walk(&stocknet_dir(root).join("price/raw"), |path, body| {
        let ticker = path.file_stem().and_then(|s| s.to_str()).context("ad")?;
        let mut rows = BTreeMap::new();
        let mut reader = csv::Reader::from_reader(body);
        let header = reader.headers()?.clone();
        for record in reader.records() {
            let record = record?;
            // Yahoo fiyatı olmayan günü `null` yazar; o seans eksik sayılır.
            if record.get(1) == Some("null") {
                continue;
            }
            let row: PriceRow = record.deserialize(Some(&header))?;
            ensure!(
                row.open > 0.0 && row.close > 0.0 && row.adj_close > 0.0 && row.volume >= 0.0,
                "geçersiz fiyat: {}",
                row.date
            );
            let bar = Bar {
                adj_open: row.open * row.adj_close / row.close,
                adj_close: row.adj_close,
                volume: row.volume,
            };
            ensure!(rows.insert(row.date, bar).is_none(), "yinelenen gün");
        }
        raw.insert(ticker.to_owned(), rows);
        Ok(())
    })?;
    check("price/raw", &cfg.stocknet.price_manifest_sha256, &found)?;
    let sessions: BTreeSet<Date> = raw.values().flat_map(|rows| rows.keys().copied()).collect();
    let sessions: Vec<Date> = sessions.into_iter().collect();
    let bars = raw
        .values()
        .map(|rows| sessions.iter().map(|d| rows.get(d).copied()).collect())
        .collect();
    Ok(Prices {
        tickers: raw.into_keys().collect(),
        sessions,
        bars,
    })
}

/// Her seansın karar anı (New York saati).
pub fn cutoffs(sessions: &[Date], at: Time) -> Result<Vec<Timestamp>> {
    let tz = TimeZone::get("America/New_York")?;
    sessions
        .iter()
        .map(|d| Ok(d.to_datetime(at).to_zoned_datetime(tz.clone())?.timestamp()))
        .collect()
}

/// `(önceki karar, karar]` aralığına düşen seans; ilk aralığın öncesi ve son karardan
/// sonrası `None`.
pub fn session_of(cutoffs: &[Timestamp], at: Timestamp) -> Option<usize> {
    let i = cutoffs.partition_point(|c| *c < at);
    (1..cutoffs.len()).contains(&i).then_some(i)
}

#[derive(Deserialize)]
struct RawTweet {
    created_at: String,
    id_str: String,
    text: String,
    retweeted_status: Option<IgnoredAny>,
}

#[derive(Serialize, Default)]
pub struct TweetCounts {
    pub lines: usize,
    pub unreadable: usize,
    /// Aynı `(ticker, id_str)`.
    pub duplicates: usize,
    pub unique: usize,
    /// Tekil gönderiler içinde; panelde tutulur.
    pub retweets: usize,
    pub outside_panel_windows: usize,
    pub used: usize,
    pub used_retweets: usize,
    pub used_distinct_texts: usize,
}

pub struct Tweets {
    pub counts: TweetCounts,
    /// Yinelenmeyen metinler.
    pub texts: Vec<String>,
    /// `(hisse, seans)` → `texts` sıra numaraları.
    pub by_cell: HashMap<(usize, usize), Vec<usize>>,
}

/// Panel günlerinin ve ilk günün değişimi için bir önceki seansın gönderileri.
pub fn tweets(root: &Path, cfg: &Config, prices: &Prices) -> Result<Tweets> {
    let cutoffs = cutoffs(&prices.sessions, cfg.panel.decision_time)?;
    let days = panel_days(&prices.sessions, cfg)?;
    let wanted = days.start - 1..days.end;
    let mut counts = TweetCounts::default();
    let mut seen: HashSet<(usize, String)> = HashSet::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut texts = Vec::new();
    let mut by_cell: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    let found = walk(&stocknet_dir(root).join("tweet/raw"), |path, body| {
        let ticker = path.iter().next().and_then(|s| s.to_str()).context("ad")?;
        let ticker = prices
            .tickers
            .binary_search_by(|t| t.as_str().cmp(ticker))
            .ok()
            .with_context(|| format!("{ticker}: fiyat dosyası yok"))?;
        for line in body.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
            counts.lines += 1;
            let Ok(tweet) = serde_json::from_slice::<RawTweet>(line) else {
                counts.unreadable += 1;
                continue;
            };
            if !seen.insert((ticker, tweet.id_str)) {
                counts.duplicates += 1;
                continue;
            }
            counts.unique += 1;
            let retweet = usize::from(tweet.retweeted_status.is_some());
            counts.retweets += retweet;
            let at = created_at(&tweet.created_at)?;
            let Some(day) = session_of(&cutoffs, at).filter(|d| wanted.contains(d)) else {
                counts.outside_panel_windows += 1;
                continue;
            };
            counts.used += 1;
            counts.used_retweets += retweet;
            let text = *index.entry(tweet.text).or_insert_with_key(|text| {
                texts.push(text.clone());
                texts.len() - 1
            });
            by_cell.entry((ticker, day)).or_default().push(text);
        }
        Ok(())
    })?;
    check("tweet/raw", &cfg.stocknet.tweet_manifest_sha256, &found)?;
    counts.used_distinct_texts = texts.len();
    Ok(Tweets {
        counts,
        texts,
        by_cell,
    })
}

fn created_at(text: &str) -> Result<Timestamp> {
    Ok(strtime::parse("%a %b %d %H:%M:%S %z %Y", text)?.to_timestamp()?)
}

/// Panelin karar günleri (seans sıra numaraları).
pub fn panel_days(sessions: &[Date], cfg: &Config) -> Result<std::ops::Range<usize>> {
    let start = sessions.partition_point(|d| *d < cfg.panel.first_day);
    let end = sessions.partition_point(|d| *d <= cfg.panel.last_day);
    ensure!(
        start > 0 && start < end && end < sessions.len(),
        "fiyatlar panel dönemini kapsamıyor"
    );
    Ok(start..end)
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    #[test]
    fn nine_oclock_belongs_to_today_one_second_later_to_next_session() {
        // Yaz saati 9 Mart 2014 Pazar başladı: Cuma 09:00 = 14:00Z, Pazartesi 09:00 = 13:00Z.
        let sessions = [
            date(2014, 3, 6),
            date(2014, 3, 7),
            date(2014, 3, 10),
            date(2014, 3, 11),
        ];
        let cuts = cutoffs(&sessions, Time::constant(9, 0, 0, 0)).unwrap();
        let day = |text| session_of(&cuts, created_at(text).unwrap());
        assert_eq!(day("Fri Mar 07 14:00:00 +0000 2014"), Some(1));
        assert_eq!(day("Fri Mar 07 14:00:01 +0000 2014"), Some(2));
        assert_eq!(day("Sun Mar 09 07:30:00 +0000 2014"), Some(2));
        assert_eq!(day("Mon Mar 10 13:00:00 +0000 2014"), Some(2));
        assert_eq!(day("Mon Mar 10 13:00:01 +0000 2014"), Some(3));
        // İlk seansın penceresi bilinmez; son karardan sonrası panel dışıdır.
        assert_eq!(day("Thu Mar 06 14:00:00 +0000 2014"), None);
        assert_eq!(day("Tue Mar 11 13:00:01 +0000 2014"), None);
    }

    #[test]
    fn winter_time_change_moves_the_cutoff() {
        // 2 Kasım 2014 Pazar: Cuma 09:00 = 13:00Z, Pazartesi 09:00 = 14:00Z.
        let sessions = [date(2014, 10, 30), date(2014, 10, 31), date(2014, 11, 3)];
        let cuts = cutoffs(&sessions, Time::constant(9, 0, 0, 0)).unwrap();
        let day = |text| session_of(&cuts, created_at(text).unwrap());
        assert_eq!(day("Fri Oct 31 13:00:00 +0000 2014"), Some(1));
        assert_eq!(day("Fri Oct 31 13:00:01 +0000 2014"), Some(2));
        assert_eq!(day("Mon Nov 03 14:00:00 +0000 2014"), Some(2));
        assert_eq!(day("Mon Nov 03 14:00:01 +0000 2014"), None);
    }
}
