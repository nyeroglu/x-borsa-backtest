//! Emtia kontratları ve borsa tatilleri: `configs/contracts.csv`, `configs/holidays.csv`.

use std::{collections::BTreeSet, path::Path};

use anyhow::{Context, Result, ensure};
use jiff::civil::Date;
use serde::{Deserialize, Deserializer, de::Error};

pub const CODES: [&str; 15] = [
    "GC", "SI", "HG", "PL", "PA", "CL", "BZ", "NG", "ZC", "ZW", "ZS", "KC", "SB", "CC", "CT",
];

/// Kontrat, hedef cumadan en az bu kadar takvim günü sonra kapanmalı veya bildirime girmelidir.
const MIN_DAYS: i32 = 10;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contract {
    pub code: String,
    pub contract: String,
    pub yahoo: String,
    pub cnbc: String,
    pub last_trade: Date,
    /// Nakdî uzlaşmada yoktur; dosyada `uygulanmaz` yazar.
    #[serde(deserialize_with = "first_notice")]
    pub first_notice: Option<Date>,
    pub source: String,
}

fn first_notice<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Date>, D::Error> {
    let text = String::deserialize(d)?;
    if text == "uygulanmaz" {
        return Ok(None);
    }
    text.parse().map(Some).map_err(D::Error::custom)
}

impl Contract {
    /// Son işlem ve ilk bildirim gününden erken olanı.
    pub fn deadline(&self) -> Date {
        self.first_notice
            .map_or(self.last_trade, |d| d.min(self.last_trade))
    }

    fn check(&self) -> Result<()> {
        ensure!(
            CODES.contains(&self.code.as_str()),
            "bilinmeyen kod: {}",
            self.code
        );
        let month = self.contract.strip_prefix(&self.code).unwrap_or("");
        ensure!(
            matches!(month.as_bytes(), [m, y1, y2]
                if b"FGHJKMNQUVXZ".contains(m) && y1.is_ascii_digit() && y2.is_ascii_digit()),
            "geçersiz kontrat: {}",
            self.contract
        );
        ensure!(
            self.yahoo
                .strip_prefix(&self.contract)
                .is_some_and(|s| [".CMX", ".NYM", ".CBT", ".NYB"].contains(&s)),
            "{}: geçersiz Yahoo sembolü {}",
            self.contract,
            self.yahoo
        );
        ensure!(
            !self.cnbc.is_empty() && self.source.starts_with("https://"),
            "{}: CNBC sembolü veya kaynak eksik",
            self.contract
        );
        Ok(())
    }
}

pub fn load(root: &Path) -> Result<Vec<Contract>> {
    let path = root.join("configs/contracts.csv");
    let reader = csv::Reader::from_path(&path).with_context(|| path.display().to_string())?;
    parse(reader).with_context(|| path.display().to_string())
}

fn parse<R: std::io::Read>(mut reader: csv::Reader<R>) -> Result<Vec<Contract>> {
    let all: Vec<Contract> = reader.deserialize().collect::<Result<_, _>>()?;
    let mut seen = BTreeSet::new();
    for c in &all {
        c.check()?;
        ensure!(
            seen.insert(&c.contract),
            "yinelenen kontrat: {}",
            c.contract
        );
    }
    Ok(all)
}

/// Kapanışı veya ilk bildirimi hedef cumadan en az 10 takvim günü sonra olan en yakın kontrat.
pub fn select<'a>(all: &'a [Contract], code: &str, target_friday: Date) -> Option<&'a Contract> {
    all.iter()
        .filter(|c| c.code == code && (c.deadline() - target_friday).get_days() >= MIN_DAYS)
        .min_by_key(|c| c.deadline())
}

/// Varlığın `holidays.csv` içindeki takvimi.
pub fn calendar_of(code: &str) -> &'static str {
    match code {
        "SP500" => "NYSE",
        "BIST100" => "BIST",
        "KC" | "SB" | "CC" | "CT" => "ICE_US",
        "GC" | "SI" | "HG" | "PL" | "PA" | "CL" | "BZ" | "NG" | "ZC" | "ZW" | "ZS" => "CME",
        _ => panic!("takvimi tanımsız varlık: {code}"),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Closed,
    Early,
}

#[derive(Deserialize)]
struct Holiday {
    calendar: String,
    date: Date,
    kind: Kind,
}

/// Takvimin tam kapalı günleri; erken kapanışlar seans sayıldığından dönmez.
pub fn holidays(root: &Path, calendar: &str) -> Result<Vec<Date>> {
    let path = root.join("configs/holidays.csv");
    let mut reader = csv::Reader::from_path(&path).with_context(|| path.display().to_string())?;
    let mut closed = Vec::new();
    for row in reader.deserialize() {
        let row: Holiday = row.with_context(|| path.display().to_string())?;
        if row.calendar == calendar && matches!(row.kind, Kind::Closed) {
            closed.push(row.date);
        }
    }
    ensure!(!closed.is_empty(), "tatil takvimi yok: {calendar}");
    Ok(closed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::{ToSpan, civil::date};

    fn root() -> &'static Path {
        Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
    }

    #[test]
    fn first_week_selects_expected_contracts() {
        let all = load(root()).unwrap();
        let picked = CODES.map(|c| select(&all, c, date(2027, 1, 8)).unwrap().contract.as_str());
        assert_eq!(
            picked,
            [
                "GCG27", "SIH27", "HGH27", "PLJ27", "PAH27", "CLG27", "BZH27", "NGG27", "ZCH27",
                "ZWH27", "ZSH27", "KCH27", "SBH27", "CCH27", "CTH27"
            ]
        );
    }

    #[test]
    fn every_2027_week_has_all_contracts() {
        let all = load(root()).unwrap();
        for week in 0..52 {
            let friday = date(2027, 1, 8) + (7 * week).days();
            for code in CODES {
                assert!(select(&all, code, friday).is_some(), "{code} {friday}");
            }
        }
    }

    #[test]
    fn ten_days_is_enough_nine_is_not() {
        let all = load(root()).unwrap();
        // Altında sınırı ilk bildirim (29 Ocak), petrolde son işlem (20 Ocak) belirler.
        for (code, last_ok, now, next) in [
            ("GC", date(2027, 1, 19), "GCG27", "GCJ27"),
            ("CL", date(2027, 1, 10), "CLG27", "CLH27"),
        ] {
            assert_eq!(select(&all, code, last_ok).unwrap().contract, now);
            let day_later = last_ok.tomorrow().unwrap();
            assert_eq!(select(&all, code, day_later).unwrap().contract, next);
        }
    }

    #[test]
    fn bad_rows_are_rejected() {
        let header = "code,contract,yahoo,cnbc,last_trade,first_notice,source\n";
        let good = "BZ,BZH27,BZH27.NYM,@LCO27H,2027-01-29,uygulanmaz,https://x\n";
        let read = |rows: &str| {
            parse(csv::Reader::from_reader(
                format!("{header}{rows}").as_bytes(),
            ))
        };
        assert_eq!(read(good).unwrap()[0].first_notice, None);
        assert!(read(&good.repeat(2)).is_err());
        for (from, to) in [
            ("uygulanmaz", ""),
            ("2027-01-29", "2027-02-30"),
            ("BZH27.NYM", "BZJ27.NYM"),
            ("BZ,", "XX,"),
        ] {
            assert!(read(&good.replacen(from, to, 1)).is_err(), "{from} -> {to}");
        }
    }

    #[test]
    fn early_closes_are_sessions() {
        let nyse = holidays(root(), calendar_of("SP500")).unwrap();
        assert!(nyse.contains(&date(2026, 12, 25)));
        assert!(!nyse.contains(&date(2026, 12, 24)));
        for code in CODES.into_iter().chain(["BIST100"]) {
            let closed = holidays(root(), calendar_of(code)).unwrap();
            assert!(closed.contains(&date(2027, 1, 1)), "{code}");
        }
        assert!(holidays(root(), "YOK").is_err());
    }
}
