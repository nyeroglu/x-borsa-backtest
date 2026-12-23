//! Kayıttan önceki güç hesabı: H1 ve H2 birlikte simüle edilir.

use rand::{RngExt, SeedableRng};
use rand_chacha::ChaCha20Rng;
use serde::Serialize;
use statrs::distribution::{ContinuousCDF, Normal};

use crate::stats::{self, NullDist, block_bootstrap, hac, holm};

const WEEKS: usize = 52;
const INDEXES: usize = 2;
const ASSETS: usize = 17;
const INDEX_P0: f64 = 0.55;
/// Aynı haftada varlıklar arası gizil korelasyon.
const ASSET_CORR: f64 = 0.3;
/// Sinyalin yönü haftadan haftaya bu olasılıkla korunur.
const PERSISTENCE: f64 = 0.8;
const MISSING: f64 = 0.05;
/// Simülasyon içindeki yeniden örnekleme sayısı; gerçek analizde 10.000'dir.
const BOOTSTRAP: usize = 499;

/// `price` ve rakibinin `p0`'dan sapması: `kayma = yakalama × δ × yön`.
#[derive(Clone, Copy)]
struct Case {
    delta: f64,
    price: f64,
    rival: f64,
    /// Haftalar arası gizil sonuç korelasyonu.
    week_corr: f64,
}

#[derive(Serialize)]
pub struct Row {
    pub delta: f64,
    pub price: f64,
    pub rival: f64,
    pub week_corr: f64,
    pub brier_gain: f64,
    /// Ana test: HAC(4), benzetilmiş sıfır dağılımı.
    pub main: Rates,
    /// HAC(4), t tablosu.
    pub hac: Rates,
    pub bootstrap: Rates,
}

/// `single`: tek testin iki yönlü ret oranı. `support`: ortalama fark pozitif ve
/// Holm düzeltmeli p<0,05.
#[derive(Serialize, Default)]
pub struct Rates {
    pub single: [f64; 2],
    pub support: [f64; 2],
}

#[derive(Serialize)]
pub struct Power {
    pub sims: usize,
    pub null: Vec<Row>,
    pub signal: Vec<Row>,
}

pub fn run(sims: usize) -> Power {
    // Eşit beklenen kayıp, farklı tahmin: gerçek olasılık p0, tahminler p0±a.
    let null = [(0.03, 0.0), (0.10, 0.0), (0.10, 0.2)].map(|(a, week_corr)| {
        simulate(
            Case {
                delta: 0.0,
                price: -a,
                rival: a,
                week_corr,
            },
            sims,
        )
    });
    let signal = [(0.0, 0.5), (0.0, 1.0), (0.5, 1.0)]
        .into_iter()
        .flat_map(|(price, rival)| {
            [0.02, 0.04, 0.06, 0.08, 0.10].map(|delta| {
                simulate(
                    Case {
                        delta,
                        price,
                        rival,
                        week_corr: 0.0,
                    },
                    sims,
                )
            })
        });
    Power {
        sims,
        null: null.into(),
        signal: signal.collect(),
    }
}

fn simulate(case: Case, sims: usize) -> Row {
    let mut rng = ChaCha20Rng::seed_from_u64(stats::SEED);
    let normal = Normal::standard();
    let null = NullDist::new(&[true; WEEKS], 4, 20_000);
    let [mut main, mut by_hac, mut by_boot] = [(); 3].map(|()| Rates::default());
    for _ in 0..sims {
        let series = draw(case, &mut rng, &normal);
        let mean = series.each_ref().map(|s| hac(s, 0).mean);
        let tests = series.each_ref().map(|s| hac(s, 4));
        let main_p = tests.each_ref().map(|h| null.p(h));
        let hac_p = tests.each_ref().map(|h| h.p);
        let boot_p = block_bootstrap(&series, 4, BOOTSTRAP);
        for (rates, p) in [
            (&mut main, &main_p[..]),
            (&mut by_hac, &hac_p[..]),
            (&mut by_boot, &boot_p[..]),
        ] {
            let adjusted = holm(p);
            for i in 0..2 {
                rates.single[i] += f64::from(p[i] < 0.05);
                rates.support[i] += f64::from(mean[i] > 0.0 && adjusted[i] < 0.05);
            }
        }
    }
    for rates in [&mut main, &mut by_hac, &mut by_boot] {
        for r in rates.single.iter_mut().chain(&mut rates.support) {
            *r /= sims as f64;
        }
    }
    let gain = ((1.0 - case.price).powi(2) - (1.0 - case.rival).powi(2)) * case.delta.powi(2);
    Row {
        delta: case.delta,
        price: case.price,
        rival: case.rival,
        week_corr: case.week_corr,
        brier_gain: gain,
        main,
        hac: by_hac,
        bootstrap: by_boot,
    }
}

/// Haftalık H1 ve H2 farkları.
fn draw(case: Case, rng: &mut ChaCha20Rng, normal: &Normal) -> [Vec<Option<f64>>; 2] {
    let gauss = |rng: &mut ChaCha20Rng| normal.inverse_cdf(rng.random_range(1e-12..1.0));
    let mut sign: Vec<f64> = (0..ASSETS)
        .map(|_| if rng.random_bool(0.5) { 1.0 } else { -1.0 })
        .collect();
    let mut last: Vec<f64> = (0..ASSETS).map(|_| gauss(rng)).collect();
    let mut out = [Vec::with_capacity(WEEKS), Vec::with_capacity(WEEKS)];
    let keep = (1.0 - case.week_corr * case.week_corr).sqrt();
    for _ in 0..WEEKS {
        let common = gauss(rng);
        let mut sums = [(0.0, 0_usize); 2];
        for a in 0..ASSETS {
            if !rng.random_bool(PERSISTENCE) {
                sign[a] = -sign[a];
            }
            let fresh = ASSET_CORR.sqrt() * common + (1.0 - ASSET_CORR).sqrt() * gauss(rng);
            last[a] = case.week_corr * last[a] + keep * fresh;
            let p0 = if a < INDEXES { INDEX_P0 } else { 0.5 };
            let y = normal.cdf(last[a]) < p0 + case.delta * sign[a];
            // Sıfır etkide δ=0'dır; sapma doğrudan `price`/`rival` alanındadır.
            let scale = if case.delta == 0.0 { 1.0 } else { case.delta };
            let p = |capture: f64| p0 + capture * scale * sign[a];
            let d = stats::brier(p(case.price), y) - stats::brier(p(case.rival), y);
            for (h, member) in [(0, a < INDEXES), (1, true)] {
                if member && !rng.random_bool(MISSING) {
                    sums[h].0 += d;
                    sums[h].1 += 1;
                }
            }
        }
        for (series, (sum, n)) in out.iter_mut().zip(sums) {
            series.push((n > 0).then(|| sum / n as f64));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mean_difference_matches_the_formula() {
        let case = Case {
            delta: 0.10,
            price: 0.0,
            rival: 1.0,
            week_corr: 0.0,
        };
        let mut rng = ChaCha20Rng::seed_from_u64(1);
        let normal = Normal::standard();
        let mean = (0..2000)
            .map(|_| hac(&draw(case, &mut rng, &normal)[1], 0).mean)
            .sum::<f64>()
            / 2000.0;
        assert!((mean - 0.01).abs() < 0.0005, "{mean}");
    }
}
