//! HAC, dairesel blok bootstrap ve Sharpe.

use anyhow::Result;
use rand_chacha::{
    ChaCha20Rng,
    rand_core::{Rng, SeedableRng},
};
use serde::Serialize;
use statrs::distribution::{ContinuousCDF, StudentsT};

/// Yılda işlem günü.
const YEAR: f64 = 252.0;

pub fn rng(seed: u64) -> ChaCha20Rng {
    ChaCha20Rng::seed_from_u64(seed)
}

/// `[0, n)` aralığında tam sayı.
fn below(rng: &mut ChaCha20Rng, n: usize) -> usize {
    ((u128::from(rng.next_u64()) * n as u128) >> 64) as usize
}

pub fn shuffle<T>(items: &mut [T], rng: &mut ChaCha20Rng) {
    for i in (1..items.len()).rev() {
        items.swap(i, below(rng, i + 1));
    }
}

pub fn mean(x: &[f64]) -> f64 {
    x.iter().sum::<f64>() / x.len() as f64
}

/// Örneklem standart sapması (`n-1`); iki değerden azsa 0.
pub fn sd(x: &[f64]) -> f64 {
    if x.len() < 2 {
        return 0.0;
    }
    let m = mean(x);
    (x.iter().map(|v| (v - m).powi(2)).sum::<f64>() / (x.len() - 1) as f64).sqrt()
}

#[derive(Serialize)]
pub struct Hac {
    pub mean: f64,
    pub se: f64,
    pub t: f64,
    pub p: f64,
    pub lag: usize,
    pub days: usize,
}

/// Bartlett ağırlıklı HAC varyansı: `[Σe² + 2Σ_k(1-k/(L+1))Σe_t·e_{t-k}]/M²`; iki yönlü
/// `t_{M-1}`. `M<2` veya varyans ≤0 ise `p=1`.
pub fn hac(d: &[f64], lag: usize) -> Result<Hac> {
    let m = d.len();
    let avg = mean(d);
    let e: Vec<f64> = d.iter().map(|x| x - avg).collect();
    let auto = |k: usize| -> f64 { e.iter().skip(k).zip(&e).map(|(a, b)| a * b).sum() };
    let sum = auto(0)
        + 2.0
            * (1..=lag)
                .map(|k| (1.0 - k as f64 / (lag + 1) as f64) * auto(k))
                .sum::<f64>();
    let var = sum / (m * m) as f64;
    let (se, t, p) = if m < 2 || var <= 0.0 {
        (0.0, 0.0, 1.0)
    } else {
        let t = avg / var.sqrt();
        let dist = StudentsT::new(0.0, 1.0, (m - 1) as f64)?;
        (var.sqrt(), t, 2.0 * dist.cdf(-t.abs()))
    };
    Ok(Hac {
        mean: avg,
        se,
        t,
        p,
        lag,
        days: m,
    })
}

/// Yıllıklandırılmış Sharpe (risksiz faiz 0); sapma 0 ise 0.
pub fn sharpe(returns: &[f64]) -> f64 {
    let sd = sd(returns);
    if sd == 0.0 {
        0.0
    } else {
        mean(returns) / sd * YEAR.sqrt()
    }
}

#[derive(Serialize, Debug, PartialEq)]
pub struct SharpeDiff {
    pub difference: f64,
    pub ci95: [f64; 2],
    pub block_days: usize,
    pub repeats: usize,
}

/// `Sharpe(a) - Sharpe(b)`; iki seri aynı günlerle yeniden örneklenir.
pub fn sharpe_diff(a: &[f64], b: &[f64], block: usize, repeats: usize, seed: u64) -> SharpeDiff {
    let n = a.len();
    let mut rng = rng(seed);
    let (mut ra, mut rb) = (Vec::with_capacity(n), Vec::with_capacity(n));
    let mut draws: Vec<f64> = (0..repeats)
        .map(|_| {
            ra.clear();
            rb.clear();
            while ra.len() < n {
                let start = below(&mut rng, n);
                for i in (start..start + block.min(n - ra.len())).map(|i| i % n) {
                    ra.push(a[i]);
                    rb.push(b[i]);
                }
            }
            sharpe(&ra) - sharpe(&rb)
        })
        .collect();
    draws.sort_unstable_by(f64::total_cmp);
    SharpeDiff {
        difference: sharpe(a) - sharpe(b),
        ci95: [quantile(&draws, 0.025), quantile(&draws, 0.975)],
        block_days: block,
        repeats,
    }
}

/// Sıralı dizide doğrusal ara değerli yüzdelik.
fn quantile(sorted: &[f64], q: f64) -> f64 {
    let at = q * (sorted.len() - 1) as f64;
    let low = at.floor() as usize;
    let high = at.ceil() as usize;
    sorted[low] + (sorted[high] - sorted[low]) * (at - low as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hac_matches_hand_computation() {
        // Ortalama 2; e = -1, 1, -1, 1. Σe²=4, Σe_t·e_{t-1}=-3.
        // Gecikme 1: (4 + 2·½·(-3)) / 16 = 1/16 → se 0,25; t = 8.
        let h = hac(&[1.0, 3.0, 1.0, 3.0], 1).unwrap();
        assert!((h.se - 0.25).abs() < 1e-12);
        assert!((h.t - 8.0).abs() < 1e-12);
        // t dağılımı, 3 serbestlik: p = 1 - 2/π·(atan(x) + x/(1+x²)), x = t/√3.
        let x = 8.0 / 3f64.sqrt();
        let p = 1.0 - 2.0 / std::f64::consts::PI * (x.atan() + x / (1.0 + x * x));
        assert!((h.p - p).abs() < 1e-9, "{} {p}", h.p);
        // Gecikme 5, elle: e = -2..2; Σe_t·e_{t-k} = 10, 4, -1, -4, -4, 0.
        // 10 + 2(5/6·4 - 4/6·1 - 3/6·4 - 2/6·4) = 26/3; /25.
        let h = hac(&[1.0, 2.0, 3.0, 4.0, 5.0], 5).unwrap();
        assert!((h.se - (26.0f64 / 75.0).sqrt()).abs() < 1e-12);
    }

    #[test]
    fn hac_without_variation_is_not_significant() {
        assert_eq!(hac(&[0.5, 0.5, 0.5], 5).unwrap().p, 1.0);
    }

    #[test]
    fn bootstrap_is_deterministic_and_paired() {
        let a: Vec<f64> = (0..60).map(|i| f64::from(i * 7 % 11) - 4.0).collect();
        let b: Vec<f64> = (0..60).map(|i| f64::from(i * 5 % 13) - 6.0).collect();
        let first = sharpe_diff(&a, &b, 10, 200, 42);
        assert_eq!(first, sharpe_diff(&a, &b, 10, 200, 42));
        assert_ne!(first.ci95, sharpe_diff(&a, &b, 10, 200, 43).ci95);
        // Aynı seri kendisiyle eşleşince fark her tekrarda sıfırdır.
        assert_eq!(sharpe_diff(&a, &a, 10, 200, 42).ci95, [0.0, 0.0]);
    }
}
