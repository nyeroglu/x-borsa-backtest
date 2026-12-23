//! Seans günleri: hafta içi günlerden resmî tatiller çıkarılır.

use anyhow::{Result, ensure};
use jiff::civil::{Date, Weekday};

pub fn sessions(from: Date, to: Date, holidays: &[Date]) -> Vec<Date> {
    let mut out = Vec::new();
    let mut day = from;
    while day <= to {
        let weekend = matches!(day.weekday(), Weekday::Saturday | Weekday::Sunday);
        if !weekend && !holidays.contains(&day) {
            out.push(day);
        }
        day = day.tomorrow().expect("tarih aralığı");
    }
    out
}

/// Verilen sıralı seanslarda `season` yılının ralli bazı ve bitişi:
/// Aralık'ın son `dec` seansından önceki seans ve Ocak'ın `jan`'ıncı seansı.
pub fn rally_window(
    sessions: &[Date],
    season: i16,
    dec: usize,
    jan: usize,
) -> Result<(Date, Date)> {
    let split = sessions.partition_point(|d| d.year() <= season);
    ensure!(split > dec, "{season}: Aralık seansları eksik");
    let base = sessions[split - dec - 1];
    ensure!(
        base.year() == season && base.month() == 12,
        "{season}: baz seansı Aralık'ta değil ({base})"
    );
    let end = sessions.get(split + jan - 1).copied();
    let end = end.filter(|d| d.year() == season + 1 && d.month() == 1);
    match end {
        Some(end) => Ok((base, end)),
        None => anyhow::bail!("{season}: Ocak seansları eksik"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    #[test]
    fn rally_2026_windows_differ_by_market() {
        let span = |h: &[Date]| sessions(date(2026, 12, 1), date(2027, 1, 31), h);
        let us = span(&[date(2026, 12, 25), date(2027, 1, 1)]);
        let tr = span(&[date(2027, 1, 1)]);
        assert_eq!(
            rally_window(&us, 2026, 5, 2).unwrap(),
            (date(2026, 12, 23), date(2027, 1, 5))
        );
        assert_eq!(
            rally_window(&tr, 2026, 5, 2).unwrap(),
            (date(2026, 12, 24), date(2027, 1, 5))
        );
    }
}
