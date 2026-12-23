//! Üst/alt beşte bir, eşit ağırlıklı uzun-kısa portföy.

use std::collections::BTreeMap;

/// Bir hissenin o günkü tahmini ve `açılış(t) → açılış(t+1)` getirisi.
#[derive(Clone, Copy)]
pub struct Pick {
    pub ticker: usize,
    pub p: f64,
    pub ret: f64,
}

/// Günlük brüt getiri ve devir (`Σ|yeni ağırlık - kaymış ağırlık|`).
pub struct Path {
    pub gross: Vec<f64>,
    pub turnover: Vec<f64>,
}

impl Path {
    pub fn net(&self, cost_bp: f64) -> Vec<f64> {
        self.gross
            .iter()
            .zip(&self.turnover)
            .map(|(r, t)| r - t * cost_bp / 1e4)
            .collect()
    }
}

/// `k=floor(fraction·N)`; `N<5` ise pozisyon taşınmaz. Hisse numarası kod sırasıdır.
pub fn simulate<'a>(days: impl Iterator<Item = &'a [Pick]>, fraction: f64) -> Path {
    let mut path = Path {
        gross: Vec::new(),
        turnover: Vec::new(),
    };
    let mut held: BTreeMap<usize, f64> = BTreeMap::new();
    for day in days {
        let mut ranked = day.to_vec();
        ranked.sort_by(|a, b| b.p.total_cmp(&a.p).then(a.ticker.cmp(&b.ticker)));
        let n = ranked.len();
        let k = if n < 5 {
            0
        } else {
            (fraction * n as f64).floor() as usize
        };
        let weight = 0.5 / k as f64;
        let long = ranked[..k].iter().map(|pick| (pick, weight));
        let short = ranked[n - k..].iter().map(|pick| (pick, -weight));
        let target: Vec<(&Pick, f64)> = long.chain(short).collect();

        let mut turnover = 0.0;
        for (pick, w) in &target {
            turnover += (w - held.remove(&pick.ticker).unwrap_or(0.0)).abs();
        }
        turnover += held.values().map(|w| w.abs()).sum::<f64>();
        let gross: f64 = target.iter().map(|(pick, w)| w * pick.ret).sum();
        held = target
            .iter()
            .map(|(pick, w)| (pick.ticker, w * (1.0 + pick.ret) / (1.0 + gross)))
            .collect();
        path.gross.push(gross);
        path.turnover.push(turnover);
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(rows: [(f64, f64); 5]) -> Vec<Pick> {
        rows.iter()
            .enumerate()
            .map(|(ticker, &(p, ret))| Pick { ticker, p, ret })
            .collect()
    }

    #[test]
    fn drifting_weights_and_turnover_by_hand() {
        // k = 1. 1. gün: 0 uzun, 4 kısa. Getiri 0,5·0,10 - 0,5·(-0,10) = 0,10; devir 1.
        // Kayan ağırlık: 0,5·1,1/1,1 = 0,5 ve -0,5·0,9/1,1 = -0,409090…
        let one = day([
            (0.9, 0.10),
            (0.6, 0.0),
            (0.5, 0.0),
            (0.4, 0.0),
            (0.1, -0.10),
        ]);
        // 2. gün: 0 uzun kalır, kısa 3'e geçer. Getiri 0,5·0,02 - 0,5·0,04 = -0,01.
        // Devir: 0 + 0,5 + 0,409090…
        let two = day([(0.9, 0.02), (0.6, 0.0), (0.5, 0.0), (0.1, 0.04), (0.4, 0.0)]);
        // 3. gün: aynı portföy; devir yalnız kaymadan gelir.
        // 0: 0,5·1,02/0,99, 3: -0,5·1,04/0,99.
        let three = two.clone();
        let days = [one, two, three];
        let path = simulate(days.iter().map(Vec::as_slice), 0.2);
        let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-12, "{a} {b}");
        near(path.gross[0], 0.10);
        near(path.turnover[0], 1.0);
        near(path.gross[1], -0.01);
        near(path.turnover[1], 0.5 + 0.45 / 1.1);
        near(path.turnover[2], (0.51 / 0.99 - 0.5) + (0.52 / 0.99 - 0.5));
        near(path.net(10.0)[0], 0.10 - 0.001);
    }

    #[test]
    fn ties_follow_ticker_order_and_small_days_do_not_trade() {
        let tie = day([(0.5, 0.01), (0.5, 0.0), (0.5, 0.0), (0.5, 0.0), (0.5, 0.03)]);
        let days = [tie.clone(), tie[..4].to_vec()];
        let path = simulate(days.iter().map(Vec::as_slice), 0.2);
        assert!((path.gross[0] - (0.005 - 0.015)).abs() < 1e-12);
        assert_eq!(path.gross[1], 0.0);
    }
}
