//! H1/H2 analizi ve sitenin okuduğu `live.json`.

use std::{collections::BTreeMap, fs, path::Path};

use anyhow::Result;
use jiff::Timestamp;
use serde::Serialize;
use serde_json::{Value, json};

use crate::{
    experts,
    ledger::{CellState, State},
    llm_panel::median,
    stats::{NullDist, block_bootstrap, brier, hac, holm},
    verify::{Audit, Evidence},
    weekly,
};

const INDEXES: [&str; 2] = ["SP500", "BIST100"];

#[derive(Clone, Copy, PartialEq)]
enum Rule {
    /// Yalnız zamanında kanıtlı tahminler: ana sonuç.
    Timely,
    /// Rekor kanıtı geciken gerçek tahminler de girer.
    WithLate,
    /// Eksik tahmin yerine `p0`.
    FillP0,
}

/// Bir haftanın bir varlığı.
struct Cell<'a> {
    y: Option<bool>,
    p0: Option<f64>,
    void: bool,
    /// tahminci → (olasılık, zamanında mı)
    p: BTreeMap<&'a str, (f64, bool)>,
    index: bool,
}

impl Cell<'_> {
    fn get(&self, who: &str, late: bool) -> Option<f64> {
        self.p
            .get(who)
            .filter(|(_, timely)| late || *timely)
            .map(|(p, _)| *p)
    }

    /// `llm_median` türetilmiş ölçüdür: en az iki model gerekir.
    fn rival(&self, who: &str, late: bool) -> Option<f64> {
        if who != "llm_median" {
            return self.get(who, late);
        }
        let all: Vec<f64> = self
            .p
            .iter()
            .filter(|(name, (_, timely))| name.starts_with("llm_") && (late || *timely))
            .map(|(_, (p, _))| *p)
            .collect();
        median(&all)
    }

    fn diff(&self, who: &str, rule: Rule) -> Option<f64> {
        let y = self.y?;
        let late = rule == Rule::WithLate;
        let fill = if rule == Rule::FillP0 { self.p0 } else { None };
        let a = self.get("price", late).or(fill)?;
        let b = self.rival(who, late).or(fill)?;
        Some(brier(a, y) - brier(b, y))
    }

    /// Bilinmeyen her şey 0 veya 1 olabilseydi farkın en küçük ve en büyük değeri.
    fn bounds(&self, who: &str) -> Option<(f64, f64)> {
        if self.void {
            return None;
        }
        let open = |p: Option<f64>| p.map_or(vec![0.0, 1.0], |p| vec![p]);
        let ys = self.y.map_or(vec![false, true], |y| vec![y]);
        let mut range = (f64::INFINITY, f64::NEG_INFINITY);
        for y in ys {
            for a in open(self.get("price", false)) {
                for b in open(self.rival(who, false)) {
                    let d = brier(a, y) - brier(b, y);
                    range = (range.0.min(d), range.1.max(d));
                }
            }
        }
        Some(range)
    }
}

fn mean(values: impl Iterator<Item = f64>) -> Option<f64> {
    let (sum, n) = values.fold((0.0, 0_u32), |(s, n), v| (s + v, n + 1));
    (n > 0).then(|| sum / f64::from(n))
}

type Weeks<'a> = BTreeMap<&'a str, Vec<Cell<'a>>>;

fn weeks<'a>(state: &'a State, proofs: &BTreeMap<u64, Evidence>) -> Weeks<'a> {
    let mut out: Weeks = BTreeMap::new();
    let mut cells: BTreeMap<&str, BTreeMap<&str, (f64, bool)>> = BTreeMap::new();
    for ((id, who), cell) in &state.cells {
        if let CellState::Forecast { seq, p, .. } = cell {
            let timely = proofs
                .get(seq)
                .is_some_and(|e| e.timely(state.targets[id].deadline));
            cells.entry(id).or_default().insert(who, (*p, timely));
        }
    }
    for (id, t) in &state.targets {
        let Some((week, _)) = id.strip_prefix("weekly-").and_then(|r| r.rsplit_once('-')) else {
            continue;
        };
        let item = state.settled.get(id).map(|s| &s.item);
        out.entry(week).or_default().push(Cell {
            y: item.and_then(|i| i["y"].as_u64()).map(|y| y == 1),
            p0: state.items.get(id).and_then(|i| i["p0"].as_f64()),
            void: item.is_some_and(|i| i["status"] == "void"),
            p: cells.remove(id.as_str()).unwrap_or_default(),
            index: INDEXES.contains(&t.asset.as_str()),
        });
    }
    out
}

fn series(weeks: &Weeks, who: &str, index_only: bool, rule: Rule) -> Vec<Option<f64>> {
    weeks
        .values()
        .map(|cells| {
            let mine = cells.iter().filter(|c| c.index || !index_only);
            mean(mine.filter_map(|c| c.diff(who, rule)))
        })
        .collect()
}

/// p-değerleri yalnız bütün haftalık hedefler sonuçlandığında üretilir.
pub fn hypotheses(state: &State, proofs: &BTreeMap<u64, Evidence>) -> Value {
    let weeks = weeks(state, proofs);
    if weeks.is_empty() {
        return Value::Null;
    }
    let complete = state
        .targets
        .iter()
        .filter(|(id, _)| id.starts_with("weekly-"))
        .all(|(id, _)| state.settled.contains_key(id));
    let tests = [("h1", "price_x", true), ("h2", "llm_median", false)];
    let main = tests.map(|(_, who, idx)| series(&weeks, who, idx, Rule::Timely));
    let null_p = |s: &Vec<Option<f64>>, lag: usize| {
        let present: Vec<bool> = s.iter().map(Option::is_some).collect();
        NullDist::new(&present, lag, 100_000).p(&hac(s, lag))
    };
    let p = if complete {
        main.each_ref().map(|s| null_p(s, 4))
    } else {
        [1.0; 2]
    };
    let adjusted = holm(&p);
    let table = holm(&main.each_ref().map(|s| hac(s, 4).p));
    let boot = if complete {
        block_bootstrap(&main, 4, 10_000)
    } else {
        Vec::new()
    };
    let boot_adjusted = holm(&boot);
    let mut out = json!({"complete": complete, "weeks": weeks.keys().collect::<Vec<_>>()});
    for (i, (name, who, idx)) in tests.into_iter().enumerate() {
        let cells = || weeks.values().flatten().filter(|c| c.index || !idx);
        let valid = cells()
            .filter(|c| c.diff(who, Rule::Timely).is_some())
            .count();
        let limits = |upper: bool| {
            mean(weeks.values().filter_map(|w| {
                let mine = w.iter().filter(|c| c.index || !idx);
                mean(
                    mine.filter_map(|c| c.bounds(who))
                        .map(|(lo, hi)| if upper { hi } else { lo }),
                )
            }))
        };
        let h = hac(&main[i], 4);
        let mut test = json!({
            "rival": who,
            "series": main[i],
            "weeks": h.weeks,
            "coverage": valid as f64 / cells().count() as f64,
            "mean": (h.weeks > 0).then_some(h.mean),
            "with_late": mean(series(&weeks, who, idx, Rule::WithLate).into_iter().flatten()),
            "fill_p0": mean(series(&weeks, who, idx, Rule::FillP0).into_iter().flatten()),
        });
        if complete {
            test["bounds"] = json!([limits(false), limits(true)]);
            test["p"] = json!(p[i]);
            test["p_holm"] = json!(adjusted[i]);
            test["supported"] = json!(h.mean > 0.0 && adjusted[i] < 0.05);
            test["p_lags"] = json!([2, 8].map(|lag| (lag, null_p(&main[i], lag))));
            test["hac"] = json!([2, 4, 8].map(|lag| (lag, hac(&main[i], lag).p)));
            test["hac_holm"] = json!(table[i]);
            test["bootstrap"] = json!(boot[i]);
            test["bootstrap_holm"] = json!(boot_adjusted[i]);
        }
        out[name] = test;
    }
    // Tek model sonuçları betimseldir; p-değeri hiç hesaplanmaz.
    let models: BTreeMap<&str, Option<f64>> = ["llm_claude", "llm_gpt", "llm_gemini"]
        .map(|m| {
            (
                m,
                mean(series(&weeks, m, false, Rule::Timely).into_iter().flatten()),
            )
        })
        .into();
    out["models"] = json!(models);
    out
}

#[derive(Serialize)]
struct Forecast<'a> {
    who: &'a str,
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    p: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    right: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    seq: Option<u64>,
}

pub fn live(root: &Path, audit: &Audit, now: Timestamp) -> Result<Value> {
    let Audit {
        report,
        state,
        events,
        proofs,
    } = audit;
    let mut by_target: BTreeMap<&str, Vec<Forecast>> = BTreeMap::new();
    for cell in &state.matrix {
        let (id, who) = cell;
        let mut f = Forecast {
            who,
            status: "pending",
            p: None,
            right: None,
            seq: None,
        };
        match state.cells.get(cell) {
            Some(CellState::Forecast { seq, p, .. }) => {
                let timely = proofs
                    .get(seq)
                    .is_some_and(|e| e.timely(state.targets[id].deadline));
                f.status = if timely { "published" } else { "unproven" };
                f.p = Some(*p);
                f.seq = Some(*seq);
                f.right = state
                    .settled
                    .get(id)
                    .and_then(|s| s.item["scores"][who]["direction_ok"].as_bool());
            }
            Some(CellState::Missed { seq }) => (f.status, f.seq) = ("missed", Some(*seq)),
            None => {}
        }
        by_target.entry(id).or_default().push(f);
    }
    let targets: Vec<Value> = state
        .targets
        .iter()
        .map(|(id, t)| {
            let item = state.items.get(id).unwrap_or(&Value::Null);
            let settled = state.settled.get(id).map_or(Value::Null, |s| {
                let i = &s.item;
                json!({
                    "seq": s.seq, "status": i["status"], "base": i["base"], "end": i["end"],
                    "y": i["y"], "log_return": i["log_return"], "bet_pnl": i["bet"]["pnl"],
                })
            });
            json!({
                "id": id, "series": t.series, "asset": t.asset,
                "base_session": t.base_session, "end_session": t.end_session,
                "deadline": t.deadline, "official": t.official,
                "contract": item["contract"], "base": item["base"], "p0": item["p0"],
                "forecasts": by_target.get(id.as_str()), "settlement": settled,
            })
        })
        .collect();
    let events: Vec<Value> = events
        .iter()
        .map(|e| {
            let proof = proofs.get(&e.seq);
            json!({
                "seq": e.seq, "type": e.kind, "dir": e.dir_name(),
                "stamped": proof.map(|p| p.stamped),
                "rekor": proof.and_then(|p| p.rekor.as_ref()).map(|r| json!({
                    "at": r.integrated, "uuid": r.uuid,
                })),
            })
        })
        .collect();
    let names = weekly::config(root)?.names;
    Ok(json!({
        "generated_at": now,
        "exit_code": report.exit_code(),
        "unauditable": report.unauditable,
        "head": report.head,
        "key_ids": report.key_ids,
        "experts": experts::public_summary(root, state)?,
        "counts": {
            "planned": report.planned, "published": report.published,
            "unproven": report.unproven, "missed": report.missed, "invalid": report.invalid,
            "pending": report.pending, "right": report.right, "wrong": report.wrong,
            "corrected": report.corrected, "bet_net": report.bet_net,
        },
        "names": names,
        "events": events,
        "targets": targets,
        "hypotheses": hypotheses(state, proofs),
    }))
}

/// `results/` altındaki geriye dönük sonuçları tek dosyada toplar.
pub fn retro(root: &Path) -> Result<Value> {
    let mut out = json!({});
    for name in ["stocknet", "power", "qwen"] {
        let path = root.join("results").join(format!("{name}.json"));
        if path.exists() {
            out[name] = serde_json::from_slice(&fs::read(path)?)?;
        }
    }
    if root.join(weekly::MODELS).exists() {
        for (asset, m) in weekly::models(root)?.index {
            out["index"][asset] = json!({"p0": m.p0, "retro": m.retro});
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(p: &[(&'static str, f64, bool)], y: Option<bool>) -> Cell<'static> {
        Cell {
            y,
            p0: Some(0.5),
            void: false,
            p: p.iter().map(|(w, p, t)| (*w, (*p, *t))).collect(),
            index: false,
        }
    }

    #[test]
    fn median_needs_two_timely_models() {
        let c = cell(
            &[
                ("price", 0.5, true),
                ("llm_a", 0.8, true),
                ("llm_b", 0.6, false),
            ],
            Some(true),
        );
        assert_eq!(c.diff("llm_median", Rule::Timely), None);
        let late = c.diff("llm_median", Rule::WithLate).unwrap();
        assert!((late - (0.25 - 0.09)).abs() < 1e-12);
        assert_eq!(c.diff("llm_median", Rule::FillP0), Some(0.0));
        // AI medyanı bilinmiyor: [0,25−1, 0,25−0].
        assert_eq!(c.bounds("llm_median"), Some((-0.75, 0.25)));
    }

    #[test]
    fn unresolved_outcome_is_bounded_by_both_results() {
        let c = cell(&[("price", 0.5, true), ("price_x", 0.75, true)], None);
        assert_eq!(c.diff("price_x", Rule::Timely), None);
        assert_eq!(c.bounds("price_x"), Some((0.25 - 0.5625, 0.25 - 0.0625)));
    }
}
