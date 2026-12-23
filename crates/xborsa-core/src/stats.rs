//! Skor, sanal bahis ve önceden kaydedilen testler.

use rand::{RngExt, SeedableRng};
use rand_chacha::ChaCha20Rng;
use statrs::distribution::{ContinuousCDF, Normal, StudentsT};

pub const SEED: u64 = 42;

pub fn brier(p: f64, y: bool) -> f64 {
    (p - f64::from(u8::from(y))).powi(2)
}

/// `p >= 0,5` yükseliş demektir.
pub fn direction_ok(p: f64, y: bool) -> bool {
    (p >= 0.5) == y
}

pub fn bet_up(p: f64, p0: f64) -> bool {
    p >= p0
}

/// 1 birimlik sanal bahsin net kazancı.
pub fn bet_pnl(p: f64, p0: f64, y: bool) -> f64 {
    match (bet_up(p, p0), y) {
        (true, true) => (1.0 - p0) / p0,
        (false, false) => p0 / (1.0 - p0),
        _ => -1.0,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hac {
    pub weeks: usize,
    pub mean: f64,
    pub t: f64,
    pub p: f64,
}

/// Haftalık farkların ortalaması için Bartlett ağırlıklı HAC testi.
/// Boş hafta takvimdeki yerini korur, ortalamaya girmez.
pub fn hac(series: &[Option<f64>], lag: usize) -> Hac {
    let weeks = series.iter().flatten().count();
    let m = weeks as f64;
    let mean = if weeks == 0 {
        0.0
    } else {
        series.iter().flatten().sum::<f64>() / m
    };
    let e: Vec<f64> = series.iter().map(|d| d.map_or(0.0, |d| d - mean)).collect();
    let mut sum: f64 = e.iter().map(|x| x * x).sum();
    for k in 1..=lag.min(e.len().saturating_sub(1)) {
        let cov: f64 = e[k..].iter().zip(&e).map(|(a, b)| a * b).sum();
        sum += 2.0 * (1.0 - k as f64 / (lag as f64 + 1.0)) * cov;
    }
    let var = sum / (m * m);
    if weeks < 2 || var <= 0.0 {
        return Hac {
            weeks,
            mean,
            t: 0.0,
            p: 1.0,
        };
    }
    let t = mean / var.sqrt();
    let dist = StudentsT::new(0.0, 1.0, m - 1.0).expect("serbestlik derecesi pozitif");
    Hac {
        weeks,
        mean,
        t,
        p: 2.0 * dist.sf(t.abs()),
    }
}

/// HAC t değerinin sıfır etkideki dağılımı, aynı boş hafta düzeniyle benzetilir.
/// 52 haftada t tablosu sıfır etkiyi yaklaşık %7–8 oranında reddeder; bu dağılım %5'e döndürür.
pub struct NullDist(Vec<f64>);

impl NullDist {
    pub fn new(present: &[bool], lag: usize, reps: usize) -> Self {
        let mut rng = ChaCha20Rng::seed_from_u64(SEED);
        let normal = Normal::standard();
        let mut t: Vec<f64> = (0..reps)
            .map(|_| {
                let draw = |on: &bool| {
                    let z = normal.inverse_cdf(rng.random_range(1e-12..1.0));
                    on.then_some(z)
                };
                let series: Vec<_> = present.iter().map(draw).collect();
                hac(&series, lag).t.abs()
            })
            .collect();
        t.sort_by(f64::total_cmp);
        Self(t)
    }

    /// İki yönlü p.
    pub fn p(&self, h: &Hac) -> f64 {
        if h.p >= 1.0 {
            return 1.0;
        }
        let below = self.0.partition_point(|t| *t < h.t.abs());
        (1 + self.0.len() - below) as f64 / (self.0.len() + 1) as f64
    }
}

/// Holm düzeltilmiş p-değerleri, giriş sırasıyla.
pub fn holm(p: &[f64]) -> Vec<f64> {
    let mut order: Vec<usize> = (0..p.len()).collect();
    order.sort_by(|a, b| p[*a].total_cmp(&p[*b]));
    let mut out = vec![0.0; p.len()];
    let mut floor = 0.0_f64;
    for (rank, i) in order.into_iter().enumerate() {
        floor = floor.max(((p.len() - rank) as f64 * p[i]).min(1.0));
        out[i] = floor;
    }
    out
}

/// Sıfır altında merkezlenmiş dairesel blok bootstrap; testler aynı haftaları
/// birlikte örnekler. Dönüş: seri başına iki yönlü p.
pub fn block_bootstrap(series: &[Vec<Option<f64>>], block: usize, reps: usize) -> Vec<f64> {
    let n = series.first().map_or(0, Vec::len);
    let means: Vec<f64> = series.iter().map(|s| hac(s, 0).mean).collect();
    let centered: Vec<Vec<Option<f64>>> = series
        .iter()
        .zip(&means)
        .map(|(s, m)| s.iter().map(|d| d.map(|d| d - m)).collect())
        .collect();
    if n == 0 {
        return vec![1.0; series.len()];
    }
    let mut rng = ChaCha20Rng::seed_from_u64(SEED);
    let mut extreme = vec![0_usize; series.len()];
    for _ in 0..reps {
        let mut sums = vec![(0.0, 0_usize); series.len()];
        for _ in 0..n.div_ceil(block) {
            let start = rng.random_range(0..n);
            for offset in 0..block {
                for (acc, s) in sums.iter_mut().zip(&centered) {
                    if let Some(d) = s[(start + offset) % n] {
                        acc.0 += d;
                        acc.1 += 1;
                    }
                }
            }
        }
        for ((sum, count), (hits, mean)) in sums.iter().zip(extreme.iter_mut().zip(&means)) {
            // Hiç gözlem düşmeyen tekrar, testin lehine sayılmaz.
            if *count == 0 || (sum / *count as f64).abs() >= mean.abs() {
                *hits += 1;
            }
        }
    }
    extreme
        .iter()
        .map(|h| (1 + h) as f64 / (reps + 1) as f64)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direction_and_bet_are_scored_separately() {
        // p=0,60 yön olarak yükseliş, p0=0,75'e göre "yükselmedi" bahsi.
        assert!(!direction_ok(0.60, false));
        assert!((bet_pnl(0.60, 0.75, false) - 3.0).abs() < 1e-12);
        assert_eq!(bet_pnl(0.60, 0.75, true), -1.0);
        assert!((bet_pnl(0.80, 0.75, true) - 1.0 / 3.0).abs() < 1e-12);
    }

    #[test]
    fn hac_matches_hand_computation_with_a_gap() {
        // d = [1, 3, –, 2], ortalama 2, e = [-1, 1, 0, 0].
        // Σe² = 2; k=1: e2e1 + e3e2 + e4e3 = -1, ağırlık 1/2 → 2 - 1 = 1; varyans 1/9.
        let r = hac(&[Some(1.0), Some(3.0), None, Some(2.0)], 1);
        assert_eq!((r.weeks, r.mean), (3, 2.0));
        assert!((r.t - 6.0).abs() < 1e-12);
        // t=6, 2 serbestlik derecesi: p = 1 - 6/sqrt(38).
        assert!(
            (r.p - (1.0 - 6.0 / 38.0_f64.sqrt())).abs() < 1e-9,
            "{}",
            r.p
        );
        assert_eq!(hac(&[Some(1.0), None], 4).p, 1.0);
        assert_eq!(hac(&[Some(1.0), Some(1.0)], 4).p, 1.0);
    }

    #[test]
    fn holm_is_monotone_and_capped() {
        assert_eq!(holm(&[0.04, 0.01]), vec![0.04, 0.02]);
        assert_eq!(holm(&[0.02, 0.03]), vec![0.04, 0.04]);
        assert_eq!(holm(&[0.9, 0.8]), vec![1.0, 1.0]);
    }

    #[test]
    fn bootstrap_is_reproducible_and_bounded() {
        let flat: Vec<_> = (0..52)
            .map(|i| Some(if i % 2 == 0 { 1.0 } else { -1.0 }))
            .collect();
        let strong: Vec<_> = (0..52)
            .map(|i| Some(1.0 + f64::from(i % 3) * 0.01))
            .collect();
        let a = block_bootstrap(&[flat.clone(), strong.clone()], 4, 10_000);
        assert_eq!(a, block_bootstrap(&[flat, strong], 4, 10_000));
        assert_eq!(a[0], 1.0);
        assert_eq!(a[1], 1.0 / 10_001.0);
    }

    #[test]
    fn null_distribution_reduces_to_t_without_lags() {
        // Gecikmesiz istatistik kesin olarak sqrt(n/(n-1)) · t_{n-1}'dir.
        let dist = NullDist::new(&[true; 52], 0, 20_000);
        let at = |t: f64| {
            dist.p(&Hac {
                weeks: 52,
                mean: 1.0,
                t,
                p: 0.0,
            })
        };
        let exact = 2.007_58 * (52.0_f64 / 51.0).sqrt();
        assert!((at(exact) - 0.05).abs() < 0.006, "{}", at(exact));
        let wide = NullDist::new(&[true; 52], 4, 20_000);
        assert!(
            wide.p(&Hac {
                weeks: 52,
                mean: 1.0,
                t: 2.007_58,
                p: 0.0
            }) > 0.06
        );
    }
}
