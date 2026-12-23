//! Fiyat ve X özellikleri. Hepsi hedef haftadan önce biten veriden üretilir.

use anyhow::{Result, ensure};
use jiff::{ToSpan, civil::Date};

use crate::{
    prices::Closes,
    xcounts::{Daily, Kind, Market},
};

pub const INDEX_PRICE: [&str; 4] = ["ret5", "ret20", "ret60", "vol20"];
pub const INDEX_X: [&str; 7] = [
    "ret5", "ret20", "ret60", "vol20", "att", "bull_dev", "bull_chg",
];
pub const COMMODITY: [&str; 4] = ["ret5_z", "ret20_z", "ret60_z", "log_vol20"];
/// En uzun özellik 60 seanslık getiridir.
pub const CLOSES: usize = 61;
pub const HISTORY_WEEKS: i64 = 26;

/// Son 61 kapanıştan `[ret5, ret20, ret60, vol20]`; geçersiz girdide `None`.
pub fn price(closes: &[f64]) -> Option<[f64; 4]> {
    let last = closes.get(closes.len().checked_sub(CLOSES)?..)?;
    if last.iter().any(|c| *c <= 0.0) {
        return None;
    }
    let ret = |h: usize| (last[60] / last[60 - h]).ln();
    let daily: Vec<f64> = last[40..].windows(2).map(|w| (w[1] / w[0]).ln()).collect();
    let mean = daily.iter().sum::<f64>() / 20.0;
    let vol = (daily.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / 19.0).sqrt();
    (vol >= 1e-8).then(|| [ret(5), ret(20), ret(60), vol])
}

/// Vadeli kontrat: getiriler oynaklığa bölünür.
pub fn commodity([r5, r20, r60, vol]: [f64; 4]) -> [f64; 4] {
    let z = |r: f64, h: f64| r / (vol * h.sqrt());
    [z(r5, 5.0), z(r20, 20.0), z(r60, 60.0), vol.ln()]
}

/// `[att, bull_dev, bull_chg]`. Pencere `saturday` ile başlar ve `days` gün sürer (tam
/// hafta 7); önceki 26 hafta aynı uzunlukta pencereyle hesaplanır. Pencere hedef
/// haftanın pazartesisinden önce bitmelidir.
pub fn x(
    daily: &Daily,
    market: Market,
    saturday: Date,
    days: i64,
    target_monday: Date,
) -> Result<[f64; 3]> {
    ensure!((1..=7).contains(&days), "X penceresi 1–7 gün olmalı");
    let feature_end = saturday.checked_add((days - 1).days())?;
    ensure!(
        feature_end < target_monday,
        "X penceresi ({feature_end}) hedef haftaya ({target_monday}) taşıyor"
    );
    let sum = |kind: Kind, start: Date| -> Result<f64> {
        let mut total = 0;
        for offset in 0..days {
            let day = start.checked_add(offset.days())?;
            let count = daily.get(&(market, kind)).and_then(|m| m.get(&day));
            ensure!(count.is_some(), "X sayımı eksik: {market:?} {kind:?} {day}");
            total += count.copied().unwrap_or_default();
        }
        Ok(total as f64)
    };
    // 0 bu hafta, 1..=26 önceki haftalar.
    let mut att = Vec::with_capacity(27);
    let mut bull = Vec::with_capacity(27);
    for back in 0..=HISTORY_WEEKS {
        let start = saturday.checked_sub((back * 7).days())?;
        att.push(sum(Kind::Total, start)?.ln_1p());
        bull.push(((sum(Kind::Bull, start)? + 1.0) / (sum(Kind::Bear, start)? + 1.0)).ln());
    }
    let past = |v: &[f64]| v[1..].iter().sum::<f64>() / HISTORY_WEEKS as f64;
    Ok([
        att[0] - past(&att),
        bull[0] - past(&bull),
        bull[0] - bull[1],
    ])
}

pub fn upto(closes: &Closes, day: Date) -> Vec<f64> {
    closes.range(..=day).map(|(_, c)| *c).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;
    use std::collections::BTreeMap;

    #[test]
    fn price_features_match_definition() {
        let closes: Vec<f64> = (0..70)
            .map(|i| if i % 2 == 0 { 100.0 } else { 110.0 })
            .collect();
        let [r5, r20, r60, vol] = price(&closes).unwrap();
        let step = 1.1_f64.ln();
        assert!((r5 - step).abs() < 1e-12 && r20.abs() < 1e-12 && r60.abs() < 1e-12);
        // 20 getiri ±step, ortalama 0: s² = 20·step²/19.
        assert!((vol - step * (20.0_f64 / 19.0).sqrt()).abs() < 1e-12);
        let z = commodity([r5, r20, r60, vol]);
        assert!((z[0] - r5 / (vol * 5.0_f64.sqrt())).abs() < 1e-12);
        assert!(price(&closes[..60]).is_none());
        assert!(price(&[100.0; 61]).is_none());
        let mut zero = closes;
        zero[65] = 0.0;
        assert!(price(&zero).is_none());
    }

    #[test]
    fn x_window_never_touches_target_week() {
        let mut daily = Daily::new();
        for (kind, n) in [(Kind::Total, 100_u64), (Kind::Bull, 30), (Kind::Bear, 10)] {
            let mut days = BTreeMap::new();
            let mut d = date(2026, 5, 2);
            while d <= date(2026, 12, 25) {
                let this_week = d >= date(2026, 12, 12);
                days.insert(d, if this_week { n * 2 } else { n });
                d = d.tomorrow().unwrap();
            }
            daily.insert((Market::US, kind), days);
        }
        // 25 Aralık'ta biten hedef haftanın penceresi 12–18 Aralık'tır.
        let monday = date(2026, 12, 21);
        let [att, dev, chg] = x(&daily, Market::US, date(2026, 12, 12), 7, monday).unwrap();
        assert!((att - (1401.0_f64 / 701.0).ln()).abs() < 1e-12);
        let expected = (421.0_f64 / 141.0).ln() - (211.0_f64 / 71.0).ln();
        assert!((dev - expected).abs() < 1e-12 && (chg - expected).abs() < 1e-12);
        let leak = x(&daily, Market::US, date(2026, 12, 19), 7, monday).unwrap_err();
        assert!(leak.to_string().contains("taşıyor"));
        let gap = x(&daily, Market::US, date(2026, 12, 26), 7, date(2027, 1, 4)).unwrap_err();
        assert!(gap.to_string().contains("eksik"));
    }
}
