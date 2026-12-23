//! Sonuçlandırma: kaynak seçimi, skor, sanal bahis ve bunların yeniden hesabı.

use anyhow::{Context, Result, bail, ensure};
use jiff::{Timestamp, ToSpan, civil::Date};
use serde_json::{Map, Value, json};

use crate::{
    ledger::{CellState, Event, State, list_of, str_of},
    stats,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ends {
    pub base: (Date, f64),
    pub end: (Date, f64),
}

impl Ends {
    pub fn up(self) -> bool {
        self.end.1 > self.base.1
    }
}

#[derive(Debug, PartialEq)]
pub struct Outcome {
    pub status: &'static str,
    pub ends: Option<Ends>,
}

/// İkinci kaynak bu kadar gün beklenir.
const WAIT_DAYS: i32 = 7;
/// Bu kadar gün sonra fiyat yoksa hedef çözülemedi sayılır.
const GIVE_UP_DAYS: i32 = 13;

/// `Ok(None)`: bekle. Yön farklıysa `referee` (ABD'de FRED, Türkiye'de İş Yatırım) geçerlidir.
pub fn index_outcome(
    primary: Option<Ends>,
    secondary: Option<Ends>,
    referee_is_secondary: bool,
    age_days: i32,
) -> Option<Outcome> {
    let (status, ends) = match (primary, secondary) {
        (Some(a), Some(b)) if a.up() == b.up() => ("ok", a),
        (Some(_), Some(b)) if referee_is_secondary => ("secondary", b),
        (Some(a), Some(_)) => ("ok", a),
        (Some(a), None) | (None, Some(a)) if age_days >= WAIT_DAYS => ("single_source", a),
        (None, None) if age_days >= GIVE_UP_DAYS => return Some(UNRESOLVED),
        _ => return None,
    };
    Some(Outcome {
        status,
        ends: Some(ends),
    })
}

pub const UNRESOLVED: Outcome = Outcome {
    status: "unresolved",
    ends: None,
};

/// Emtiada iki uçtan birinde %1'i aşan fark resmî uzlaşma fiyatı gerektirir;
/// karar yöne bakmadan verilir. `Err` elle giriş gerektiğini anlatır.
pub fn commodity_outcome(
    yahoo: Option<Ends>,
    cnbc: (Option<f64>, Option<f64>),
    official: Option<Ends>,
    age_days: i32,
) -> Result<Outcome> {
    if let Some(ends) = official {
        return Ok(Outcome {
            status: "official",
            ends: Some(ends),
        });
    }
    let why = match yahoo {
        None => "Yahoo kapanışı eksik".to_owned(),
        Some(y) => {
            let off = |a: f64, b: Option<f64>| b.is_some_and(|b| ((a - b) / b).abs() > 0.01);
            if off(y.base.1, cnbc.0) || off(y.end.1, cnbc.1) {
                format!("Yahoo–CNBC farkı %1'i aşıyor: {y:?}, {cnbc:?}")
            } else {
                let both = cnbc.0.is_some() && cnbc.1.is_some();
                let status = if both { "ok" } else { "single_source" };
                return Ok(Outcome {
                    status,
                    ends: Some(y),
                });
            }
        }
    };
    if age_days >= GIVE_UP_DAYS {
        return Ok(UNRESOLVED);
    }
    bail!("resmî uzlaşma fiyatı girilmeli: {why}")
}

/// Olaya yazılacak kalem. Skorlar yalnız defterdeki tahminlerden hesaplanır.
pub fn item(
    state: &State,
    id: &str,
    contract: Option<&str>,
    outcome: &Outcome,
    sources: Value,
) -> Result<Value> {
    let mut out = json!({
        "forecast_id": id,
        "contract": contract,
        "status": outcome.status,
        "sources": sources,
    });
    if let Some(e) = outcome.ends {
        out["base"] = json!({"date": e.base.0, "close": e.base.1});
        out["end"] = json!({"date": e.end.0, "close": e.end.1});
    }
    for (key, value) in scores(state, id, outcome.status, outcome.ends)? {
        out[key] = value;
    }
    Ok(out)
}

fn scores(
    state: &State,
    id: &str,
    status: &str,
    ends: Option<Ends>,
) -> Result<Vec<(&'static str, Value)>> {
    let Some(ends) = ends else {
        ensure!(
            matches!(status, "unresolved" | "void"),
            "{id}: fiyatsız sonuç: {status}"
        );
        return Ok(vec![
            ("y", Value::Null),
            ("log_return", Value::Null),
            ("scores", json!({})),
            ("bet", Value::Null),
        ]);
    };
    let y = ends.up();
    let official = &state.targets.get(id).context("kayıtsız hedef")?.official;
    let mut scores = Map::new();
    let mut bet = Value::Null;
    for ((_, who), cell) in state
        .cells
        .range((id.to_owned(), String::new())..)
        .take_while(|((cell_id, _), _)| cell_id == id)
    {
        let CellState::Forecast { p, p0, .. } = *cell else {
            if who == official {
                bet = json!({"forecaster": who, "side": null, "pnl": -1.0});
            }
            continue;
        };
        scores.insert(
            who.clone(),
            json!({"brier": stats::brier(p, y), "direction_ok": stats::direction_ok(p, y)}),
        );
        if who == official {
            let side = if stats::bet_up(p, p0) { "up" } else { "not_up" };
            bet = json!({"forecaster": who, "side": side, "pnl": stats::bet_pnl(p, p0, y)});
        }
    }
    ensure!(!bet.is_null(), "{id}: resmî hücre henüz boş");
    Ok(vec![
        ("y", u8::from(y).into()),
        // Negatif fiyatta logaritmik getiri tanımsızdır ve boş kalır.
        ("log_return", json!((ends.end.1 / ends.base.1).ln())),
        ("scores", scores.into()),
        ("bet", bet),
    ])
}

fn end_of(value: &Value) -> Result<(Date, f64)> {
    let close = value["close"].as_f64().context("kapanış yok")?;
    Ok((str_of(value, "date")?.parse()?, close))
}

/// Sonuç kalemlerini yeniden hesaplar ve hedefle karşılaştırır.
pub fn audit(state: &State, ev: &Event) -> Result<()> {
    if !matches!(ev.kind.as_str(), "settlement" | "correction") {
        return Ok(());
    }
    for item in list_of(ev.payload(), "items")? {
        let id = str_of(item, "forecast_id")?;
        let target = state.targets.get(id).context("kayıtsız hedef")?;
        let status = str_of(item, "status")?;
        let known = [
            "ok",
            "single_source",
            "secondary",
            "official",
            "unresolved",
            "void",
        ];
        ensure!(known.contains(&status), "{id}: bilinmeyen durum {status}");
        let ends = if item.get("base").is_some() {
            let ends = Ends {
                base: end_of(&item["base"])?,
                end: end_of(&item["end"])?,
            };
            // Olağanüstü kapanışta seans öne kayabilir, hiçbir zaman ileri kaymaz.
            ensure!(
                ends.base.0 <= target.base_session
                    && ends.end.0 <= target.end_session
                    && ends.end.0 > target.base_session,
                "{id}: seans tarihleri kayıtla uyuşmuyor"
            );
            Some(ends)
        } else {
            None
        };
        if let Some(locked) = state.items.get(id).filter(|i| i.get("base").is_some()) {
            ensure!(
                item["contract"] == locked["contract"],
                "{id}: kontrat değişmiş"
            );
        }
        for (key, value) in scores(state, id, status, ends)? {
            ensure!(
                same(&item[key], &value),
                "{id}: `{key}` yeniden üretilemedi"
            );
        }
    }
    Ok(())
}

/// Sayılarda `1e-9` hoşgörü; diğer her şey birebir.
pub fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => {
            (a.as_f64().unwrap_or(f64::NAN) - b.as_f64().unwrap_or(f64::NAN)).abs() < 1e-9
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|w| same(v, w)))
        }
        _ => a == b,
    }
}

pub fn age_days(end: Date, now: Timestamp) -> i32 {
    let today = now.to_zoned_datetime(jiff::tz::TimeZone::UTC).date();
    (today - end).get_days()
}

/// Sonuç en geç bitiş seansından 14 gün sonra deftere girmelidir.
pub fn due(end: Date) -> Result<Timestamp> {
    Ok(end.checked_add(15.days())?.in_tz("UTC")?.timestamp())
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    fn ends(a: f64, b: f64) -> Ends {
        Ends {
            base: (date(2026, 12, 31), a),
            end: (date(2027, 1, 8), b),
        }
    }

    #[test]
    fn index_direction_conflict_uses_referee() {
        let (up, down) = (Some(ends(1.0, 2.0)), Some(ends(2.0, 1.0)));
        let run = |r, age| index_outcome(up, down, r, age).unwrap();
        assert_eq!(
            (run(true, 1).status, run(true, 1).ends),
            ("secondary", down)
        );
        assert_eq!((run(false, 1).status, run(false, 1).ends), ("ok", up));
        assert_eq!(index_outcome(up, None, true, 6), None);
        assert_eq!(
            index_outcome(up, None, true, 7).unwrap().status,
            "single_source"
        );
        assert_eq!(index_outcome(None, None, true, 13), Some(UNRESOLVED));
    }

    #[test]
    fn commodity_gap_needs_official_price_regardless_of_direction() {
        let y = Some(ends(100.0, 110.0));
        let run = |c, o, age| commodity_outcome(y, c, o, age);
        assert_eq!(
            run((Some(100.5), Some(110.0)), None, 1).unwrap().status,
            "ok"
        );
        assert_eq!(
            run((None, Some(110.0)), None, 1).unwrap().status,
            "single_source"
        );
        assert!(run((Some(102.0), Some(110.0)), None, 1).is_err());
        assert_eq!(
            run((Some(102.0), None), Some(ends(1.0, 2.0)), 1)
                .unwrap()
                .status,
            "official"
        );
        assert_eq!(run((Some(102.0), None), None, 13).unwrap(), UNRESOLVED);
        // Sıfır veya negatif bitiş fiyatı geçerli sonuçtur.
        let neg = commodity_outcome(Some(ends(10.0, -37.0)), (None, None), None, 1).unwrap();
        assert!(!neg.ends.unwrap().up());
    }
}
