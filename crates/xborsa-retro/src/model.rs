//! L2 logistic ve genişleyen pencereli aylık ileri test.

use std::ops::Range;

use anyhow::{Context, Result, ensure};
use jiff::{ToSpan, civil::Date};
use linfa::{Dataset, traits::Fit};
use linfa_logistic::LogisticRegression;
use ndarray::{Array1, Array2, ArrayView1, Axis};
use serde::Serialize;

use crate::{
    config::Config,
    panel::{A, P, Row, T, T_SHUFFLED},
    stats::mean,
};

pub const MODELS: [&str; 4] = ["price", "attention", "full", "placebo"];
pub const PRICE: usize = 0;
pub const FULL: usize = 2;
pub const PLACEBO: usize = 3;

fn columns(model: usize) -> Vec<usize> {
    let groups: &[Range<usize>] = match model {
        PRICE => &[P],
        1 => &[P, A],
        FULL => &[P, A, T],
        _ => &[P, A, T_SHUFFLED],
    };
    groups.iter().cloned().flatten().collect()
}

/// Bir test ayının seans aralıkları.
#[derive(Debug, PartialEq)]
pub struct Split {
    pub train: Range<usize>,
    pub validation: Range<usize>,
    pub test: Range<usize>,
}

/// Etiket ertesi seansın 09:30 açılışında gerçekleşir. Doğrulamanın (testin) ilk kararı o
/// seansın 09:00'undadır; bu yüzden bir önceki seansın satırı eğitime (doğrulamaya) girmez.
pub fn split(
    sessions: &[Date],
    days: &Range<usize>,
    month: Date,
    validation: i32,
) -> Result<Split> {
    let at = |d: Date| {
        sessions
            .partition_point(|s| *s < d)
            .clamp(days.start, days.end)
    };
    let val = at(month.checked_sub(validation.months())?);
    let test = at(month);
    let end = at(month.checked_add(1.month())?);
    ensure!(
        days.start + 1 < val && val + 1 < test && test < end,
        "{month}: eğitim, doğrulama veya test boş"
    );
    Ok(Split {
        train: days.start..val - 1,
        validation: val..test - 1,
        test: test..end,
    })
}

/// Satırlar gün sırasındadır.
fn within<'a>(rows: &'a [Row], days: &Range<usize>) -> &'a [Row] {
    let from = rows.partition_point(|r| r.day < days.start);
    let to = rows.partition_point(|r| r.day < days.end);
    &rows[from..to]
}

/// Yalnız eğitim satırlarından öğrenilen ortalama ve sapma.
struct Scaler {
    columns: Vec<usize>,
    mean: Array1<f64>,
    sd: Array1<f64>,
}

impl Scaler {
    fn fit(rows: &[Row], columns: Vec<usize>) -> Result<Self> {
        let x = matrix(rows, &columns);
        let mean = x.mean_axis(Axis(0)).context("eğitim satırı yok")?;
        let sd = x.std_axis(Axis(0), 0.0);
        ensure!(sd.iter().all(|s| *s > 0.0), "eğitimde sabit özellik var");
        Ok(Self { columns, mean, sd })
    }

    fn apply(&self, rows: &[Row]) -> Array2<f64> {
        (matrix(rows, &self.columns) - &self.mean) / &self.sd
    }
}

fn matrix(rows: &[Row], columns: &[usize]) -> Array2<f64> {
    Array2::from_shape_fn((rows.len(), columns.len()), |(i, j)| rows[i].x[columns[j]])
}

/// Günlük ortalama Brier, gün sırasıyla.
pub fn daily_brier(rows: &[Row], p: ArrayView1<f64>) -> Vec<f64> {
    let loss: Vec<f64> = rows
        .iter()
        .zip(p)
        .map(|(r, p)| (p - f64::from(r.up)).powi(2))
        .collect();
    let mut from = 0;
    rows.chunk_by(|a, b| a.day == b.day)
        .map(|day| {
            let part = &loss[from..from + day.len()];
            from += day.len();
            mean(part)
        })
        .collect()
}

#[derive(Serialize)]
pub struct Fold {
    pub month: String,
    pub train_rows: usize,
    pub validation_rows: usize,
    pub test_rows: usize,
    /// `MODELS` sırasıyla seçilen ceza.
    pub alpha: [f64; 4],
}

pub struct Forecasts<'a> {
    /// Test satırları, gün ve hisse sırasıyla.
    pub rows: &'a [Row],
    /// `p[model][satır]`
    pub p: [Array1<f64>; 4],
    pub folds: Vec<Fold>,
}

pub fn walk_forward<'a>(
    rows: &'a [Row],
    sessions: &[Date],
    days: &Range<usize>,
    cfg: &Config,
) -> Result<Forecasts<'a>> {
    let mut p: [Vec<f64>; 4] = Default::default();
    let mut folds = Vec::new();
    let mut tested: Option<Range<usize>> = None;
    for month in 1..=12 {
        let month = Date::new(cfg.panel.test_year, month, 1)?;
        let split = split(sessions, days, month, cfg.panel.validation_months)?;
        let train = within(rows, &split.train);
        let validation = within(rows, &split.validation);
        let test = within(rows, &split.test);
        let y = Array1::from_iter(train.iter().map(|r| usize::from(r.up)));
        let mut alpha = [0.0; 4];
        for (model, out) in p.iter_mut().enumerate() {
            let scaler = Scaler::fit(train, columns(model))?;
            let data = Dataset::new(scaler.apply(train), y.clone());
            let x_val = scaler.apply(validation);
            let mut best = None;
            // Büyük cezadan küçüğe; eşitlikte büyük olan kalır.
            for &a in &cfg.alphas {
                let fit = LogisticRegression::default()
                    .alpha(a)
                    .max_iterations(1000)
                    .fit(&data)?;
                let brier = mean(&daily_brier(
                    validation,
                    fit.predict_probabilities(&x_val).view(),
                ));
                if best.as_ref().is_none_or(|(b, _, _)| brier < *b) {
                    best = Some((brier, a, fit));
                }
            }
            let (_, a, fit) = best.context("alpha listesi boş")?;
            alpha[model] = a;
            out.extend(fit.predict_probabilities(&scaler.apply(test)));
        }
        folds.push(Fold {
            month: month.strftime("%Y-%m").to_string(),
            train_rows: train.len(),
            validation_rows: validation.len(),
            test_rows: test.len(),
            alpha,
        });
        let start = tested.map_or(split.test.start, |t| t.start);
        tested = Some(start..split.test.end);
    }
    Ok(Forecasts {
        rows: within(rows, &tested.context("test ayı yok")?),
        p: p.map(Array1::from_vec),
        folds,
    })
}

#[cfg(test)]
mod tests {
    use jiff::civil::{Weekday, date};

    use super::*;

    #[test]
    fn unrealized_labels_are_dropped_at_both_boundaries() {
        let sessions: Vec<Date> = date(2014, 9, 1)
            .series(1.day())
            .take_while(|d| *d < date(2015, 3, 1))
            .filter(|d| !matches!(d.weekday(), Weekday::Saturday | Weekday::Sunday))
            .collect();
        let days = 0..sessions.len() - 1;
        let s = split(&sessions, &days, date(2015, 1, 1), 2).unwrap();
        let last = |r: &Range<usize>| sessions[r.end - 1];
        // 31 Ekim'in etiketi 3 Kasım 09:30'da belli olur; doğrulama kararı 09:00'dadır.
        assert_eq!(last(&s.train), date(2014, 10, 30));
        assert_eq!(sessions[s.validation.start], date(2014, 11, 3));
        // 31 Aralık'ın etiketi testin ilk açılışındadır.
        assert_eq!(last(&s.validation), date(2014, 12, 30));
        assert_eq!(sessions[s.test.start], date(2015, 1, 1));
        assert_eq!(last(&s.test), date(2015, 1, 30));
        // Her satırın etiketi (day + 1) sonraki bölümün ilk kararından önce gerçekleşmiştir.
        assert!(s.train.end - 1 + 1 < s.validation.start);
        assert!(s.validation.end - 1 + 1 < s.test.start);
    }
}
