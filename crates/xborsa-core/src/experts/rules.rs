//! Uzman iddiasının türü, seans takvimi, puanı ve betimsel tabloları. Ağ ve dosya yazımı yoktur.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use anyhow::{Context, Result};
use jiff::{
    SignedDuration, Timestamp,
    civil::{Date, Time, Weekday, date},
    tz::TimeZone,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{contracts, prices::Closes};

pub const CODES: [&str; 6] = ["U1", "U2", "U3", "U4", "U5", "U6"];
pub const INSUFFICIENT: &str = "YETERSİZ VERİ";
/// Son vade; veri kilidi bundan hesaplanır.
pub const LAST_MATURITY: Date = date(2027, 12, 31);
/// `holidays.csv` öncesini kapsamaz; daha eski seans günleri fiyat verisinden okunur.
const COVERED: Date = date(2026, 12, 24);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub first_monday: Date,
    pub last_published: Date,
    pub last_maturity: Date,
    pub history_year: i16,
    pub timezone: String,
    pub title_roots: Vec<String>,
    pub longer_than_seconds: i64,
    pub lock_hours: i64,
    pub coding_days: i64,
    pub duplicate_days: i64,
    pub consistency_days: i64,
    pub same_maturity_days: i32,
    pub min_scored: usize,
    pub second_coder_one_in: u8,
    pub match_seconds: u32,
    pub slots: Vec<String>,
    pub names: BTreeMap<Asset, String>,
    pub fx_closed: Vec<Date>,
    pub sources: BTreeMap<String, Source>,
    pub extract: Extract,
}

/// Kapanışın en erken ve en geç anı; aradaki fiyat ne önce ne sonra sayılır.
#[derive(Deserialize)]
pub struct Source {
    calendar: String,
    timezone: String,
    close_from: Time,
    close_to: Time,
}

#[derive(Deserialize)]
pub struct Extract {
    pub model: String,
    pub prompt: String,
    pub schema: Value,
}

impl Config {
    pub fn day(&self, at: Timestamp) -> Result<Date> {
        Ok(at.in_tz(&self.timezone)?.date())
    }

    pub fn midnight(&self, day: Date) -> Result<Timestamp> {
        Ok(day.in_tz(&self.timezone)?.timestamp())
    }
}

pub fn hours(n: i64) -> SignedDuration {
    SignedDuration::from_hours(n)
}

pub fn days(n: i64) -> SignedDuration {
    hours(24 * n)
}

pub fn utc_day(at: Timestamp) -> Date {
    at.to_zoned_datetime(TimeZone::UTC).date()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Asset {
    Bist100,
    Sp500,
    #[serde(rename = "USDTRY")]
    UsdTry,
    XauOz,
    XauGram,
    XagOz,
    XagGram,
    Brent,
    Wti,
    Btc,
}

impl Asset {
    /// Fiyatın `sources` içindeki bileşenleri; gramda ons ve dolar/TL.
    pub fn legs(self) -> &'static [&'static str] {
        match self {
            Self::Bist100 => &["BIST100"],
            Self::Sp500 => &["SP500"],
            Self::UsdTry => &["USDTRY"],
            Self::XauOz => &["GC"],
            Self::XauGram => &["GC", "USDTRY"],
            Self::XagOz => &["SI"],
            Self::XagGram => &["SI", "USDTRY"],
            Self::Brent => &["BZ"],
            Self::Wti => &["CL"],
            Self::Btc => &["BTC"],
        }
    }

    /// Vadeli kontrat kodu.
    pub fn future(self) -> Option<&'static str> {
        Some(self.legs()[0]).filter(|l| contracts::CODES.contains(l))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Direction,
    LevelEnd,
    LevelWithin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Up,
    Down,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Claim {
    pub asset: Option<Asset>,
    pub kind: Kind,
    pub direction: Option<Direction>,
    pub level: Option<f64>,
    pub maturity: Option<Date>,
    pub conditional: bool,
    /// Başkasının görüşünü aktarıyor.
    pub quoted: bool,
    /// Konuşan, örneklemdeki kişinin kendisi.
    pub by_expert: bool,
    /// Videodaki yeri.
    pub at_seconds: u32,
    /// Önceki ters görüşten dönüşü gerekçelendiriyor.
    #[serde(default)]
    pub explained: bool,
    #[serde(default)]
    pub quote: String,
    /// Kodlayıcının puanlanmama açıklaması.
    #[serde(default)]
    pub note: String,
}

/// Puanlanmama nedeni.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    NotExpert,
    Quoted,
    Conditional,
    UnknownAsset,
    NoMaturity,
    NotMatured,
    NoDirection,
    MaturityBeforeBase,
    TargetPassed,
    Duplicate,
    PriceMissing,
}

type Essence = (
    Option<Asset>,
    Kind,
    Option<Direction>,
    Option<f64>,
    Option<Date>,
);

impl Claim {
    /// Fiyata bakmadan belli olan neden.
    pub fn unscorable(&self) -> Option<Reason> {
        let stated = match self.kind {
            Kind::Direction => self.direction.is_some(),
            _ => self.level.is_some(),
        };
        [
            (!self.by_expert, Reason::NotExpert),
            (self.quoted, Reason::Quoted),
            (self.conditional, Reason::Conditional),
            (self.asset.is_none(), Reason::UnknownAsset),
            (self.maturity.is_none(), Reason::NoMaturity),
            (self.maturity > Some(LAST_MATURITY), Reason::NotMatured),
            (!stated, Reason::NoDirection),
        ]
        .into_iter()
        .find_map(|(bad, reason)| bad.then_some(reason))
    }

    /// Aynı ve değişmiş iddia bununla ayrılır.
    fn essence(&self) -> Essence {
        let direct = self.kind == Kind::Direction;
        let (direction, level) = if direct {
            (self.direction, None)
        } else {
            (None, self.level)
        };
        (self.asset, self.kind, direction, level, self.maturity)
    }

    pub fn month(&self) -> Option<String> {
        self.maturity.map(|d| d.strftime("%Y-%m").to_string())
    }
}

// --- Seanslar ---

struct Leg {
    tz: TimeZone,
    close: (Time, Time),
    closed: BTreeSet<Date>,
    early: BTreeSet<Date>,
    daily: bool,
}

/// Fiyatın bütün bileşenleri açıksa seans vardır.
pub struct Calendar(Vec<Leg>);

impl Calendar {
    pub fn new(root: &Path, cfg: &Config, legs: &[&str]) -> Result<Self> {
        #[derive(Deserialize)]
        struct Holiday {
            calendar: String,
            date: Date,
            kind: Option<String>,
        }
        let mut holidays: Vec<Holiday> = Vec::new();
        for path in ["configs/holidays.csv", "configs/holidays-extra.csv"] {
            if root.join(path).exists() {
                let rows = csv::Reader::from_path(root.join(path))?.into_deserialize();
                holidays.extend(rows.collect::<Result<Vec<Holiday>, _>>().context(path)?);
            }
        }
        let leg = |name: &&str| -> Result<Leg> {
            let s = cfg.sources.get(*name).context("fiyat kaynağı yok")?;
            let (early, closed): (Vec<&Holiday>, Vec<_>) = holidays
                .iter()
                .filter(|h| h.calendar == s.calendar)
                .partition(|h| h.kind.as_deref() == Some("early"));
            let mut closed: BTreeSet<Date> = closed.iter().map(|h| h.date).collect();
            if s.calendar == "FX" {
                closed.extend(&cfg.fx_closed);
            }
            Ok(Leg {
                tz: TimeZone::get(&s.timezone)?,
                close: (s.close_from, s.close_to),
                closed,
                early: early.iter().map(|h| h.date).collect(),
                daily: s.calendar == "DAILY",
            })
        };
        Ok(Self(legs.iter().map(leg).collect::<Result<_>>()?))
    }

    /// Kapanışın en erken ve en geç anı. Yarım günde öğleden sonrası belirsiz sayılır.
    pub fn window(&self, day: Date) -> Result<(Timestamp, Timestamp)> {
        let mut range = (Timestamp::MAX, Timestamp::MIN);
        for leg in &self.0 {
            let early = leg.early.contains(&day);
            let from = if early {
                Time::midnight().with().hour(12).build()?
            } else {
                leg.close.0
            };
            let at = |t: Time| leg.tz.to_timestamp(day.to_datetime(t));
            range = (range.0.min(at(from)?), range.1.max(at(leg.close.1)?));
        }
        Ok(range)
    }

    fn open(&self, day: Date, closes: &Closes) -> bool {
        if day < COVERED {
            return closes.contains_key(&day);
        }
        let weekend = matches!(day.weekday(), Weekday::Saturday | Weekday::Sunday);
        self.0
            .iter()
            .all(|l| l.daily || !(weekend || l.closed.contains(&day)))
    }

    /// `day` ve sonrasında (`step` 1) ya da öncesinde (−1) koşulu sağlayan ilk seans.
    fn find(
        &self,
        day: Date,
        step: i64,
        closes: &Closes,
        fits: impl Fn((Timestamp, Timestamp)) -> bool,
    ) -> Result<Option<Date>> {
        for i in 0..30 {
            let day = day.checked_add(days(step * i))?;
            if self.open(day, closes) && fits(self.window(day)?) {
                return Ok(Some(day));
            }
        }
        Ok(None)
    }

    /// `since` anından sonraki ilk kapanış ve vadedeki (tatilse önceki) kapanış.
    /// Vade bazdan sonra değilse `None`.
    pub fn span(
        &self,
        since: Timestamp,
        maturity: Date,
        closes: &Closes,
    ) -> Result<Option<(Date, Date)>> {
        let base = self.find(utc_day(since).yesterday()?, 1, closes, |w| w.0 > since)?;
        let end = self.find(maturity, -1, closes, |_| true)?;
        Ok(base.zip(end).filter(|(base, end)| end > base))
    }

    fn last_before(&self, at: Timestamp, closes: &Closes) -> Result<Option<Date>> {
        self.find(utc_day(at).tomorrow()?, -1, closes, |w| w.1 < at)
    }
}

// --- Puan ---

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Score {
    pub reason: Option<Reason>,
    /// Seviye, yayından önceki son kapanışa göre yöne çevrilir.
    pub up: Option<bool>,
    pub base: Option<Date>,
    pub end: Option<Date>,
    pub y: Option<bool>,
    pub hit: Option<bool>,
    /// Vade içi seviye: yalnız kendi tablosunda.
    pub within: Option<bool>,
}

/// `since`: iki tarafın ortak bazını belirleyen kilit anı.
pub fn score(
    claim: &Claim,
    published: Timestamp,
    since: Timestamp,
    cal: &Calendar,
    closes: &Closes,
) -> Result<Score> {
    let mut out = Score::default();
    out.reason = judge(claim, published, since, cal, closes, &mut out)?;
    Ok(out)
}

fn judge(
    claim: &Claim,
    published: Timestamp,
    since: Timestamp,
    cal: &Calendar,
    closes: &Closes,
    out: &mut Score,
) -> Result<Option<Reason>> {
    let (None, Some(maturity)) = (claim.unscorable(), claim.maturity) else {
        return Ok(claim.unscorable());
    };
    if closes.is_empty() {
        return Ok(Some(Reason::PriceMissing));
    }
    let Some((base, end)) = cal.span(since, maturity, closes)? else {
        return Ok(Some(Reason::MaturityBeforeBase));
    };
    (out.base, out.end) = (Some(base), Some(end));
    let before = cal.last_before(published, closes)?;
    let (Some(first), Some(last)) = (closes.get(&base), closes.get(&end)) else {
        return Ok(Some(Reason::PriceMissing));
    };
    out.up = claim.direction.map(|d| d == Direction::Up);
    if let (true, Some(level)) = (claim.kind != Kind::Direction, claim.level) {
        let Some(before) = before.and_then(|d| closes.get(&d)) else {
            return Ok(Some(Reason::PriceMissing));
        };
        let up = level > *before;
        out.up = Some(up);
        let reached = |close: f64| if up { close >= level } else { close <= level };
        if reached(*first) {
            return Ok(Some(Reason::TargetPassed));
        }
        if claim.kind == Kind::LevelWithin {
            let mut after = closes.range(base.tomorrow()?..=end);
            out.within = Some(after.any(|(_, c)| reached(*c)));
            return Ok(None);
        }
    }
    out.y = Some(last > first);
    out.hit = out.up.map(|up| Some(up) == out.y);
    Ok(None)
}

/// Olayın kanıtlı zamanı.
#[derive(Clone, Copy, Debug)]
pub struct Proof {
    pub stamped: Timestamp,
    pub rekor: Option<Timestamp>,
}

impl Proof {
    fn by(self, limit: Timestamp) -> bool {
        self.stamped <= limit && self.rekor.is_some_and(|r| r <= limit)
    }
}

/// Defter ve özel ayrıntıdan birleştirilen iddia.
pub struct Item {
    pub claim_id: String,
    pub code: String,
    pub published: Timestamp,
    /// Geçmiş yayınlarda yoktur.
    pub lock: Option<Proof>,
    pub locked: Option<Claim>,
    /// AI sorusunda kilitlenen kontrat.
    pub contract: Option<String>,
    /// En az iki modelin medyanı.
    pub median: Option<f64>,
    pub coding: Option<Proof>,
    /// Kodlayıcının doğruladığı iddia.
    pub coded: Option<Claim>,
}

impl Item {
    pub fn since(&self) -> Timestamp {
        self.lock.map_or(self.published, |l| l.stamped)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Zamanında kilitlenen, zamanında kodlanan ve değişmeyen iddia.
    Main,
    /// Geç, değişmiş veya sonradan bulunan iddia: gösterilir, karşılaştırılmaz.
    Separate,
    History,
}

/// İddianın bir sürümü: insanın kodladığı veya elemeden önce kilitlenen.
#[derive(Clone, Debug)]
pub struct Side {
    pub claim: Option<Claim>,
    pub score: Score,
    /// AI ile karşılaştırılabilir.
    pub timely: bool,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub claim_id: String,
    pub code: String,
    pub published: Timestamp,
    pub class: Class,
    pub rejected: bool,
    pub coded: Side,
    pub locked: Side,
    pub ai_hit: Option<bool>,
    y: Option<bool>,
}

/// `price`: bir iddia sürümünün takvimi ve kapanışları.
pub fn evaluate<'a>(
    cfg: &Config,
    item: &Item,
    price: impl Fn(&Claim) -> Result<(&'a Calendar, &'a Closes)>,
) -> Result<Row> {
    let mut lock_limit = item.published + hours(cfg.lock_hours);
    let mut mark = |claim: &Option<Claim>| -> Result<Score> {
        let Some(claim) = claim else {
            return Ok(Score::default());
        };
        if let Some(reason) = claim.unscorable() {
            return Ok(Score {
                reason: Some(reason),
                ..Score::default()
            });
        }
        let (cal, closes) = price(claim)?;
        let score = score(claim, item.published, item.since(), cal, closes)?;
        if let Some(base) = score.base {
            // Rekor kaydı da baz kapanıştan önce olmalıdır.
            lock_limit = lock_limit.min(cal.window(base)?.0);
        }
        Ok(score)
    };
    let (locked, coded) = (mark(&item.locked)?, mark(&item.coded)?);
    let essence = |c: &Option<Claim>| c.as_ref().map(Claim::essence);
    let same = essence(&item.coded) == essence(&item.locked);
    let coded_late = match (item.coding, &item.coded) {
        (Some(proof), Some(claim)) => {
            let known = proof.stamped.max(proof.rekor.unwrap_or(proof.stamped));
            !proof.by(item.published + days(cfg.coding_days))
                || claim.maturity.is_some_and(|m| m <= utc_day(known))
        }
        _ => false,
    };
    let timely = item.lock.is_some_and(|l| l.by(lock_limit));
    let class = match (item.lock, &item.coded) {
        (None, _) => Class::History,
        (_, Some(_)) if !timely || coded_late || !same => Class::Separate,
        _ => Class::Main,
    };
    let y = locked.y.or(coded.y.filter(|_| same));
    Ok(Row {
        claim_id: item.claim_id.clone(),
        code: item.code.clone(),
        published: item.published,
        class,
        rejected: item.coding.is_some() && item.coded.is_none(),
        coded: Side {
            claim: item.coded.clone(),
            score: coded,
            timely: class == Class::Main,
        },
        locked: Side {
            claim: item.locked.clone(),
            score: locked,
            timely,
        },
        ai_hit: item.median.zip(y).map(|(p, y)| (p >= 0.5) == y),
        y,
    })
}

impl Row {
    fn pair(&self, side: &Side) -> Option<Pair> {
        let claim = side.claim.as_ref().filter(|_| side.timely)?;
        Some(Pair {
            code: self.code.clone(),
            month: claim.month()?,
            event: Some((claim.asset?, side.score.end?)),
            ai_hit: self.ai_hit?,
            hit: side.score.hit?,
            y: self.y?,
        })
    }

    pub fn public(&self) -> Value {
        let claim = self.locked.claim.as_ref().or(self.coded.claim.as_ref());
        json!({
            "claim_id": self.claim_id,
            "maturity_month": claim.and_then(Claim::month),
            "hit": self.coded.score.hit,
            "locked_hit": self.locked.score.hit,
            "ai_hit": self.ai_hit,
            "compared": self.pair(&self.coded).is_some(),
            "locked_compared": self.pair(&self.locked).is_some(),
        })
    }
}

/// Aynı kişinin aynı iddiası 7 gün içinde bir kez, ilk yayınıyla sayılır.
pub fn dedup(rows: &mut [Row], cfg: &Config) {
    rows.sort_by(|a, b| (a.published, &a.claim_id).cmp(&(b.published, &b.claim_id)));
    let sides: [fn(&mut Row) -> &mut Side; 2] = [|r| &mut r.coded, |r| &mut r.locked];
    for side in sides {
        let mut kept: Vec<(String, bool, Essence, Timestamp)> = Vec::new();
        for row in rows.iter_mut() {
            let (code, at) = (row.code.clone(), row.published);
            let Side {
                claim: Some(claim),
                score,
                timely,
            } = side(row)
            else {
                continue;
            };
            if score.hit.or(score.within).is_none() {
                continue;
            }
            let key = (code, *timely, claim.essence());
            if kept.iter().any(|k| {
                (&k.0, k.1, &k.2) == (&key.0, key.1, &key.2)
                    && at.duration_since(k.3) <= days(cfg.duplicate_days)
            }) {
                (score.reason, score.hit, score.within) = (Some(Reason::Duplicate), None, None);
            } else {
                kept.push((key.0, key.1, key.2, at));
            }
        }
    }
}

// --- Betimsel sonuç ---

/// Aynı soruya uzman ve AI medyanının yanıtı.
pub struct Pair {
    pub code: String,
    pub month: String,
    /// `varlık × vade günü`: bağımsız gözlem sayısının üst sınırı.
    pub event: Option<(Asset, Date)>,
    pub ai_hit: bool,
    pub hit: bool,
    pub y: bool,
}

fn mean(values: impl Iterator<Item = f64>) -> Option<f64> {
    let (sum, n) = values.fold((0.0, 0_u32), |(s, n), v| (s + v, n + 1));
    (n > 0).then(|| sum / f64::from(n))
}

fn rate(values: impl Iterator<Item = bool>) -> Option<f64> {
    mean(values.map(|v| f64::from(u8::from(v))))
}

/// `d = isabet(AI) − isabet(uzman)`. İddialar bağımsız olmadığından p-değeri üretilmez.
pub fn comparison(pairs: &[Pair]) -> Value {
    let difference = |pairs: &mut dyn Iterator<Item = &Pair>| {
        mean(pairs.map(|p| f64::from(i8::from(p.ai_hit) - i8::from(p.hit))))
    };
    let months: BTreeSet<&str> = pairs.iter().map(|p| p.month.as_str()).collect();
    let by_month = months.iter().map(|month| {
        let of = || pairs.iter().filter(|p| p.month == *month);
        json!({
            "month": month,
            "n": of().count(),
            "ai_rate": rate(of().map(|p| p.ai_hit)),
            "expert_rate": rate(of().map(|p| p.hit)),
            "difference": difference(&mut of()),
        })
    });
    let by_person = CODES
        .iter()
        .filter_map(|code| difference(&mut pairs.iter().filter(|p| p.code == *code)));
    let ai_only = pairs.iter().filter(|p| p.ai_hit && !p.hit).count();
    let expert_only = pairs.iter().filter(|p| !p.ai_hit && p.hit).count();
    json!({
        "n": pairs.len(),
        "ai_rate": rate(pairs.iter().map(|p| p.ai_hit)),
        "expert_rate": rate(pairs.iter().map(|p| p.hit)),
        "difference": difference(&mut pairs.iter()),
        "discordant": ai_only + expert_only,
        "ai_only_right": ai_only,
        "expert_only_right": expert_only,
        "equal_weight_difference": mean(by_person),
        "always_up_rate": rate(pairs.iter().map(|p| p.y)),
        "unique_asset_days": pairs.iter().filter_map(|p| p.event).collect::<BTreeSet<_>>().len(),
        "by_month": by_month.collect::<Vec<_>>(),
    })
}

/// 30 gün içinde, aynı varlık ve ±7 gün vadede karşılaştırılabilir ve gerekçesiz ters çiftler.
/// `rows` yayın sırasındadır.
fn consistency(rows: &[&Row], cfg: &Config) -> Value {
    let views: Vec<(&Claim, Date, bool, Timestamp)> = rows
        .iter()
        .filter(|r| r.coded.score.reason != Some(Reason::Duplicate))
        .filter_map(|r| {
            let claim = r.coded.claim.as_ref()?;
            let up = r.coded.score.up?;
            (claim.kind != Kind::LevelWithin).then_some((claim, claim.maturity?, up, r.published))
        })
        .collect();
    let (mut pairs, mut opposite) = (0, 0);
    for (i, a) in views.iter().enumerate() {
        for b in &views[i + 1..] {
            let near = (a.1 - b.1).get_days().abs() <= cfg.same_maturity_days;
            let recent = b.3.duration_since(a.3) <= days(cfg.consistency_days);
            if a.0.asset == b.0.asset && near && recent {
                pairs += 1;
                opposite += u32::from(a.2 != b.2 && !b.0.explained);
            }
        }
    }
    json!({"pairs": pairs, "contradictions": opposite})
}

/// 20'den az iddiada oran verilmez.
fn table(hits: &[bool], cfg: &Config) -> Value {
    let enough = hits.len() >= cfg.min_scored;
    json!({
        "scored": hits.len(),
        "rate": rate(hits.iter().copied()).filter(|_| enough),
        "status": (!enough).then_some(INSUFFICIENT),
    })
}

fn person(code: &str, rows: &[Row], cfg: &Config) -> Value {
    let of = |class: Class| -> Vec<&Row> {
        let mine = rows.iter().filter(|r| r.code == code && r.class == class);
        mine.collect()
    };
    let hits =
        |rows: &[&Row]| -> Vec<bool> { rows.iter().filter_map(|r| r.coded.score.hit).collect() };
    let main = of(Class::Main);
    let mut reasons: BTreeMap<String, usize> = BTreeMap::new();
    for row in &main {
        let reason = match row.coded.score.reason {
            _ if row.rejected => json!("rejected"),
            _ if row.coded.claim.is_none() => json!("not_coded"),
            reason => json!(reason),
        };
        if let Some(reason) = reason.as_str() {
            *reasons.entry(reason.to_owned()).or_default() += 1;
        }
    }
    let within: Vec<bool> = main.iter().filter_map(|r| r.coded.score.within).collect();
    let months: BTreeSet<String> = main
        .iter()
        .filter(|r| r.coded.score.hit.is_some())
        .filter_map(|r| r.coded.claim.as_ref()?.month())
        .collect();
    let same: Vec<Pair> = main.iter().filter_map(|r| r.pair(&r.coded)).collect();
    let shown = |rate: Option<f64>| rate.filter(|_| same.len() >= cfg.min_scored);
    let mut out = table(&hits(&main), cfg);
    let more = json!({
        "code": code,
        "unscored": reasons.values().sum::<usize>(),
        "unscored_reasons": reasons,
        "compared": same.len(),
        "ai_rate": shown(rate(same.iter().map(|p| p.ai_hit))),
        "compared_rate": shown(rate(same.iter().map(|p| p.hit))),
        "maturity_months": months.len(),
        "consistency": consistency(&main, cfg),
        "within": table(&within, cfg),
        "separate": table(&hits(&of(Class::Separate)), cfg),
        "history": table(&hits(&of(Class::History)), cfg),
    });
    if let (Some(out), Value::Object(more)) = (out.as_object_mut(), more) {
        out.extend(more);
    }
    out
}

/// `double`: iki kodlayıcının aynı videolardaki listeleri.
pub fn summary(rows: &[Row], double: &[(Vec<Claim>, Vec<Claim>)], cfg: &Config) -> Value {
    let coded: Vec<Pair> = rows.iter().filter_map(|r| r.pair(&r.coded)).collect();
    let locked: Vec<Pair> = rows.iter().filter_map(|r| r.pair(&r.locked)).collect();
    json!({
        "comparison": comparison(&coded),
        "locked_comparison": comparison(&locked),
        "experts": CODES.map(|c| person(c, rows, cfg)),
        "agreement": agreement(double, cfg),
    })
}

fn kappa(labels: &[(String, String)]) -> Option<f64> {
    let share = |f: &dyn Fn(&(String, String)) -> bool| rate(labels.iter().map(f));
    let names: BTreeSet<&String> = labels.iter().flat_map(|(a, b)| [a, b]).collect();
    let mut chance = 0.0;
    for name in names {
        chance += share(&|l| l.0 == *name)? * share(&|l| l.1 == *name)?;
    }
    // Tek sınıf kullanıldıysa kappa tanımsızdır.
    (chance < 1.0).then_some((share(&|l| l.0 == l.1)? - chance) / (1.0 - chance))
}

/// İddiayı bulma ve sınıflandırma uyumu ayrı ölçülür.
fn agreement(videos: &[(Vec<Claim>, Vec<Claim>)], cfg: &Config) -> Value {
    let label = |c: &Claim| match (c.unscorable(), c.kind) {
        (Some(_), _) => "unscored".to_owned(),
        (None, Kind::Direction) => format!("{:?}", c.direction),
        (None, kind) => format!("{kind:?}"),
    };
    let (mut first, mut second, mut empty) = (0, 0, 0);
    let (mut labels, mut maturities) = (Vec::new(), Vec::new());
    for (a, b) in videos {
        first += a.len();
        second += b.len();
        empty += usize::from(a.is_empty() && b.is_empty());
        let mut rest: Vec<&Claim> = b.iter().collect();
        for x in a {
            let gap = |y: &Claim| x.at_seconds.abs_diff(y.at_seconds);
            let near = (0..rest.len())
                .filter(|i| rest[*i].asset == x.asset && gap(rest[*i]) <= cfg.match_seconds)
                .min_by_key(|i| gap(rest[*i]));
            if let Some(i) = near {
                let y = rest.remove(i);
                labels.push((label(x), label(y)));
                maturities.push(x.maturity == y.maturity);
            }
        }
    }
    let matched = labels.len();
    let found = first + second;
    json!({
        "videos": videos.len(),
        "both_empty": empty,
        "detection": {
            "first": first, "second": second, "matched": matched,
            "f1": (found > 0).then(|| 2.0 * matched as f64 / found as f64),
        },
        "classification": {
            "n": matched,
            "same_rate": rate(labels.iter().map(|(a, b)| a == b)),
            "kappa": kappa(&labels),
            "same_maturity_rate": rate(maturities.into_iter()),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::{
        super::{config, tests::*},
        *,
    };

    const PUBLISHED: &str = "2027-02-01T18:00:00Z";
    const LOCKED: &str = "2027-02-02T18:00:00Z";
    const CODED: &str = "2027-02-05T10:00:00Z";
    const END: Date = date(2027, 2, 12);

    fn calendar(asset: Asset) -> Calendar {
        let dir = root();
        Calendar::new(dir.path(), &config(dir.path()).unwrap(), asset.legs()).unwrap()
    }

    fn cfg() -> Config {
        config(root().path()).unwrap()
    }

    fn level(kind: Kind, level: f64) -> Claim {
        Claim {
            kind,
            level: Some(level),
            ..claim(Asset::Bist100, true, END)
        }
    }

    fn mark(claim: &Claim, rows: &[(i8, f64)]) -> Score {
        let closes = rows.iter().map(|(d, c)| (date(2027, 2, *d), *c)).collect();
        let cal = calendar(Asset::Bist100);
        score(claim, ts(PUBLISHED), ts(LOCKED), &cal, &closes).unwrap()
    }

    #[test]
    fn unusable_statements_are_not_scored() {
        let good = claim(Asset::Bist100, true, END);
        let prices = [(1, 100.0), (3, 101.0), (12, 105.0)];
        assert_eq!(mark(&good, &prices).hit, Some(true));
        type Change = fn(&mut Claim);
        let cases: [(Change, Reason); 6] = [
            (|c| c.conditional = true, Reason::Conditional),
            (|c| c.maturity = None, Reason::NoMaturity),
            (|c| c.quoted = true, Reason::Quoted),
            (|c| c.by_expert = false, Reason::NotExpert),
            (|c| c.maturity = Some(date(2028, 1, 3)), Reason::NotMatured),
            (
                |c| c.maturity = Some(date(2027, 2, 3)),
                Reason::MaturityBeforeBase,
            ),
        ];
        for (change, reason) in cases {
            let mut claim = good.clone();
            change(&mut claim);
            let score = mark(&claim, &prices);
            assert_eq!((score.reason, score.hit), (Some(reason), None));
        }
    }

    #[test]
    fn level_is_read_against_the_close_before_publication() {
        // 38'de "39 olur"; baz 39,20 ise hedef aşılmıştır.
        let up = level(Kind::LevelEnd, 39.0);
        let passed = mark(&up, &[(1, 38.0), (3, 39.2), (12, 41.0)]);
        assert_eq!(
            (passed.reason, passed.hit),
            (Some(Reason::TargetPassed), None)
        );
        let open = mark(&up, &[(1, 38.0), (3, 38.5), (12, 38.2)]);
        assert_eq!((open.up, open.hit), (Some(true), Some(false)));
        let down = mark(
            &level(Kind::LevelEnd, 37.0),
            &[(1, 38.0), (3, 38.5), (12, 38.2)],
        );
        assert_eq!((down.up, down.hit), (Some(false), Some(true)));
        let within = level(Kind::LevelWithin, 40.0);
        let touched = mark(&within, &[(1, 38.0), (3, 38.5), (9, 40.1), (12, 38.0)]);
        assert_eq!(
            (touched.within, touched.hit, touched.y),
            (Some(true), None, None)
        );
    }

    #[test]
    fn base_is_the_first_close_after_the_lock() {
        let none = Closes::new();
        let span = |asset, since: &str, end| calendar(asset).span(ts(since), end, &none).unwrap();
        let bist = |since: &str| span(Asset::Bist100, since, END).unwrap().0;
        assert_eq!(bist("2027-02-02T14:59:59Z"), date(2027, 2, 2));
        // Kapanış anının kendisi "sonra" sayılmaz.
        assert_eq!(bist("2027-02-02T15:00:00Z"), date(2027, 2, 3));
        assert_eq!(bist("2027-02-05T16:00:00Z"), date(2027, 2, 8));
        let before = |at: &str| calendar(Asset::Bist100).last_before(ts(at), &none).unwrap();
        assert_eq!(before("2027-02-02T15:05:00Z"), Some(date(2027, 2, 1)));
        // 1 Ocak'ta yalnız bitcoin kapanır.
        let year = date(2027, 1, 1);
        let end = |asset| span(asset, "2026-12-28T00:00:00Z", year).unwrap().1;
        assert_eq!(end(Asset::XauGram), date(2026, 12, 31));
        assert_eq!(end(Asset::Btc), year);
    }

    fn row(lock: &str, coding: &str, coded: Option<Claim>) -> Row {
        let at = |text: &str| Proof {
            stamped: ts(text).min(ts("2027-02-03T18:00:00Z")),
            rekor: Some(ts(text)),
        };
        let maturity = coded.as_ref().and_then(|c| c.maturity).unwrap_or(END);
        let item = Item {
            claim_id: "1".into(),
            code: "U1".into(),
            published: ts(PUBLISHED),
            lock: Some(at(lock)),
            locked: Some(claim(Asset::Bist100, true, maturity)),
            contract: None,
            median: Some(0.4),
            coding: Some(at(coding)),
            coded,
        };
        let cal = calendar(Asset::Bist100);
        let closes = (1..=28).map(|d| (date(2027, 2, d), f64::from(d))).collect();
        evaluate(&cfg(), &item, |_| Ok((&cal, &closes))).unwrap()
    }

    #[test]
    fn late_or_changed_claims_are_shown_but_not_compared() {
        let up = claim(Asset::Bist100, true, END);
        let compared = |r: &Row| {
            let public = r.public();
            (
                public["compared"] == true,
                public["locked_compared"] == true,
            )
        };
        let good = row("2027-02-03T18:00:00Z", CODED, Some(up.clone()));
        assert_eq!(compared(&good), (true, true));
        assert_eq!(
            (good.coded.score.hit, good.ai_hit),
            (Some(true), Some(false))
        );
        assert_eq!(good.coded.score.base, good.locked.score.base);
        // 48 saat + 1 saniye; Rekor baz kapanıştan sonra (kilit 2 Şubat sabahı).
        let late = row("2027-02-03T18:00:01Z", CODED, Some(up.clone()));
        assert_eq!(compared(&late), (false, false));
        assert_eq!(late.coded.score.hit, Some(true));
        // Vade gününde kodlama, 14 gün dolmamış olsa da geçtir.
        let after = row(LOCKED, "2027-02-12T10:00:00Z", Some(up));
        assert_eq!(compared(&after), (false, true));
        assert_eq!(
            (after.class, after.coded.score.hit),
            (Class::Separate, Some(true))
        );
        let far = claim(Asset::Bist100, true, date(2027, 2, 26));
        let after = row(LOCKED, "2027-02-15T18:00:01Z", Some(far));
        assert_eq!(compared(&after), (false, true));
        let down = row(LOCKED, CODED, Some(claim(Asset::Bist100, false, END)));
        assert_eq!(compared(&down), (false, true));
        let rejected = row(LOCKED, CODED, None);
        assert_eq!(
            (rejected.rejected, compared(&rejected)),
            (true, (false, true))
        );
    }

    fn view(id: u8, code: &str, published: &str, up: bool, day: i8) -> Row {
        let mut row = row(
            LOCKED,
            CODED,
            Some(claim(Asset::Bist100, up, date(2027, 2, day))),
        );
        row.locked = row.coded.clone();
        (row.class, row.coded.timely) = (Class::Main, true);
        (row.claim_id, row.code) = (id.to_string(), code.into());
        row.published = ts(published);
        row
    }

    #[test]
    fn repeated_claim_counts_once_in_seven_days() {
        let mut rows = vec![
            view(3, "U1", "2027-02-08T18:00:01Z", true, 26),
            view(1, "U1", "2027-02-01T18:00:00Z", true, 26),
            view(2, "U1", "2027-02-08T18:00:00Z", true, 26),
            view(4, "U2", "2027-02-02T18:00:00Z", true, 26),
            view(5, "U1", "2027-02-02T18:00:00Z", false, 26),
        ];
        dedup(&mut rows, &cfg());
        let mut dropped = rows.iter().filter(|r| r.coded.score.hit.is_none());
        assert_eq!(dropped.next().unwrap().claim_id, "2");
        assert!(dropped.next().is_none());
    }

    #[test]
    fn comparison_matches_hand_calculation() {
        let pair = |code: &str, day: i8, ai_hit, hit| Pair {
            code: code.into(),
            month: format!("2027-0{day}"),
            event: Some((Asset::Wti, date(2027, 3, day))),
            ai_hit,
            hit,
            y: ai_hit,
        };
        let out = comparison(&[
            pair("U1", 5, true, false),
            pair("U1", 5, true, true),
            pair("U1", 5, true, false),
            pair("U2", 9, false, true),
        ]);
        assert_eq!((&out["n"], &out["discordant"]), (&json!(4), &json!(3)));
        assert_eq!(
            (&out["difference"], &out["always_up_rate"]),
            (&json!(0.25), &json!(0.75))
        );
        // U1 farkı 2/3, U2 farkı −1.
        let equal = out["equal_weight_difference"].as_f64().unwrap();
        assert!((equal + 1.0 / 6.0).abs() < 1e-12);
        assert_eq!(out["unique_asset_days"], 2);
        assert_eq!(out["by_month"][1]["difference"], -1.0);
    }

    #[test]
    fn few_claims_and_contradictions_are_reported() {
        let cfg = cfg();
        let rows: Vec<Row> = (0..20)
            .map(|i| view(i, "U1", PUBLISHED, i != 0, 12))
            .collect();
        let few = person("U1", &rows[..19], &cfg);
        assert_eq!(
            (&few["status"], &few["rate"]),
            (&json!(INSUFFICIENT), &Value::Null)
        );
        let enough = person("U1", &rows, &cfg);
        assert_eq!(
            (&enough["status"], &enough["rate"]),
            (&Value::Null, &json!(0.95))
        );

        let first = view(1, "U1", "2027-02-01T18:00:00Z", true, 12);
        let mut second = view(2, "U1", "2027-02-20T18:00:00Z", false, 19);
        let count = |b: &Row| consistency(&[&first, b], &cfg)["contradictions"].clone();
        assert_eq!(count(&second), 1);
        second.coded.claim.as_mut().unwrap().explained = true;
        assert_eq!(count(&second), 0);
        second.published = ts("2027-03-03T18:00:01Z");
        assert_eq!(consistency(&[&first, &second], &cfg)["pairs"], 0);
    }

    #[test]
    fn coder_agreement_separates_finding_from_labelling() {
        let of = |asset, up, at_seconds| Claim {
            at_seconds,
            ..claim(asset, up, END)
        };
        let videos = [
            (
                vec![of(Asset::Bist100, true, 60), of(Asset::Wti, true, 60)],
                vec![of(Asset::Bist100, false, 100), of(Asset::Wti, true, 900)],
            ),
            (
                vec![of(Asset::Wti, true, 60)],
                vec![of(Asset::Wti, true, 60)],
            ),
            (vec![], vec![]),
        ];
        let out = agreement(&videos, &cfg());
        assert_eq!(
            (&out["both_empty"], &out["detection"]["matched"]),
            (&json!(1), &json!(2))
        );
        assert_eq!(out["detection"]["f1"], 4.0 / 6.0);
        assert_eq!(out["classification"]["same_rate"], 0.5);
        let label = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        let labels = [
            label("a", "a"),
            label("b", "b"),
            label("a", "b"),
            label("a", "a"),
        ];
        assert!((kappa(&labels).unwrap() - 0.5).abs() < 1e-12);
    }
}
