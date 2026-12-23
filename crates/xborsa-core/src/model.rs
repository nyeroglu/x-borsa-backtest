//! L2 lojistik model: eğitim, ileri doğrulama ve yalnız katsayılardan tahmin.

use anyhow::{Context, Result, ensure};
use linfa::{Dataset, traits::Fit};
use linfa_logistic::LogisticRegression;
use ndarray::{Array1, Array2};
use serde::{Deserialize, Serialize};

use crate::stats::brier;

/// `alpha = 1/C`; eşitlikte büyük olan seçilir, bu yüzden büyükten küçüğe.
pub const ALPHAS: [f64; 3] = [100.0, 10.0, 1.0];

#[derive(Clone, Debug)]
pub struct Row {
    /// Hedef hafta sırası; aynı haftanın satırları birlikte test edilir.
    pub week: i64,
    pub x: Vec<f64>,
    pub y: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Logistic {
    pub features: Vec<String>,
    pub mean: Vec<f64>,
    pub sd: Vec<f64>,
    pub coef: Vec<f64>,
    pub intercept: f64,
    pub alpha: f64,
    pub rows: usize,
}

impl Logistic {
    pub fn p_up(&self, x: &[f64]) -> Result<f64> {
        ensure!(
            x.len() == self.coef.len(),
            "özellik sayısı modelle uyuşmuyor"
        );
        let mut z = self.intercept;
        for (i, x) in x.iter().enumerate() {
            z += self.coef[i] * (x - self.mean[i]) / self.sd[i];
        }
        ensure!(z.is_finite(), "model sonucu sonlu değil");
        Ok(1.0 / (1.0 + (-z).exp()))
    }
}

pub fn fit(rows: &[Row], names: &[&str], alpha: f64) -> Result<Logistic> {
    let (n, k) = (rows.len(), names.len());
    let ups = rows.iter().filter(|r| r.y).count();
    ensure!(ups > 0 && ups < n, "eğitimde iki sınıf da bulunmalı");
    ensure!(
        rows.iter()
            .all(|r| r.x.len() == k && r.x.iter().all(|v| v.is_finite())),
        "eksik özellik"
    );
    let mut mean = vec![0.0; k];
    let mut sd = vec![0.0; k];
    for j in 0..k {
        mean[j] = rows.iter().map(|r| r.x[j]).sum::<f64>() / n as f64;
        let ss: f64 = rows.iter().map(|r| (r.x[j] - mean[j]).powi(2)).sum();
        sd[j] = (ss / (n - 1) as f64).sqrt();
        ensure!(sd[j] > 0.0, "{}: sabit özellik", names[j]);
    }
    let x = Array2::from_shape_fn((n, k), |(i, j)| (rows[i].x[j] - mean[j]) / sd[j]);
    let y = Array1::from_iter(rows.iter().map(|r| r.y));
    let fitted = LogisticRegression::default()
        .alpha(alpha)
        .max_iterations(1000)
        // Kayıp ~6000 iken daha küçük gradyan f64 çözünürlüğünün altında kalır; katsayı hatası ~1e-7.
        .gradient_tolerance(1e-4)
        .fit(&Dataset::new(x, y))
        .context("lojistik model eğitilemedi")?;
    // linfa pozitif sınıfı kendisi seçer; katsayılar "yükseliş" yönüne çevrilir.
    let sign = if fitted.labels().pos.class { 1.0 } else { -1.0 };
    Ok(Logistic {
        features: names.iter().map(|s| (*s).to_owned()).collect(),
        mean,
        sd,
        coef: fitted.params().iter().map(|c| c * sign).collect(),
        intercept: fitted.intercept() * sign,
        alpha,
        rows: n,
    })
}

/// Genişleyen pencere: her hafta yalnız önceki haftaların satırlarıyla tahmin edilir.
/// Dönüş: `alpha` başına `(satır indeksi, p)`.
pub fn walk_forward(
    rows: &[Row],
    names: &[&str],
    from_week: i64,
) -> Result<Vec<Vec<(usize, f64)>>> {
    ensure!(
        rows.is_sorted_by_key(|r| r.week),
        "satırlar haftaya göre sıralı değil"
    );
    let mut out = vec![Vec::new(); ALPHAS.len()];
    let mut i = rows.partition_point(|r| r.week < from_week);
    while i < rows.len() {
        let end = rows.partition_point(|r| r.week <= rows[i].week);
        for (preds, alpha) in out.iter_mut().zip(ALPHAS) {
            let model = fit(&rows[..i], names, alpha)?;
            for (j, row) in rows.iter().enumerate().take(end).skip(i) {
                preds.push((j, model.p_up(&row.x)?));
            }
        }
        i = end;
    }
    Ok(out)
}

pub fn best_alpha(rows: &[Row], preds: &[Vec<(usize, f64)>]) -> f64 {
    let score = |preds: &Vec<(usize, f64)>| -> f64 {
        preds
            .iter()
            .map(|(i, p)| brier(*p, rows[*i].y))
            .sum::<f64>()
            / preds.len() as f64
    };
    let mut best = (f64::INFINITY, ALPHAS[0]);
    for (preds, alpha) in preds.iter().zip(ALPHAS) {
        let s = score(preds);
        if s < best.0 {
            best = (s, alpha);
        }
    }
    best.1
}

/// Son `weeks` haftada ileri doğrulamayla `alpha` seçer, bütün satırlarda yeniden eğitir.
pub fn select_and_fit(rows: &[Row], names: &[&str], weeks: usize) -> Result<Logistic> {
    let mut ids: Vec<i64> = rows.iter().map(|r| r.week).collect();
    ids.dedup();
    ensure!(ids.len() > weeks, "doğrulama için yeterli hafta yok");
    let preds = walk_forward(rows, names, ids[ids.len() - weeks])?;
    fit(rows, names, best_alpha(rows, &preds))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(n: i64) -> Vec<Row> {
        (0..n)
            .map(|w| {
                let a = ((w * 37) % 101) as f64 / 50.0 - 1.0;
                let b = ((w * 53) % 97) as f64 / 48.0 - 1.0;
                Row {
                    week: w,
                    x: vec![a, b],
                    y: a + 0.3 * ((w % 7) as f64 / 3.0 - 1.0) > 0.0,
                }
            })
            .collect()
    }

    #[test]
    fn larger_alpha_shrinks_and_direction_is_up() {
        let rows = rows(300);
        let strong = fit(&rows, &["a", "b"], 100.0).unwrap();
        let weak = fit(&rows, &["a", "b"], 1.0).unwrap();
        assert!(weak.coef[0] > strong.coef[0] && strong.coef[0] > 0.0);
        assert!(weak.p_up(&[1.0, 0.0]).unwrap() > 0.9);
        assert!(weak.p_up(&[-1.0, 0.0]).unwrap() < 0.1);
    }

    #[test]
    fn walk_forward_ignores_later_outcomes() {
        let a = rows(80);
        let mut b = a.clone();
        for r in &mut b[60..] {
            r.y = !r.y;
        }
        let run = |rows: &[Row]| walk_forward(rows, &["a", "b"], 60).unwrap();
        assert_eq!(run(&a)[0][0], run(&b)[0][0]);
        assert_ne!(run(&a)[0][10], run(&b)[0][10]);
    }

    #[test]
    fn first_order_condition_holds() {
        // Σ(p - y)·x + alpha·w = 0: alpha = 1/C tanımını doğrular.
        let rows = rows(200);
        let m = fit(&rows, &["a", "b"], 10.0).unwrap();
        for j in 0..2 {
            let g: f64 = rows
                .iter()
                .map(|r| {
                    (m.p_up(&r.x).unwrap() - f64::from(u8::from(r.y))) * (r.x[j] - m.mean[j])
                        / m.sd[j]
                })
                .sum();
            assert!((g + m.alpha * m.coef[j]).abs() < 1e-4, "{g} {}", m.coef[j]);
        }
    }
}
