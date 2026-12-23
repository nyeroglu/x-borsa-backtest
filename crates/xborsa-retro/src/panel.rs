//! Karar günü × hisse satırları: özellikler ve etiket.

use std::{collections::HashMap, ops::Range};

use anyhow::{Context, Result, ensure};
use serde::Serialize;
use xborsa_core::ledger::sha256_hex;

use crate::{
    data::{Bar, Prices, Tweets},
    finbert::Probs,
    stats::{mean, rng, sd, shuffle},
};

/// Volatilite ve ortalama hacim penceresi.
const WINDOW: usize = 20;

pub const P: Range<usize> = 0..6;
pub const A: Range<usize> = 6..9;
pub const T: Range<usize> = 9..12;
/// `T`nin aynı günün hisseleri arasında karıştırılmış hâli.
pub const T_SHUFFLED: Range<usize> = 12..15;

/// Sütun adları, `Row::x` sırasıyla.
pub const FEATURES: [&str; 12] = [
    "ret1",
    "ret5",
    "ret20",
    "vol20",
    "log_volume_ratio20",
    "universe_ret1",
    "log1p_posts",
    "log1p_posts_change",
    "has_post",
    "sentiment_mean",
    "sentiment_sd",
    "positive_share",
];

pub struct Row {
    /// Karar günü; etiket `day + 1` seansının 09:30 açılışında gerçekleşir.
    pub day: usize,
    pub ticker: usize,
    pub x: [f64; 15],
    pub ret: f64,
    pub up: bool,
}

#[derive(Serialize, Default)]
pub struct RowCounts {
    /// Hisse × karar günü.
    pub candidates: usize,
    /// Karar gününden önce 21 kesintisiz kapanış yok.
    pub dropped_short_history: usize,
    /// Son 20 getirinin sapması `< 1e-8`.
    pub dropped_flat_price: usize,
    /// `t` veya `t+1` açılışı yok.
    pub dropped_no_open: usize,
    pub used: usize,
    pub used_without_post: usize,
    pub tickers_used: usize,
}

/// Bugünden önceki kapanışlardan fiyat özellikleri (evren getirisi hariç).
fn price_features(history: &[Bar]) -> Option<[f64; 5]> {
    let closes = &history[history.len() - WINDOW - 1..];
    let last = closes[WINDOW].adj_close;
    let back = |h: usize| (last / closes[WINDOW - h].adj_close).ln();
    let daily: Vec<f64> = closes
        .windows(2)
        .map(|w| (w[1].adj_close / w[0].adj_close).ln())
        .collect();
    let vol = sd(&daily);
    if vol < 1e-8 {
        return None;
    }
    // Az işlem gören hisselerde sıfır hacimli günler var; +1 logaritmayı sonlu tutar.
    let volumes: Vec<f64> = closes[1..].iter().map(|b| b.volume).collect();
    let volume = ((closes[WINDOW].volume + 1.0) / (mean(&volumes) + 1.0)).ln();
    Some([back(1), back(5), back(20), vol, volume])
}

/// Gönderi yoksa 0, 0, 0. Duygu = olumlu − olumsuz olasılık.
fn text_features(probs: &[Probs]) -> [f64; 3] {
    if probs.is_empty() {
        return [0.0; 3];
    }
    let score: Vec<f64> = probs.iter().map(|[pos, neg, _]| pos - neg).collect();
    let positive = probs
        .iter()
        .filter(|[pos, neg, neu]| pos > neg && pos > neu)
        .count();
    [
        mean(&score),
        sd(&score),
        positive as f64 / probs.len() as f64,
    ]
}

/// Satırlar gün, sonra hisse sırasındadır.
pub fn build(
    prices: &Prices,
    tweets: &Tweets,
    sentiment: &HashMap<String, Probs>,
    days: Range<usize>,
    seed: u64,
) -> Result<(Vec<Row>, RowCounts)> {
    let probs = tweets
        .texts
        .iter()
        .map(|t| sentiment.get(&sha256_hex(t.as_bytes())).copied())
        .collect::<Option<Vec<Probs>>>()
        .context("duygu dosyası eksik; `xborsa-retro sentiment` komutunu tamamlayın")?;
    let posts = |ticker, day| tweets.by_cell.get(&(ticker, day)).map_or(&[][..], |v| v);
    let mut rng = rng(seed);
    let mut rows: Vec<Row> = Vec::new();
    let mut counts = RowCounts::default();
    let mut used = vec![false; prices.tickers.len()];
    for day in days {
        let first = rows.len();
        for (ticker, bars) in prices.bars.iter().enumerate() {
            counts.candidates += 1;
            let history: Option<Vec<Bar>> = bars[day - WINDOW - 1..day].iter().copied().collect();
            let Some(history) = history else {
                counts.dropped_short_history += 1;
                continue;
            };
            let Some(price) = price_features(&history) else {
                counts.dropped_flat_price += 1;
                continue;
            };
            let (Some(open), Some(next)) = (bars[day], bars[day + 1]) else {
                counts.dropped_no_open += 1;
                continue;
            };
            let today = posts(ticker, day);
            let log_posts = (today.len() as f64).ln_1p();
            let before = (posts(ticker, day - 1).len() as f64).ln_1p();
            let today: Vec<Probs> = today.iter().map(|&i| probs[i]).collect();
            let mut x = [0.0; 15];
            x[..5].copy_from_slice(&price);
            x[6] = log_posts;
            x[7] = log_posts - before;
            x[8] = f64::from(!today.is_empty());
            x[T].copy_from_slice(&text_features(&today));
            counts.used_without_post += usize::from(today.is_empty());
            used[ticker] = true;
            rows.push(Row {
                day,
                ticker,
                x,
                ret: next.adj_open / open.adj_open - 1.0,
                up: false,
            });
        }
        let today = &mut rows[first..];
        ensure!(!today.is_empty(), "{}: satır yok", prices.sessions[day]);
        let average = |f: fn(&Row) -> f64| today.iter().map(f).sum::<f64>() / today.len() as f64;
        let universe = average(|r| r.x[0]);
        let benchmark = average(|r| r.ret);
        let mut text: Vec<[f64; 3]> = today.iter().map(|r| [r.x[9], r.x[10], r.x[11]]).collect();
        shuffle(&mut text, &mut rng);
        for (row, text) in today.iter_mut().zip(text) {
            row.x[5] = universe;
            row.x[T_SHUFFLED].copy_from_slice(&text);
            row.up = row.ret > benchmark;
        }
    }
    counts.used = rows.len();
    counts.tickers_used = used.iter().filter(|u| **u).count();
    Ok((rows, counts))
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;
    use crate::data::TweetCounts;

    /// 3 hisse, 26 seans; karar günü 22.
    fn sample() -> (Prices, Tweets, HashMap<String, Probs>) {
        let start = date(2014, 1, 1);
        let sessions: Vec<_> = start.series(jiff::Span::new().days(1)).take(26).collect();
        let bar = |ticker: usize, day: usize| Bar {
            adj_open: 100.0 + (ticker * day) as f64,
            adj_close: 100.0 + ((ticker + 2) * day % 7) as f64,
            volume: 1000.0,
        };
        let bars = (0..3)
            .map(|t| (0..26).map(|d| Some(bar(t, d))).collect())
            .collect();
        let prices = Prices {
            tickers: ["A", "B", "C"].map(str::to_owned).to_vec(),
            sessions,
            bars,
        };
        let texts = vec!["iyi".to_owned(), "kötü".to_owned()];
        let sentiment = [("iyi", [0.8, 0.1, 0.1]), ("kötü", [0.1, 0.7, 0.2])]
            .map(|(t, p)| (sha256_hex(t.as_bytes()), p))
            .into();
        let tweets = Tweets {
            counts: TweetCounts::default(),
            texts,
            by_cell: [((1, 22), vec![0, 1]), ((1, 21), vec![1])].into(),
        };
        (prices, tweets, sentiment)
    }

    #[test]
    fn features_use_only_the_past_and_the_label_beats_the_universe() {
        let (mut prices, tweets, sentiment) = sample();
        let (rows, _) = build(&prices, &tweets, &sentiment, 22..23, 42).unwrap();
        // Açılıştan açılışa: 0, 1/122, 2/144 → ortalama 0,0074.
        assert_eq!(
            rows.iter().map(|r| r.up).collect::<Vec<_>>(),
            [false, true, true]
        );
        let b = &rows[1].x;
        assert!((b[6] - 3f64.ln()).abs() < 1e-12);
        assert!((b[7] - (3f64.ln() - 2f64.ln())).abs() < 1e-12);
        assert!((b[9] - 0.05).abs() < 1e-12);
        assert!((b[10] - 1.3 / 2f64.sqrt()).abs() < 1e-12);
        assert_eq!(b[11], 0.5);
        assert_eq!(rows[0].x[A], [0.0; 3]);
        assert_eq!(rows[0].x[T], [0.0; 3]);

        // Karar gününün kapanışı/hacmi ve sonraki seans özellikleri değiştirmez.
        for bars in &mut prices.bars {
            for (offset, bar) in bars[22..].iter_mut().flatten().enumerate() {
                bar.adj_close *= 3.0;
                bar.volume = 1.0;
                bar.adj_open *= 1.0 + offset as f64;
            }
        }
        let (again, _) = build(&prices, &tweets, &sentiment, 22..23, 42).unwrap();
        for (a, b) in rows.iter().zip(&again) {
            assert_eq!(a.x, b.x);
        }
    }

    #[test]
    fn rows_without_next_open_or_history_are_dropped() {
        let (mut prices, tweets, sentiment) = sample();
        prices.bars[0][23] = None;
        prices.bars[1][5] = None;
        let (rows, counts) = build(&prices, &tweets, &sentiment, 22..23, 42).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].ticker, 2);
        assert_eq!(
            (counts.dropped_no_open, counts.dropped_short_history),
            (1, 1)
        );
    }
}
