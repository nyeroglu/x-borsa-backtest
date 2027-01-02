//! 2027 haftalık serisi: takvim, eğitim, tahmin, sonuç ve kaçırılan hücreler.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use jiff::{
    Timestamp, ToSpan,
    civil::{Date, Weekday, date},
    tz::TimeZone,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};

use crate::{
    contracts::{self, CODES, Contract},
    features,
    ledger::{Event, Ledger, State, canonical, list_of, public_pem, sha256_hex, str_of},
    llm_panel::{self, AssetInput},
    model::{self, Logistic, Row},
    prices::{self, Closes, Fetched},
    settle::{self, Ends, Outcome},
    stats,
    xcounts::{self, Daily, Kind, Market},
};

pub const CONFIG: &str = "configs/weekly-2027.json";
pub const CALENDAR: &str = "configs/weekly-2027.csv";
pub const MODELS: &str = "configs/weekly-2027-models.json";
const EXTRA_CLOSURES: &str = "configs/holidays-extra.csv";
const REGISTERED: [&str; 13] = [
    CONFIG,
    CALENDAR,
    MODELS,
    "configs/contracts.csv",
    "configs/holidays.csv",
    "configs/x-queries.json",
    "configs/llm-panel.json",
    "configs/experts-sample.json",
    "docs/analysis-plan-weekly.md",
    "docs/uzman-kodlama-rehberi.md",
    "ledger/trust/digicert.pem",
    "ledger/trust/freetsa.pem",
    "ledger/trust/rekor.pub",
];
const INDEXES: [&str; 2] = ["SP500", "BIST100"];

#[derive(Deserialize)]
pub struct Config {
    pub series: String,
    pub first_sunday: Date,
    pub weeks: u32,
    pub train_until: Date,
    pub x_from: Date,
    pub llm_slots: Vec<String>,
    pub names: BTreeMap<String, String>,
}

/// Bir hedefin takvimdeki yeri.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Slot {
    pub week: String,
    pub asset: String,
    pub deadline: Timestamp,
    pub monday: Date,
    pub base_session: Date,
    pub end_session: Date,
}

impl Slot {
    pub fn id(&self) -> String {
        format!("weekly-{}-{}", self.week, self.asset)
    }

    fn friday(&self) -> Date {
        self.monday.checked_add(4.days()).expect("takvim aralığı")
    }
}

fn load<T: DeserializeOwned>(path: &Path) -> Result<T> {
    let data = fs::read(path).with_context(|| path.display().to_string())?;
    serde_json::from_slice(&data).with_context(|| path.display().to_string())
}

fn save(path: &Path, value: &impl Serialize) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, canonical(&serde_json::to_value(value)?))?;
    fs::File::open(&tmp)?.sync_all()?;
    Ok(fs::rename(&tmp, path)?)
}

pub fn config(root: &Path) -> Result<Config> {
    load(&root.join(CONFIG))
}

pub fn assets() -> impl Iterator<Item = &'static str> {
    INDEXES.into_iter().chain(CODES)
}

fn is_index(asset: &str) -> bool {
    INDEXES.contains(&asset)
}

/// Endekste `price_x`, emtiada `price` sanal bahsi belirler.
fn official(asset: &str) -> &'static str {
    if is_index(asset) { "price_x" } else { "price" }
}

fn forecasters(cfg: &Config, asset: &str) -> Vec<String> {
    let own: &[&str] = if is_index(asset) {
        &["base", "price", "price_x"]
    } else {
        &["base", "price"]
    };
    own.iter()
        .map(|s| (*s).to_owned())
        .chain(cfg.llm_slots.iter().cloned())
        .collect()
}

/// `monday` haftasının son seansı.
fn last_session(monday: Date, holidays: &[Date]) -> Option<Date> {
    (0..5)
        .rev()
        .filter_map(|d| monday.checked_add(d.days()).ok())
        .find(|d| !holidays.contains(d))
}

pub fn build_calendar(root: &Path, cfg: &Config) -> Result<Vec<Slot>> {
    ensure!(
        cfg.first_sunday.weekday() == Weekday::Sunday,
        "ilk tahmin günü pazar olmalı"
    );
    let mut out = Vec::new();
    for w in 0..i64::from(cfg.weeks) {
        let sunday = cfg.first_sunday.checked_add((7 * w).days())?;
        let monday = sunday.tomorrow()?;
        let iso = monday.iso_week_date();
        for asset in assets() {
            let holidays = contracts::holidays(root, contracts::calendar_of(asset))?;
            let base = (1..4)
                .filter_map(|back| monday.checked_sub((7 * back).days()).ok())
                .find_map(|m| last_session(m, &holidays))
                .context("baz seansı bulunamadı")?;
            let end = last_session(monday, &holidays)
                .with_context(|| format!("{asset}: {monday} haftasında planlı seans yok"))?;
            out.push(Slot {
                week: format!("{}-W{:02}", iso.year(), iso.week()),
                asset: asset.to_owned(),
                deadline: sunday.at(21, 0, 0, 0).in_tz("UTC")?.timestamp(),
                monday,
                base_session: base,
                end_session: end,
            });
        }
    }
    Ok(out)
}

pub fn write_calendar(root: &Path) -> Result<usize> {
    let slots = build_calendar(root, &config(root)?)?;
    let mut out = csv::Writer::from_path(root.join(CALENDAR))?;
    for s in &slots {
        out.serialize(s)?;
    }
    out.flush()?;
    Ok(slots.len())
}

pub fn calendar(root: &Path) -> Result<Vec<Slot>> {
    let mut file = csv::Reader::from_path(root.join(CALENDAR))?;
    Ok(file.deserialize().collect::<Result<_, _>>()?)
}

// --- Eğitim ---------------------------------------------------------------

#[derive(Serialize, Deserialize)]
pub struct IndexModel {
    pub ups: u32,
    pub weeks: u32,
    pub p0: f64,
    pub price: Logistic,
    pub price_x: Logistic,
    /// Duyarlılık: yalnız baz seansından önce tamamlanan UTC günlerindeki gönderiler.
    pub price_x_pre: Logistic,
    pub retro: Retro,
}

/// 2023–2026 ileri doğrulama sonucu; `alpha` da yalnız geçmişten seçilir.
#[derive(Serialize, Deserialize)]
pub struct Retro {
    pub from: Date,
    pub weeks: usize,
    pub brier: BTreeMap<String, f64>,
}

#[derive(Serialize, Deserialize)]
pub struct Models {
    pub trained_until: Date,
    pub contracts: Vec<String>,
    pub raw_sha256: BTreeMap<String, String>,
    pub commodity: Logistic,
    pub index: BTreeMap<String, IndexModel>,
}

pub fn models(root: &Path) -> Result<Models> {
    load(&root.join(MODELS))
}

struct Pair {
    monday: Date,
    base: Date,
    end: Date,
}

fn monday_of(day: Date) -> Date {
    let back = i64::from(day.weekday().to_monday_zero_offset());
    day.checked_sub(back.days()).expect("takvim aralığı")
}

fn week_no(monday: Date) -> i64 {
    i64::from((monday - date(2000, 1, 3)).get_days() / 7)
}

/// Ardışık iki haftanın son kapanışları; arada boş hafta varsa atlanır.
fn pairs(closes: &Closes) -> Vec<Pair> {
    let mut last: BTreeMap<Date, Date> = BTreeMap::new();
    for day in closes.keys() {
        last.insert(monday_of(*day), *day);
    }
    let weeks: Vec<_> = last.into_iter().collect();
    weeks
        .windows(2)
        .filter(|w| (w[1].0 - w[0].0).get_days() == 7)
        .map(|w| Pair {
            monday: w[1].0,
            base: w[0].1,
            end: w[1].1,
        })
        .collect()
}

pub fn commodity_rows(all: &[Closes]) -> Vec<Row> {
    let mut rows: Vec<Row> = all
        .iter()
        .flat_map(|closes| {
            pairs(closes).into_iter().filter_map(|p| {
                let x = features::price(&features::upto(closes, p.base))?;
                Some(Row {
                    week: week_no(p.monday),
                    x: features::commodity(x).to_vec(),
                    y: closes[&p.end] > closes[&p.base],
                })
            })
        })
        .collect();
    rows.sort_by_key(|r| r.week);
    rows
}

/// Aynı hafta için üç özellik kümesi: `price_x` ve kısa pencereli `price_x`.
/// `price`, ilk satırların baştaki dört sütunudur; üç model aynı haftalarda eğitilir.
pub fn index_rows(
    closes: &Closes,
    daily: &Daily,
    market: Market,
    x_from: Date,
) -> Result<(Vec<Row>, Vec<Row>)> {
    let (mut full, mut pre) = (Vec::new(), Vec::new());
    for p in pairs(closes) {
        let saturday = p.monday.checked_sub(9.days())?;
        if saturday.checked_sub((26 * 7).days())? < x_from {
            continue;
        }
        let Some(price) = features::price(&features::upto(closes, p.base)) else {
            continue;
        };
        let row = |days: i64| -> Result<Row> {
            let mut x = price.to_vec();
            x.extend(features::x(daily, market, saturday, days, p.monday)?);
            Ok(Row {
                week: week_no(p.monday),
                x,
                y: closes[&p.end] > closes[&p.base],
            })
        };
        full.push(row(7)?);
        pre.push(row(i64::from((p.base - saturday).get_days()))?);
    }
    Ok((full, pre))
}

/// Qwen yeniden oynatmasının 17 fiyat serisi: iki endeks 2019'dan, emtiada `target` haftası
/// için seçilen kontratlar.
pub fn replay_closes(root: &Path, until: Date, target: Date) -> Result<BTreeMap<String, Closes>> {
    let table = contracts::load(root)?;
    let mut out = BTreeMap::new();
    for asset in INDEXES {
        let got = index_closes(asset, date(2018, 9, 1), until, root)?;
        out.insert(asset.to_owned(), bounded(got.closes, until)?);
    }
    for code in CODES {
        let c = contracts::select(&table, code, target)
            .with_context(|| format!("{code}: kontrat yok"))?;
        let raw = root.join("private/raw");
        let got = prices::yahoo_daily(&c.yahoo, date(2024, 1, 1), until, &raw)?;
        out.insert(code.to_owned(), bounded(got.closes, until)?);
    }
    Ok(out)
}

/// `before` haftasından önceki satırlarla eğitilen, X kullanmayan endeks modelinin
/// sonraki her hafta için `p` değeri (pazartesiye göre).
pub fn frozen_price(closes: &Closes, before: Date) -> Result<BTreeMap<Date, f64>> {
    let names = &features::INDEX_PRICE;
    let mut rows = Vec::new();
    let mut later = Vec::new();
    for p in pairs(closes) {
        let Some(x) = features::price(&features::upto(closes, p.base)) else {
            continue;
        };
        if p.monday < before {
            rows.push(Row {
                week: week_no(p.monday),
                x: x.to_vec(),
                y: closes[&p.end] > closes[&p.base],
            });
        } else {
            later.push((p.monday, x));
        }
    }
    let model = model::select_and_fit(&rows, names, INDEX_VALIDATION_WEEKS)?;
    later
        .into_iter()
        .map(|(monday, x)| Ok((monday, model.p_up(&x)?)))
        .collect()
}

const INDEX_VALIDATION_WEEKS: usize = 104;
const COMMODITY_VALIDATION_WEEKS: usize = 26;
const MIN_TRAIN_ROWS: usize = 52;

fn price_only(rows: &[Row]) -> Vec<Row> {
    let cut = |r: &Row| Row {
        x: r.x[..4].to_vec(),
        ..r.clone()
    };
    rows.iter().map(cut).collect()
}

pub fn train_index(full: &[Row], pre: &[Row]) -> Result<IndexModel> {
    let price = price_only(full);
    let ups = u32::try_from(full.iter().filter(|r| r.y).count())?;
    let weeks = u32::try_from(full.len())?;
    let fit =
        |rows: &[Row], names: &[&str]| model::select_and_fit(rows, names, INDEX_VALIDATION_WEEKS);
    let mut brier = BTreeMap::new();
    let from = date(2023, 1, 2);
    let mut n = 0;
    for (name, rows, names) in [
        ("price", &price[..], &features::INDEX_PRICE[..]),
        ("price_x", full, &features::INDEX_X[..]),
        ("price_x_pre", pre, &features::INDEX_X[..]),
    ] {
        let scores = nested(rows, names, week_no(from))?;
        n = scores.len();
        brier.insert(name.to_owned(), scores.iter().sum::<f64>() / n as f64);
    }
    // Sabit oran da her hafta yalnız geçmişten hesaplanır.
    let start = full.partition_point(|r| r.week < week_no(from));
    let base: f64 = (start..full.len())
        .map(|i| {
            let k = full[..i].iter().filter(|r| r.y).count();
            stats::brier((k + 1) as f64 / (i + 2) as f64, full[i].y)
        })
        .sum();
    brier.insert("base".into(), base / n as f64);
    Ok(IndexModel {
        ups,
        weeks,
        p0: f64::from(ups + 1) / f64::from(weeks + 2),
        price: fit(&price, &features::INDEX_PRICE)?,
        price_x: fit(full, &features::INDEX_X)?,
        price_x_pre: fit(pre, &features::INDEX_X)?,
        retro: Retro {
            from,
            weeks: n,
            brier,
        },
    })
}

/// Her hafta `alpha`, yalnız önceki 104 haftanın ileri tahminleriyle seçilir.
fn nested(rows: &[Row], names: &[&str], from_week: i64) -> Result<Vec<f64>> {
    let first = rows.get(MIN_TRAIN_ROWS).context("eğitim satırı az")?.week;
    let preds = model::walk_forward(rows, names, first)?;
    let start = preds[0].partition_point(|(i, _)| rows[*i].week < from_week);
    ensure!(
        start >= INDEX_VALIDATION_WEEKS,
        "ileri doğrulama için geçmiş kısa: {start} hafta"
    );
    Ok((start..preds[0].len())
        .map(|t| {
            let past: Vec<_> = preds
                .iter()
                .map(|p| p[t - INDEX_VALIDATION_WEEKS..t].to_vec())
                .collect();
            let alpha = model::best_alpha(rows, &past);
            let k = model::ALPHAS.iter().position(|a| *a == alpha).unwrap_or(0);
            let (i, p) = preds[k][t];
            stats::brier(p, rows[i].y)
        })
        .collect())
}

fn index_closes(asset: &str, from: Date, to: Date, root: &Path) -> Result<Fetched> {
    let raw = root.join("private/raw");
    match asset {
        "SP500" => prices::yahoo_daily("^GSPC", from, to, &raw),
        "BIST100" => prices::is_yatirim_xu100(from, to, &raw),
        _ => bail!("endeks değil: {asset}"),
    }
}

fn market(asset: &str) -> Market {
    if asset == "SP500" {
        Market::US
    } else {
        Market::TR
    }
}

pub fn train(root: &Path) -> Result<Models> {
    let cfg = config(root)?;
    let raw = root.join("private/raw");
    let mut raw_sha256 = BTreeMap::new();
    let table = contracts::load(root)?;
    let friday = cfg.first_sunday.checked_add(5.days())?;
    let mut names = Vec::new();
    let mut closes = Vec::new();
    for code in CODES {
        let c = contracts::select(&table, code, friday)
            .with_context(|| format!("{code}: kontrat yok"))?;
        let got = prices::yahoo_daily(&c.yahoo, date(2024, 1, 1), cfg.train_until, &raw)?;
        raw_sha256.insert(c.yahoo.clone(), got.raw_sha256);
        names.push(c.contract.clone());
        closes.push(bounded(got.closes, cfg.train_until).with_context(|| c.yahoo.clone())?);
    }
    let commodity = model::select_and_fit(
        &commodity_rows(&closes),
        &features::COMMODITY,
        COMMODITY_VALIDATION_WEEKS,
    )?;
    let daily = xcounts::daily(root)?;
    let mut index = BTreeMap::new();
    for asset in INDEXES {
        let got = index_closes(asset, date(2018, 9, 1), cfg.train_until, root)?;
        raw_sha256.insert(asset.to_owned(), got.raw_sha256);
        let closes = bounded(got.closes, cfg.train_until)?;
        let (full, pre) = index_rows(&closes, &daily, market(asset), cfg.x_from)?;
        index.insert(asset.to_owned(), train_index(&full, &pre)?);
    }
    let out = Models {
        trained_until: cfg.train_until,
        contracts: names,
        raw_sha256,
        commodity,
        index,
    };
    fs::write(
        root.join(MODELS),
        serde_json::to_string_pretty(&serde_json::to_value(&out)?)? + "\n",
    )?;
    Ok(out)
}

/// Son iki haftası boş gelen yanıt eğitimde kullanılmaz.
fn bounded(mut closes: Closes, until: Date) -> Result<Closes> {
    closes.retain(|d, _| *d <= until);
    let last = *closes.keys().next_back().context("kapanış yok")?;
    ensure!((until - last).get_days() <= 14, "son kapanış eski: {last}");
    Ok(closes)
}

// --- Kayıt ----------------------------------------------------------------

pub fn register(ledger: &Ledger) -> Result<String> {
    let root = &ledger.root;
    let cfg = config(root)?;
    let slots = calendar(root)?;
    ensure!(
        slots == build_calendar(root, &cfg)?,
        "takvim dosyası kurallarla uyuşmuyor"
    );
    ensure!(
        slots.len() == cfg.weeks as usize * 17,
        "hedef sayısı yanlış"
    );
    let first = slots.first().context("boş takvim")?.deadline;
    ensure!(Timestamp::now() < first, "ilk son an geçti: {first}");
    ledger.append("registration", registration(ledger, &cfg, &slots)?)
}

/// Verilen takvimin kayıt içeriği.
pub fn registration(ledger: &Ledger, cfg: &Config, slots: &[Slot]) -> Result<Value> {
    let root = &ledger.root;
    let table = contracts::load(root)?;
    for s in slots.iter().filter(|s| !is_index(&s.asset)) {
        contracts::select(&table, &s.asset, s.friday())
            .with_context(|| format!("{}: kontrat yok", s.id()))?;
    }
    let trained = models(root)?;
    ensure!(
        trained.trained_until < slots[0].monday,
        "model hedef döneme taşmış"
    );
    let panel: Value = load(&root.join("configs/llm-panel.json"))?;
    let mut llm = Map::new();
    for slot in &cfg.llm_slots {
        llm.insert(slot.clone(), str_of(&panel["slots"][slot], "model")?.into());
    }
    let targets = slots
        .iter()
        .map(|s| {
            Ok(json!({
                "forecast_id": s.id(),
                "asset": s.asset,
                "base_session": s.base_session,
                "end_session": s.end_session,
                "deadline": s.deadline,
                "settle_due": settle::due(s.end_session)?,
                "official": official(&s.asset),
            }))
        })
        .collect::<Result<Vec<_>>>()?;
    let matrix: Vec<Value> = slots
        .iter()
        .flat_map(|s| {
            forecasters(cfg, &s.asset)
                .into_iter()
                .map(|who| json!([s.id(), who]))
        })
        .collect();
    let files = REGISTERED
        .iter()
        .map(|p| Ok(json!({"path": p, "sha256": sha256_hex(&fs::read(root.join(p)).context(*p)?)})))
        .collect::<Result<Vec<_>>>()?;
    Ok(json!({
        "series": cfg.series,
        "public_key_pem": public_pem(ledger.signing_key()?.verifying_key())?,
        "targets": targets,
        "matrix": matrix,
        "models": llm,
        "files": files,
        "rules": {
            "outcome": "end_close > base_close",
            "brier": "(p - y)^2",
            "bet": "p >= p0: up, else not_up; win up (1-p0)/p0, win not_up p0/(1-p0), loss -1, missed -1",
            "timely": "min(TSA genTime) < deadline and Rekor integratedTime < deadline",
        },
    }))
}

// --- Haftalık veri --------------------------------------------------------

/// Bir varlığın o hafta için kilitlenen fiyat girdisi.
#[derive(Serialize, Deserialize, Clone)]
pub struct Input {
    pub asset: String,
    pub contract: Option<String>,
    pub base_session: Date,
    pub closes: Vec<(Date, f64)>,
    pub raw_sha256: String,
}

#[derive(Deserialize)]
struct Closure {
    calendar: String,
    date: Date,
}

/// Kayıttan sonra duyurulan olağanüstü kapanışlar (kaynak sütunuyla birlikte tutulur).
fn extra_closures(root: &Path, asset: &str) -> Result<Vec<Date>> {
    let path = root.join(EXTRA_CLOSURES);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let rows: Vec<Closure> = csv::Reader::from_path(path)?
        .deserialize()
        .collect::<Result<_, _>>()?;
    let mine = contracts::calendar_of(asset);
    Ok(rows
        .into_iter()
        .filter(|r| r.calendar == mine)
        .map(|r| r.date)
        .collect())
}

/// Planlı seans olağanüstü kapandıysa o haftanın önceki seansı; hiç yoksa `None`.
pub(crate) fn actual_session(root: &Path, asset: &str, scheduled: Date) -> Result<Option<Date>> {
    let mut closed = contracts::holidays(root, contracts::calendar_of(asset))?;
    let extra = extra_closures(root, asset)?;
    if !extra.contains(&scheduled) {
        return Ok(Some(scheduled));
    }
    closed.extend(extra);
    Ok(last_session(monday_of(scheduled), &closed))
}

/// Baz haftasında hiç seans kalmadıysa daha önceki haftanın son seansı.
pub(crate) fn base_of(root: &Path, asset: &str, scheduled: Date) -> Result<Date> {
    let mut day = scheduled;
    for _ in 0..4 {
        if let Some(found) = actual_session(root, asset, day)? {
            return Ok(found);
        }
        let monday = monday_of(day).checked_sub(7.days())?;
        let closed = contracts::holidays(root, contracts::calendar_of(asset))?;
        day = last_session(monday, &closed).unwrap_or(monday);
    }
    bail!("{asset}: {scheduled} öncesinde seans yok")
}

fn week_dir(root: &Path, week: &str) -> PathBuf {
    root.join("private/weeks").join(week)
}

/// Girdiyi indirir ve kilitler; sonraki çalışmalar aynı girdiyi kullanır.
fn input(root: &Path, slot: &Slot, table: &[Contract], now: Timestamp) -> Result<Input> {
    let path = week_dir(root, &slot.week).join(format!("{}.json", slot.asset));
    if path.exists() {
        return load(&path);
    }
    let base = base_of(root, &slot.asset, slot.base_session)?;
    ensure!(
        prices::finalized(base, &slot.asset, now)?,
        "baz kapanışı kesinleşmedi"
    );
    let from = base.checked_sub(150.days())?;
    let found = if is_index(&slot.asset) {
        let got = index_closes(&slot.asset, from, base, root)?;
        checked(got, base).map(|(c, sha)| (None, c, sha))?
    } else {
        // Yalnız Yahoo'da hiç olmayan kontratta sonraki vadeye geçilir; geçici hata
        // sonraki çalışmaya kalır.
        let mut last = anyhow::anyhow!("kontrat yok");
        let mut found = None;
        for c in candidates(table, &slot.asset, slot.friday()) {
            match prices::yahoo_daily(&c.yahoo, from, base, &root.join("private/raw")) {
                Ok(got) => {
                    let (closes, sha) = checked(got, base).context(c.contract.clone())?;
                    found = Some((Some(c.contract.clone()), closes, sha));
                    break;
                }
                Err(e) if prices::not_found(&e) => last = e.context(c.contract.clone()),
                Err(e) => return Err(e.context(c.contract.clone())),
            }
        }
        found.ok_or(last)?
    };
    let out = Input {
        asset: slot.asset.clone(),
        contract: found.0,
        base_session: base,
        closes: found.1,
        raw_sha256: found.2,
    };
    save(&path, &out)?;
    Ok(out)
}

fn candidates<'a>(table: &'a [Contract], code: &str, friday: Date) -> Vec<&'a Contract> {
    let first = contracts::select(table, code, friday);
    let next = first.and_then(|f| {
        table
            .iter()
            .filter(|c| c.code == code && c.deadline() > f.deadline())
            .min_by_key(|c| c.deadline())
    });
    first.into_iter().chain(next).collect()
}

/// Son 61 kapanış; baz seansı eksikse veya özellikler tanımsızsa hata.
fn checked(got: Fetched, base: Date) -> Result<(Vec<(Date, f64)>, String)> {
    ensure!(got.closes.contains_key(&base), "{base} kapanışı yok");
    let all: Vec<_> = got.closes.range(..=base).map(|(d, c)| (*d, *c)).collect();
    let from = all
        .len()
        .checked_sub(features::CLOSES)
        .context("61 kapanıştan az veri")?;
    let last = all[from..].to_vec();
    let values: Vec<f64> = last.iter().map(|c| c.1).collect();
    ensure!(
        features::price(&values).is_some(),
        "fiyat ≤0 veya oynaklık sıfır"
    );
    Ok((last, got.raw_sha256))
}

fn named(names: &[&str], values: &[f64]) -> Map<String, Value> {
    names
        .iter()
        .zip(values)
        .map(|(n, v)| ((*n).to_owned(), json!(v)))
        .collect()
}

fn price_features(input: &Input) -> Result<Map<String, Value>> {
    let values: Vec<f64> = input.closes.iter().map(|c| c.1).collect();
    let x = features::price(&values).context("özellik hesaplanamadı")?;
    Ok(if is_index(&input.asset) {
        named(&features::INDEX_PRICE, &x)
    } else {
        named(&features::COMMODITY, &features::commodity(x))
    })
}

fn vector(names: &[String], features: &Value) -> Result<Vec<f64>> {
    let get = |n: &String| {
        features[n]
            .as_f64()
            .with_context(|| format!("özellik yok: {n}"))
    };
    names.iter().map(get).collect()
}

/// Yayımlanan özelliklerden olasılık; tahmin ve denetim aynı yolu kullanır.
fn own_p(models: &Models, asset: &str, who: &str, features: &Value) -> Result<f64> {
    let index = models.index.get(asset);
    let model = match (who, index) {
        ("base", Some(m)) => return Ok(m.p0),
        ("base", None) => return Ok(0.5),
        ("price", Some(m)) => &m.price,
        ("price", None) => &models.commodity,
        ("price_x", Some(m)) => &m.price_x,
        ("price_x_pre", Some(m)) => &m.price_x_pre,
        _ => bail!("{asset}: bilinmeyen tahminci {who}"),
    };
    model.p_up(&vector(&model.features, features)?)
}

pub(crate) fn p0_of(models: &Models, asset: &str) -> f64 {
    models.index.get(asset).map_or(0.5, |m| m.p0)
}

/// AI çağrısı: komut, istem ve süre sınırı → ham çıktı.
pub type LlmRunner<'a> = llm_panel::Runner<'a>;

pub struct Sources<'a> {
    pub x: Option<&'a xcounts::XClient>,
    pub llm: Option<&'a LlmRunner<'a>>,
}

/// O pazarın açık hücrelerini yayımlar. Hazır olan beklemez; hata alan parça
/// sonraki çalışmaya kalır ve dönen listede açıklanır.
pub fn forecast(ledger: &Ledger, src: &Sources, now: Timestamp) -> Result<Vec<String>> {
    ledger.resume()?;
    let root = &ledger.root;
    let cfg = config(root)?;
    let today = now.in_tz("UTC")?.date();
    let slots: Vec<Slot> = calendar(root)?
        .into_iter()
        .filter(|s| s.monday.yesterday().is_ok_and(|d| d == today))
        .collect();
    let Some(first) = slots.first() else {
        return Ok(Vec::new());
    };
    if now >= first.deadline.checked_sub(2.minutes())? {
        return Ok(vec![
            "son ana 2 dakikadan az kaldı; tahmin üretilmedi".into(),
        ]);
    }
    let mut problems = Vec::new();
    let table = contracts::load(root)?;
    let trained = models(root)?;
    let state = ledger.state()?;
    ensure!(
        state.series.contains(&cfg.series),
        "haftalık seri kayıtlı değil"
    );
    let open = |state: &State, id: &str, who: &str| {
        !state.cells.contains_key(&(id.to_owned(), who.to_owned()))
    };

    let mut inputs = Vec::new();
    for slot in &slots {
        match input(root, slot, &table, now) {
            Ok(i) => inputs.push((slot, i)),
            Err(e) => problems.push(format!("{}: {e:#}", slot.id())),
        }
    }
    let x_open = slots
        .iter()
        .any(|s| is_index(&s.asset) && open(&state, &s.id(), "price_x"));
    let x = if x_open {
        week_x(root, first, src.x)
            .map_err(|e| problems.push(format!("X: {e:#}")))
            .ok()
    } else {
        None
    };

    let mut items = Vec::new();
    for (slot, input) in &inputs {
        let id = slot.id();
        let mut features = price_features(input)?;
        let mut who: Vec<&str> = vec!["base", "price"];
        let mut extra = Map::new();
        if let (true, Some((daily, sha))) = (is_index(&slot.asset), &x) {
            match x_features(slot, input, daily) {
                Ok((full, pre)) => {
                    features.extend(full);
                    let p = own_p(&trained, &slot.asset, "price_x_pre", &pre)?;
                    extra.insert(
                        "sensitivity".into(),
                        json!({"price_x_pre": p, "features": pre}),
                    );
                    extra.insert("x_sha256".into(), json!(sha));
                    who.push("price_x");
                }
                Err(e) => problems.push(format!("{id} X: {e:#}")),
            }
        }
        who.retain(|w| open(&state, &id, w));
        if who.is_empty() {
            continue;
        }
        if !who.contains(&"price_x") {
            extra.clear();
        }
        let features = Value::from(features);
        let mut p_up = Map::new();
        for w in who {
            p_up.insert(
                w.to_owned(),
                json!(own_p(&trained, &slot.asset, w, &features)?),
            );
        }
        let mut item = item(slot, input, &trained, p_up)?;
        item.insert("features".into(), features);
        item.extend(extra);
        items.push(Value::from(item));
    }
    if !items.is_empty() {
        let payload =
            json!({"series": cfg.series, "week": first.week, "data_cutoff": today, "items": items});
        eprintln!("yayımlandı: {}", ledger.append("forecast", payload)?);
    }

    if let Some(run) = src.llm {
        // Eksik varlık varsa ortak istem son çalışmaya kadar kilitlenmez.
        let last_run = now >= first.deadline.checked_sub(3.hours())?;
        if inputs.len() == slots.len() || last_run {
            for slot_name in &cfg.llm_slots {
                // Son andan sonra bitecek bir çağrı denemeyi boşa harcar.
                if Timestamp::now() >= first.deadline.checked_sub(2.minutes())? {
                    problems.push(format!("{slot_name}: son ana 2 dakikadan az kaldı"));
                    continue;
                }
                let retry = last_run.then_some(llm_panel::RETRY_PAUSE);
                if let Err(e) = llm(ledger, &cfg, slot_name, &inputs, &trained, run, retry) {
                    problems.push(format!("{slot_name}: {e:#}"));
                }
            }
        }
    }
    snapshots(root, &slots, &table, now)?;
    Ok(problems)
}

fn item(
    slot: &Slot,
    input: &Input,
    models: &Models,
    p_up: Map<String, Value>,
) -> Result<Map<String, Value>> {
    let p0 = p0_of(models, &slot.asset);
    let (day, close) = input.closes.last().context("boş girdi")?;
    let mut out = Map::new();
    if let Some(p) = p_up.get(official(&slot.asset)).and_then(Value::as_f64) {
        let side = if stats::bet_up(p, p0) { "up" } else { "not_up" };
        out.insert("bet".into(), json!(side));
    }
    out.extend([
        ("forecast_id".to_owned(), json!(slot.id())),
        ("asset".to_owned(), json!(slot.asset)),
        ("contract".to_owned(), json!(input.contract)),
        ("base".to_owned(), json!({"date": day, "close": close})),
        ("raw_sha256".to_owned(), json!(input.raw_sha256)),
        ("p0".to_owned(), json!(p0)),
        ("p_up".to_owned(), Value::from(p_up)),
    ]);
    Ok(out)
}

/// Tam haftanın X özellikleri ve yalnız baz seansından önceki günleri kullanan sürüm.
fn x_features(slot: &Slot, input: &Input, daily: &Daily) -> Result<(Map<String, Value>, Value)> {
    let saturday = slot.monday.checked_sub(9.days())?;
    let window = |days: i64| -> Result<Map<String, Value>> {
        let x = features::x(daily, market(&slot.asset), saturday, days, slot.monday)?;
        Ok(named(&features::INDEX_X[4..], &x))
    };
    let mut pre = price_features(input)?;
    pre.extend(window(i64::from(
        (input.base_session - saturday).get_days(),
    ))?);
    Ok((window(7)?, pre.into()))
}

/// Haftanın X sayımları; ham sayılar tuzla birlikte özel kalır, özeti yayımlanır.
/// Özellikler 27 kesintisiz hafta ister: kaçırılmış haftalar da burada tamamlanır.
fn week_x(root: &Path, slot: &Slot, client: Option<&xcounts::XClient>) -> Result<(Daily, String)> {
    let saturday = slot.monday.checked_sub(9.days())?;
    let client = client.context("X erişimi yapılandırılmadı")?;
    let known = xcounts::daily(root)?;
    for back in (0..=features::HISTORY_WEEKS).rev() {
        let start = saturday.checked_sub((back * 7).days())?;
        let end = start.checked_add(7.days())?;
        if known.is_empty() || known.values().any(|d| d.range(start..end).count() < 7) {
            client.week(start)?;
        }
    }
    let daily = xcounts::daily(root)?;
    let path = week_dir(root, &slot.week).join("x.json");
    if !path.exists() {
        let mut counts = Map::new();
        for m in [Market::US, Market::TR] {
            for k in [Kind::Total, Kind::Bull, Kind::Bear] {
                let days = daily.get(&(m, k)).context("X sayımı yok")?;
                let friday = slot.monday.checked_sub(3.days())?;
                let week: Vec<_> = days.range(saturday..=friday).collect();
                counts.insert(format!("{m:?}-{k:?}"), json!(week));
            }
        }
        let salt: [u8; 32] = rand::random();
        save(&path, &json!({"salt": hex::encode(salt), "counts": counts}))?;
    }
    Ok((daily, sha256_hex(&fs::read(path)?)))
}

fn llm(
    ledger: &Ledger,
    cfg: &Config,
    who: &str,
    inputs: &[(&Slot, Input)],
    models: &Models,
    run: &LlmRunner<'_>,
    retry: Option<Duration>,
) -> Result<()> {
    let root = &ledger.root;
    let state = ledger.state()?;
    let week = &inputs.first().context("girdi yok")?.0.week;
    let ids_path = week_dir(root, week).join("llm-ids.json");
    let ids: Vec<String> = if ids_path.exists() {
        load(&ids_path)?
    } else {
        let ids: Vec<String> = inputs.iter().map(|(s, _)| s.id()).collect();
        save(&ids_path, &ids)?;
        ids
    };
    if ids
        .iter()
        .all(|id| state.cells.contains_key(&(id.clone(), who.to_owned())))
    {
        return Ok(());
    }
    let mine: Vec<_> = inputs
        .iter()
        .filter(|(s, _)| ids.contains(&s.id()))
        .collect();
    let assets: Vec<AssetInput> = mine
        .iter()
        .map(|(s, i)| AssetInput {
            id: s.id(),
            name: match &i.contract {
                Some(c) => format!("{} ({c})", cfg.names[&s.asset]),
                None => cfg.names[&s.asset].clone(),
            },
            base_date: i.base_session,
            end_date: s.end_session,
            p0: p0_of(models, &s.asset),
            closes: i.closes.clone(),
        })
        .collect();
    let prompt = llm_panel::lock_prompt(root, week, &llm_panel::prompt(week, &assets))?;
    let question = llm_panel::Question {
        week,
        slot: who,
        successor: state.successor(who, &ids[0]),
        prompt: &prompt,
        ids: &ids,
        retry,
    };
    let answer = llm_panel::ask(root, &question, run)?;
    let answer = answer.context("üç denemede geçerli yanıt alınamadı")?;
    let registered = state.model_for(who, &ids[0]).context("kayıtlı model yok")?;
    ensure!(
        answer.model == registered,
        "model {} yerine {}",
        registered,
        answer.model
    );
    let items = mine
        .iter()
        .map(|(s, i)| {
            let p = answer.p.get(&s.id()).context("yanıtta kimlik eksik")?;
            let mut out = item(s, i, models, Map::from_iter([(who.to_owned(), json!(p))]))?;
            out.insert("models".into(), json!({who: answer.model}));
            Ok(Value::from(out))
        })
        .collect::<Result<Vec<_>>>()?;
    let payload = json!({
        "series": cfg.series,
        "week": week,
        "prompt_sha256": sha256_hex(prompt.as_bytes()),
        "attempts_sha256": answer.attempts,
        "items": items,
    });
    eprintln!("yayımlandı: {}", ledger.append("forecast", payload)?);
    Ok(())
}

// --- Sonuç ----------------------------------------------------------------

#[derive(Serialize, Deserialize)]
struct Snapshot {
    price: f64,
    raw_sha256: String,
}

fn snapshot_path(root: &Path, contract: &str, session: Date) -> PathBuf {
    root.join("private/cnbc")
        .join(format!("{contract}-{session}.json"))
}

/// CNBC geçmiş vermediği için hem biten hem başlayan haftanın kontratı saklanır.
fn snapshot(root: &Path, c: &Contract, session: Date) -> Result<Option<Snapshot>> {
    let path = snapshot_path(root, &c.contract, session);
    if path.exists() {
        return load(&path).map(Some);
    }
    let (price, raw_sha256) = prices::cnbc_close(&c.cnbc, session, &root.join("private/raw"))?;
    let Some(price) = price else { return Ok(None) };
    let snap = Snapshot { price, raw_sha256 };
    save(&path, &snap)?;
    Ok(Some(snap))
}

/// CNBC yalnız denetimdir: alınamazsa sonuç `single_source` olur, iş başarısız sayılmaz.
fn snapshots(root: &Path, slots: &[Slot], table: &[Contract], now: Timestamp) -> Result<()> {
    for slot in slots.iter().filter(|s| !is_index(&s.asset)) {
        let base = base_of(root, &slot.asset, slot.base_session)?;
        if !prices::finalized(base, &slot.asset, now)? {
            continue;
        }
        let path = week_dir(root, &slot.week).join(format!("{}.json", slot.asset));
        let locked: Option<Input> = if path.exists() {
            Some(load(&path)?)
        } else {
            None
        };
        let name = locked.and_then(|i| i.contract);
        let chosen = candidates(table, &slot.asset, slot.friday())
            .into_iter()
            .find(|c| name.as_ref().is_none_or(|n| *n == c.contract));
        if let Some(Err(e)) = chosen.map(|c| snapshot(root, c, base)) {
            eprintln!("UYARI {} cnbc: {e:#}", slot.id());
        }
    }
    Ok(())
}

fn ends_at(closes: &Closes, base: Date, end: Date) -> Option<Ends> {
    Some(Ends {
        base: (base, *closes.get(&base)?),
        end: (end, *closes.get(&end)?),
    })
}

/// Elle girilen resmî uzlaşma fiyatları; belgenin özeti sonuç kaydına girer.
#[derive(Serialize, Deserialize)]
struct Official {
    base: f64,
    end: f64,
    document_sha256: String,
}

fn official_path(root: &Path, id: &str) -> PathBuf {
    root.join("private/official").join(format!("{id}.json"))
}

pub fn enter_official(
    ledger: &Ledger,
    id: &str,
    base: f64,
    end: f64,
    document: &Path,
) -> Result<()> {
    let state = ledger.state()?;
    ensure!(state.targets.contains_key(id), "kayıtsız hedef: {id}");
    ensure!(
        !state.settled.contains_key(id),
        "sonuç zaten defterde; `correction` gerekir"
    );
    let document_sha256 = sha256_hex(&fs::read(document)?);
    save(
        &official_path(&ledger.root, id),
        &Official {
            base,
            end,
            document_sha256,
        },
    )
}

/// Bitişi kesinleşmiş bütün hedefleri sonuçlandırır; bekleyenler listede açıklanır.
pub fn settle_all(ledger: &Ledger, now: Timestamp) -> Result<Vec<String>> {
    ledger.resume()?;
    let root = &ledger.root;
    let state = ledger.state()?;
    let table = contracts::load(root)?;
    let santa = crate::santa::config(root)?;
    let mut problems = Vec::new();
    let mut ready: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for (id, t) in &state.targets {
        if state.settled.contains_key(id)
            || !prices::finalized(t.end_session, &t.asset, now)?
            || (t.series == santa.series && now < santa.settle_after)
        {
            continue;
        }
        let done = settle_one(root, &state, id, &table, now);
        match done.with_context(|| id.clone()) {
            Ok(Some(item)) => ready.entry(t.series.clone()).or_default().push(item),
            Ok(None) => problems.push(format!("{id}: ikinci kaynak bekleniyor")),
            Err(e) => problems.push(format!("{e:#}")),
        }
    }
    for (series, items) in ready {
        let name = ledger.append("settlement", json!({"series": series, "items": items}))?;
        eprintln!("yayımlandı: {name}");
    }
    Ok(problems)
}

fn settle_one(
    root: &Path,
    state: &State,
    id: &str,
    table: &[Contract],
    now: Timestamp,
) -> Result<Option<Value>> {
    let t = &state.targets[id];
    let raw = root.join("private/raw");
    let age = settle::age_days(t.end_session, now);
    let base = base_of(root, &t.asset, t.base_session)?;
    let Some(end) = actual_session(root, &t.asset, t.end_session)? else {
        let void = Outcome {
            status: "void",
            ends: None,
        };
        return settle::item(state, id, locked_contract(state, id), &void, json!({})).map(Some);
    };
    let from = base.checked_sub(10.days())?;
    let mut sources = Map::new();
    let mut note = |name: &str, got: Result<Fetched>| -> Option<Ends> {
        match got {
            Ok(f) => {
                let ends = ends_at(&f.closes, base, end);
                let shown = ends.map(|e| [e.base.1, e.end.1]);
                sources.insert(
                    name.into(),
                    json!({"raw_sha256": f.raw_sha256, "closes": shown}),
                );
                ends
            }
            Err(e) => {
                eprintln!("UYARI {id} {name}: {e:#}");
                None
            }
        }
    };
    if is_index(&t.asset) {
        let us = t.asset == "SP500";
        let (a, b) = if us {
            (
                note("yahoo", prices::yahoo_daily("^GSPC", from, end, &raw)),
                note("fred", prices::fred_sp500(from, &raw)),
            )
        } else {
            (
                note("isyatirim", prices::is_yatirim_xu100(from, end, &raw)),
                note("yahoo", prices::yahoo_daily("XU100.IS", from, end, &raw)),
            )
        };
        let Some(outcome) = settle::index_outcome(a, b, us, age) else {
            return Ok(None);
        };
        return settle::item(state, id, None, &outcome, sources.into()).map(Some);
    }
    let friday = monday_of(t.end_session).checked_add(4.days())?;
    let locked = locked_contract(state, id);
    let contract = match locked {
        Some(name) => table.iter().find(|c| c.contract == name),
        None => contracts::select(table, &t.asset, friday),
    };
    let contract = contract.context("kontrat bulunamadı")?;
    let yahoo = note(
        "yahoo",
        prices::yahoo_daily(&contract.yahoo, from, end, &raw),
    );
    let mut cnbc = |session: Date| -> Option<f64> {
        let snap = snapshot(root, contract, session).ok().flatten()?;
        sources.insert(
            format!("cnbc-{session}"),
            json!({"raw_sha256": snap.raw_sha256, "price": snap.price}),
        );
        Some(snap.price)
    };
    let pair = (cnbc(base), cnbc(end));
    let path = official_path(root, id);
    let mut manual = None;
    if path.exists() {
        let o: Official = load(&path)?;
        sources.insert(
            "official".into(),
            json!({"document_sha256": o.document_sha256, "closes": [o.base, o.end]}),
        );
        manual = Some(Ends {
            base: (base, o.base),
            end: (end, o.end),
        });
    }
    let outcome = settle::commodity_outcome(yahoo, pair, manual, age)?;
    settle::item(
        state,
        id,
        Some(&contract.contract),
        &outcome,
        sources.into(),
    )
    .map(Some)
}

/// Defterdeki sonucu resmî belgeyle düzeltir; eski kayıt görünür kalır.
pub fn correct(
    ledger: &Ledger,
    id: &str,
    base: f64,
    end: f64,
    document: &Path,
    reason: &str,
) -> Result<String> {
    ledger.resume()?;
    let state = ledger.state()?;
    let old = state
        .settled
        .get(id)
        .with_context(|| format!("{id}: sonuç yok"))?;
    let t = &state.targets[id];
    let root = &ledger.root;
    let end_day =
        actual_session(root, &t.asset, t.end_session)?.context("hedef haftada seans yok")?;
    let ends = Ends {
        base: (base_of(root, &t.asset, t.base_session)?, base),
        end: (end_day, end),
    };
    let sha = sha256_hex(&fs::read(document)?);
    let outcome = Outcome {
        status: "official",
        ends: Some(ends),
    };
    let sources = json!({"official": {"document_sha256": sha, "closes": [base, end]}});
    let item = settle::item(&state, id, old.item["contract"].as_str(), &outcome, sources)?;
    ledger.append(
        "correction",
        json!({"corrects_seq": old.seq, "reason": reason, "source_sha256": sha, "items": [item]}),
    )
}

fn locked_contract<'a>(state: &'a State, id: &str) -> Option<&'a str> {
    state.items.get(id)?["contract"].as_str()
}

/// Sonucun ait olması gereken kontrat: tahminle kilitlenen, tahmin yoksa kuralın seçtiği.
pub(crate) fn settlement_contract(root: &Path, state: &State, id: &str) -> Result<Option<String>> {
    let t = &state.targets[id];
    if is_index(&t.asset) {
        return Ok(None);
    }
    if let Some(name) = locked_contract(state, id) {
        return Ok(Some(name.to_owned()));
    }
    let friday = monday_of(t.end_session).checked_add(4.days())?;
    let table = contracts::load(root)?;
    let chosen = contracts::select(&table, &t.asset, friday).context("kontrat bulunamadı")?;
    Ok(Some(chosen.contract.clone()))
}

/// Son anı geçmiş bütün boş hücrelere `missed` yazar.
pub fn close(ledger: &Ledger, now: Timestamp) -> Result<Option<String>> {
    ledger.resume()?;
    let state = ledger.state()?;
    let mut cells = Vec::new();
    let mut reasons = Map::new();
    for cell in &state.matrix {
        if now >= state.targets[&cell.0].deadline && !state.cells.contains_key(cell) {
            cells.push(json!([cell.0, cell.1]));
            reasons.insert(
                format!("{}/{}", cell.0, cell.1),
                json!(reason(&ledger.root, cell)),
            );
        }
    }
    if cells.is_empty() {
        return Ok(None);
    }
    ledger
        .append("missed", json!({"cells": cells, "reasons": reasons}))
        .map(Some)
}

fn reason(root: &Path, (id, who): &(String, String)) -> &'static str {
    let Some((week, asset)) = id.strip_prefix("weekly-").and_then(|r| r.rsplit_once('-')) else {
        return "not_run";
    };
    let dir = week_dir(root, week);
    if !dir.exists() {
        "not_run"
    } else if !dir.join(format!("{asset}.json")).exists() {
        "price_data"
    } else if who == "price_x" {
        "x_data"
    } else if who.starts_with("llm_") {
        "ai_no_valid_answer"
    } else {
        "not_published"
    }
}

// --- Denetim --------------------------------------------------------------

/// Haftalık tahminleri yayımlanan özelliklerden ve kayıtlı katsayılardan yeniden hesaplar.
pub fn audit(root: &Path, state: &State, ev: &Event) -> Result<()> {
    if ev.kind != "forecast" || ev.payload()["series"] != "weekly-2027" {
        return Ok(());
    }
    let models = models(root)?;
    let table = contracts::load(root)?;
    for item in list_of(ev.payload(), "items")? {
        let id = str_of(item, "forecast_id")?;
        let target = state.targets.get(id).context("kayıtsız hedef")?;
        let asset = target.asset.as_str();
        ensure!(item["asset"] == asset, "{id}: varlık farklı");
        let base: Date = str_of(&item["base"], "date")?.parse()?;
        ensure!(
            base <= target.base_session,
            "{id}: baz tarihi hedef haftaya taşıyor"
        );
        if !is_index(asset) {
            let friday = monday_of(target.end_session).checked_add(4.days())?;
            let allowed = candidates(&table, asset, friday);
            ensure!(
                allowed
                    .iter()
                    .any(|c| item["contract"] == c.contract.as_str()),
                "{id}: kontrat kurala uymuyor"
            );
        }
        let close_to = |value: &Value, p: f64| value.as_f64().is_some_and(|v| (v - p).abs() < 1e-9);
        ensure!(
            close_to(&item["p0"], p0_of(&models, asset)),
            "{id}: `p0` farklı"
        );
        for (who, p) in item["p_up"].as_object().context("`p_up` yok")? {
            if who.starts_with("llm_") {
                let ok = p.as_f64().is_some_and(|p| (0.01..=0.99).contains(&p));
                ensure!(ok, "{id}/{who}: olasılık 0,01–0,99 dışında");
            } else {
                let again = own_p(&models, asset, who, &item["features"])?;
                ensure!(
                    close_to(p, again),
                    "{id}/{who}: özelliklerden yeniden üretilemedi"
                );
            }
            if who == official(asset) {
                let up = stats::bet_up(p.as_f64().unwrap_or_default(), p0_of(&models, asset));
                ensure!(
                    item["bet"] == if up { "up" } else { "not_up" },
                    "{id}: bahis yönü farklı"
                );
            }
        }
        ensure!(
            item["p_up"].get("price_x").is_none() || item.get("sensitivity").is_some(),
            "{id}: `price_x_pre` duyarlılık tahmini yok"
        );
        if let Some(s) = item.get("sensitivity") {
            let again = own_p(&models, asset, "price_x_pre", &s["features"])?;
            ensure!(
                close_to(&s["price_x_pre"], again),
                "{id}: duyarlılık tahmini üretilemedi"
            );
        }
    }
    Ok(())
}

/// Yayımlanan özellikleri özel girdi dosyasından yeniden üretir.
pub fn audit_input(root: &Path, week: &str, item: &Value) -> Result<()> {
    let asset = str_of(item, "asset")?;
    let input: Input = load(&week_dir(root, week).join(format!("{asset}.json")))?;
    let (day, close) = input.closes.last().context("boş girdi")?;
    ensure!(
        item["base"] == json!({"date": day, "close": close})
            && item["raw_sha256"] == input.raw_sha256.as_str(),
        "baz fiyatı veya ham özet girdiden farklı"
    );
    let raw = root.join("private/raw");
    let body = fs::read(raw.join(format!("{}.json", input.raw_sha256)))?;
    let source = if asset == "BIST100" {
        prices::parse_is_yatirim(&body)?
    } else {
        prices::parse_yahoo(&body)?
    };
    ensure!(
        input.closes.iter().all(|(d, c)| source.get(d) == Some(c)),
        "girdi kapanışları ham yanıttan farklı"
    );
    let Some(published) = item["features"].as_object() else {
        return Ok(());
    };
    let mut again = price_features(&input)?;
    if published.contains_key("att") {
        let slot = calendar(root)?
            .into_iter()
            .find(|s| s.week == week && s.asset == asset)
            .context("takvimde olmayan hedef")?;
        let saturday = slot.monday.checked_sub(9.days())?;
        let x = features::x(
            &xcounts::daily(root)?,
            market(asset),
            saturday,
            7,
            slot.monday,
        )?;
        again.extend(named(&features::INDEX_X[4..], &x));
    }
    ensure!(
        settle::same(&item["features"], &Value::from(again)),
        "özellikler ham veriden yeniden üretilemedi"
    );
    Ok(())
}

/// Son anı bugün olan haftanın boş hücreleri: `kimlik / tahminci`.
pub fn empty_today(state: &State, now: Timestamp) -> Vec<String> {
    let utc = |t: Timestamp| t.to_zoned_datetime(TimeZone::UTC).date();
    let today = utc(now);
    let due = |id: &str| utc(state.targets[id].deadline) == today;
    state
        .matrix
        .iter()
        .filter(|c| due(&c.0) && !state.cells.contains_key(*c))
        .map(|(id, who)| format!("{id} / {who}"))
        .collect()
}

/// Bitişinden üç günden fazla geçtiği hâlde sonucu yazılmamış hedefler.
pub fn overdue(state: &State, now: Timestamp) -> Vec<String> {
    let late = state.targets.iter().filter(|(id, t)| {
        !state.settled.contains_key(*id) && settle::age_days(t.end_session, now) > 3
    });
    late.map(|(id, _)| id.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    #[test]
    fn calendar_has_884_targets_and_4524_cells() {
        let cfg = config(&root()).unwrap();
        let slots = build_calendar(&root(), &cfg).unwrap();
        assert_eq!(slots.len(), 884);
        let cells: usize = slots
            .iter()
            .map(|s| forecasters(&cfg, &s.asset).len())
            .sum();
        assert_eq!(cells, 4524);
        let weeks: Vec<&str> = slots.iter().step_by(17).map(|s| s.week.as_str()).collect();
        let expected: Vec<String> = std::iter::once("2026-W53".to_owned())
            .chain((1..=51).map(|w| format!("2027-W{w:02}")))
            .collect();
        assert_eq!(weeks, expected);
        let find = |week: &str, asset: &str| {
            let s = slots
                .iter()
                .find(|s| s.week == week && s.asset == asset)
                .unwrap();
            (s.base_session, s.end_session)
        };
        // 1 Ocak ve 26 Mart 2027 cuma tatilleri.
        assert_eq!(
            find("2026-W53", "SP500"),
            (date(2026, 12, 24), date(2026, 12, 31))
        );
        assert_eq!(
            find("2027-W01", "SP500"),
            (date(2026, 12, 31), date(2027, 1, 8))
        );
        assert_eq!(
            find("2027-W12", "SP500"),
            (date(2027, 3, 19), date(2027, 3, 25))
        );
        assert_eq!(find("2027-W13", "GC").0, date(2027, 3, 25));
        assert_eq!(slots[0].deadline.to_string(), "2026-12-27T21:00:00Z");
        assert_eq!(slots[883].deadline.to_string(), "2027-12-19T21:00:00Z");
    }

    #[test]
    fn target_week_data_does_not_change_features() {
        let mut closes = Closes::new();
        let mut d = date(2026, 6, 1);
        let mut i = 0;
        while d <= date(2026, 12, 25) {
            if !matches!(d.weekday(), Weekday::Saturday | Weekday::Sunday) {
                closes.insert(d, 100.0 + f64::from(i * 37 % 11));
                i += 1;
            }
            d = d.tomorrow().unwrap();
        }
        let a = commodity_rows(std::slice::from_ref(&closes));
        for day in 21..=25 {
            closes.insert(date(2026, 12, day), 500.0);
        }
        let b = commodity_rows(&[closes]);
        assert_eq!(a.last().unwrap().x, b.last().unwrap().x);
        assert!(b.last().unwrap().y);
    }
}
