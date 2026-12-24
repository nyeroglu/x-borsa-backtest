//! Uzman–AI karşılaştırması: örneklem, 48 saat kilidi, kodlama ve betimsel sonuç.
//! Kişi, video ve iddia ayrıntısı yalnız `private/experts/` altındadır; defterde rastgele
//! kimlik, vade ayı, AI olasılığı, isabet ve tuzlu özet bulunur.

mod collect;
mod rules;

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt, fs,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use jiff::{Timestamp, civil::Date};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

pub use collect::{
    Approval, GEMINI_URL, Gemini, Video, YOUTUBE_URL, YouTube, approval, pick_video, title_matches,
};
use collect::{Chosen, Sample, audit_sample, first_week, parse_claims, people, periods, scan};
use rules::{Asset, CODES, Calendar, INSUFFICIENT, Item, Kind, LAST_MATURITY, Row, evaluate};
pub use rules::{Claim, Config, Pair, Proof, comparison};
use rules::{days, dedup, hours, summary, utc_day};

use crate::{
    contracts::{self, Contract},
    features,
    ledger::{Event, Ledger, State, event_dirs, sha256_hex, str_of},
    llm_panel::{self, median, store},
    prices::{self, Closes, Fetched},
    settle::{self, Ends},
    verify,
};

pub const CONFIG: &str = "configs/experts-sample.json";
const DIR: &str = "private/experts";
const GRAMS_PER_OUNCE: f64 = 31.103_476_8;
/// Son ana bu kadar kala eksik fiyat veya model beklenmez.
const URGENT_HOURS: i64 = 6;
/// Fiyat bu kadar gün bulunamazsa iddia puanlanmaz.
const GIVE_UP_DAYS: i32 = 13;
const EXTRACT_ATTEMPTS: usize = 3;
/// Serbest metin kişiyi ele verebilir; gerçek gerekçe özel dosyada durur.
const CORRECTION_REASON: &str = "uzman kodlaması düzeltmesi";

/// Denetim için `private/experts/` ayrıntısı gerekir: hata değil, `DENETLENMEDİ`.
#[derive(Debug)]
pub struct NeedsPrivate;

impl fmt::Display for NeedsPrivate {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("özel ayrıntı dosyası verilmedi")
    }
}

impl std::error::Error for NeedsPrivate {}

pub fn config(root: &Path) -> Result<Config> {
    let cfg: Config = load(&root.join(CONFIG))?;
    ensure!(
        cfg.last_maturity == LAST_MATURITY,
        "{CONFIG}: son vade farklı"
    );
    Ok(cfg)
}

fn load<T: DeserializeOwned>(path: &Path) -> Result<T> {
    let data = fs::read(path).with_context(|| path.display().to_string())?;
    serde_json::from_slice(&data).with_context(|| path.display().to_string())
}

fn save(path: &Path, value: &impl Serialize) -> Result<()> {
    let mut dir = fs::DirBuilder::new();
    let parent = path.parent().context("klasör")?;
    dir.recursive(true).mode(0o700).create(parent)?;
    store(path, &serde_json::to_vec_pretty(value)?)
}

fn random_hex<const N: usize>() -> String {
    hex::encode(rand::random::<[u8; N]>())
}

/// Ayrıntı dosyaları özetleriyle adlandırılır.
fn detail_path(root: &Path, sha256: &str) -> PathBuf {
    root.join(DIR).join(format!("detail/{sha256}.json"))
}

fn save_detail(root: &Path, value: &impl Serialize) -> Result<String> {
    let sha = sha256_hex(&serde_json::to_vec_pretty(value)?);
    save(&detail_path(root, &sha), value)?;
    Ok(sha)
}

fn detail<T: DeserializeOwned>(root: &Path, sha256: &str) -> Result<T> {
    let path = detail_path(root, sha256);
    if !path.exists() {
        return Err(NeedsPrivate.into());
    }
    let bytes = fs::read(&path)?;
    ensure!(
        sha256_hex(&bytes) == sha256,
        "ayrıntı dosyasının özeti farklı"
    );
    Ok(serde_json::from_slice(&bytes)?)
}

// --- Defter kaydı ---

/// Kişiyi ele verebilecek metin içermeyen alan: rastgele kimlik, özet, kişi kodu, ay veya hafta.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String")]
struct Safe(String);

impl TryFrom<String> for Safe {
    type Error = anyhow::Error;

    fn try_from(text: String) -> Result<Self> {
        let hash = matches!(text.len(), 32 | 64) && hex::decode(&text).is_ok();
        let period = text.len() <= 8 && !text.contains(|c: char| !"0123456789-W".contains(c));
        ensure!(
            hash || period || CODES.contains(&&*text) || text == INSUFFICIENT,
            "herkese açık uzman kaydında izinsiz metin"
        );
        Ok(Self(text))
    }
}

/// Özet tablodaki bütün metinler de [`Safe`] olmalıdır.
fn anonymous(value: &Value) -> Result<()> {
    match value {
        Value::String(s) => Safe::try_from(s.clone()).map(|_| ()),
        Value::Array(a) => a.iter().try_for_each(anonymous),
        Value::Object(o) => o.values().try_for_each(anonymous),
        _ => Ok(()),
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SampleEvent {
    period: Safe,
    detail_sha256: Safe,
    people_sha256: Safe,
    ethics: Ethics,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ethics {
    approved_on: Date,
    document_sha256: Safe,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LockEvent {
    lock_id: Safe,
    detail_sha256: Safe,
    items: Vec<LockItem>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LockItem {
    claim_id: Safe,
    maturity_month: Option<Safe>,
    p_up: BTreeMap<String, f64>,
    models: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CodingEvent {
    lock_id: Safe,
    coder: u8,
    detail_sha256: Safe,
    items: Vec<Safe>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CorrectionEvent {
    corrects_seq: u64,
    reason: String,
    source_sha256: Safe,
    items: [(); 0],
    coding: CodingEvent,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SettlementEvent {
    detail_sha256: Safe,
    items: Vec<PublicRow>,
    summary: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PublicRow {
    claim_id: Safe,
    maturity_month: Option<Safe>,
    hit: Option<bool>,
    locked_hit: Option<bool>,
    ai_hit: Option<bool>,
    compared: bool,
    locked_compared: bool,
}

fn event<T: DeserializeOwned>(payload: &Value) -> Result<T> {
    T::deserialize(payload).context("uzman kaydının biçimi geçersiz")
}

struct Doc<T> {
    seq: u64,
    sha256: String,
    claims: T,
}

/// Defterdeki uzman olaylarının birikimi.
#[derive(Default)]
pub struct Book {
    people: Option<Safe>,
    samples: BTreeSet<String>,
    /// Yayın → iddia → AI olasılıkları.
    locks: BTreeMap<String, Doc<BTreeMap<String, Vec<f64>>>>,
    /// (Yayın, kodlayıcı) → iddia kimlikleri.
    codings: BTreeMap<(String, u8), Doc<BTreeSet<String>>>,
    rows: BTreeMap<String, PublicRow>,
    settlement: Option<String>,
    summary: Value,
}

impl Book {
    pub fn apply(&mut self, seq: u64, kind: &str, payload: &Value) -> Result<()> {
        match kind {
            "expert_sample" => {
                let e: SampleEvent = event(payload)?;
                ensure!(
                    *self.people.get_or_insert(e.people_sha256.clone()) == e.people_sha256,
                    "uzman listesi ilk kayıttan sonra değişmiş"
                );
                ensure!(
                    self.samples.insert(e.period.0),
                    "aynı döneme ikinci örneklem"
                );
            }
            "expert_lock" => {
                let e: LockEvent = event(payload)?;
                ensure!(
                    !self.locks.contains_key(&e.lock_id.0),
                    "yayın ikinci kez kilitlenemez"
                );
                let doc = Doc {
                    seq,
                    sha256: e.detail_sha256.0,
                    claims: e
                        .items
                        .into_iter()
                        .map(|i| (i.claim_id.0, i.p_up.into_values().collect()))
                        .collect(),
                };
                self.locks.insert(e.lock_id.0, doc);
            }
            "expert_coding" => self.code(seq, event(payload)?, None)?,
            _ => {
                let e: SettlementEvent = event(payload)?;
                anonymous(&e.summary)?;
                for row in e.items {
                    self.rows.insert(row.claim_id.0.clone(), row);
                }
                (self.settlement, self.summary) = (Some(e.detail_sha256.0), e.summary);
            }
        }
        Ok(())
    }

    /// `corrects`: düzeltilen kodlamanın sırası.
    fn code(&mut self, seq: u64, e: CodingEvent, corrects: Option<u64>) -> Result<()> {
        let key = (e.lock_id.0, e.coder);
        let old = self.codings.get(&key);
        ensure!(
            old.map(|d| d.seq) == corrects,
            "yayın ikinci kez kodlanamaz"
        );
        let claims: BTreeSet<String> = e.items.into_iter().map(|id| id.0).collect();
        if e.coder == 1 {
            let lock = self.locks.get(&key.0);
            ensure!(
                lock.is_none_or(|l| l.claims.keys().all(|c| claims.contains(c))),
                "kilitli iddialardan biri kodlanmamış"
            );
            // Düzeltilen iddiaların sonucu bir sonraki sonuçlandırmada yeniden yazılır.
            let before = old.map(|d| &d.claims);
            self.rows
                .retain(|id, _| !claims.contains(id) && !before.is_some_and(|b| b.contains(id)));
        }
        let doc = Doc {
            seq,
            sha256: e.detail_sha256.0,
            claims,
        };
        self.codings.insert(key, doc);
        Ok(())
    }

    /// Yalnız kodlama düzeltilebilir. Veri kilidinden sonra `Some`: ek hata satırı.
    pub fn correct(
        &mut self,
        seq: u64,
        corrects: u64,
        created: Timestamp,
        payload: &Value,
    ) -> Result<Option<String>> {
        let e: CorrectionEvent = event(payload)?;
        ensure!(
            e.reason == CORRECTION_REASON,
            "uzman düzeltmesinde açıklama yayımlanmaz"
        );
        if created >= settle::due(LAST_MATURITY)? {
            return Ok(Some(format!(
                "uzman kodlaması {corrects}: veri kilidinden sonra düzeltme, olay {seq}"
            )));
        }
        self.code(seq, e.coding, Some(corrects))?;
        Ok(None)
    }

    /// Bütün iddia kimlikleri: kilitli, sonradan bulunan ve geçmiş.
    fn claims(&self) -> BTreeSet<&String> {
        let coded = self.codings.iter().filter(|((_, coder), _)| *coder == 1);
        let locked = self.locks.values().flat_map(|l| l.claims.keys());
        locked.chain(coded.flat_map(|(_, d)| &d.claims)).collect()
    }
}

// --- Özel ayrıntı ---

#[derive(Clone, Serialize, Deserialize)]
struct CodedClaim {
    /// Kodlayıcının sonradan bulduğu iddiada gönderim sırasında üretilir.
    claim_id: Option<String>,
    /// Boşsa kodlayıcı adayı iddia saymamıştır.
    claim: Option<Claim>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Question {
    id: String,
    asset: Asset,
    maturity: Date,
    prices: Priced,
}

#[derive(Serialize, Deserialize)]
struct LockDetail {
    salt: String,
    chosen: Chosen,
    /// Gemini yanıtlarının özetleri; üçü de geçersizse aday listesi boştur.
    extraction: Vec<String>,
    claims: Vec<(String, Claim)>,
    /// Fiyatlar gelene kadar boştur; sonra değişmez.
    questions: Option<Vec<Question>>,
    answers: BTreeMap<String, Answered>,
}

#[derive(Serialize, Deserialize)]
struct Answered {
    model: String,
    p: BTreeMap<String, f64>,
    attempts_sha256: Vec<String>,
}

/// Kodlayıcının doldurduğu dosya; gönderilen hâli ayrıntı olarak saklanır.
#[derive(Serialize, Deserialize)]
struct CodingFile {
    salt: String,
    link: String,
    coder: u8,
    chosen: Chosen,
    claims: Vec<CodedClaim>,
    note: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Priced {
    contract: Option<String>,
    status: String,
    raw_sha256: Vec<String>,
    closes: Closes,
}

/// İddia, varlık ve vade → sonuçta kullanılan fiyatlar. İlk kullanılan fiyat korunur.
type Tables = BTreeMap<String, Priced>;

#[derive(Serialize, Deserialize)]
struct SettlementDetail {
    salt: String,
    tables: Tables,
}

// --- Fiyat ---

/// Sembol ve tarih aralığı → kapanışlar.
pub type Feed<'a> = dyn Fn(&str, Date, Date) -> Result<Fetched> + 'a;

/// Gerçek kaynaklar: `XU100` İş Yatırım, `FRED` S&P 500, kalanı Yahoo sembolü.
pub fn live_feed(root: &Path) -> impl Fn(&str, Date, Date) -> Result<Fetched> + use<> {
    let raw = root.join("private/raw");
    move |symbol, from, to| match symbol {
        "XU100" => prices::is_yatirim_xu100(from, to, &raw),
        "FRED" => prices::fred_sp500(from, &raw),
        _ => prices::yahoo_daily(symbol, from, to, &raw),
    }
}

struct Market<'a> {
    cfg: &'a Config,
    contracts: Vec<Contract>,
    calendars: BTreeMap<Asset, Calendar>,
    legs: BTreeMap<&'static str, Calendar>,
    now: Timestamp,
}

impl<'a> Market<'a> {
    fn new(root: &Path, cfg: &'a Config, now: Timestamp) -> Result<Self> {
        let (mut calendars, mut legs) = (BTreeMap::new(), BTreeMap::new());
        for asset in cfg.names.keys() {
            calendars.insert(*asset, Calendar::new(root, cfg, asset.legs())?);
            for leg in asset.legs() {
                legs.insert(*leg, Calendar::new(root, cfg, &[leg])?);
            }
        }
        Ok(Self {
            cfg,
            contracts: contracts::load(root)?,
            calendars,
            legs,
            now,
        })
    }

    /// Bir bileşenin kesinleşmiş (seans bitiminden 6 saat sonraki) kapanışları.
    fn leg(&self, leg: &str, symbol: &str, from: Date, to: Date, feed: &Feed) -> Result<Priced> {
        let mut got = feed(symbol, from, to).with_context(|| symbol.to_owned())?;
        got.closes.retain(|day, _| {
            let closed = self.legs[leg].window(*day).map(|w| w.1 + hours(6));
            *day >= from && *day <= to && closed.is_ok_and(|at| at <= self.now)
        });
        Ok(Priced {
            contract: None,
            status: "ok".into(),
            raw_sha256: vec![got.raw_sha256],
            closes: got.closes,
        })
    }

    /// Birincil kaynakta en az `need` kapanış. Kontrat, `locked` verilmediyse vadeden en az
    /// 10 gün sonra kapananların en yakınıdır; onda veri yoksa sonraki.
    fn prices(
        &self,
        (asset, maturity): (Asset, Date),
        locked: Option<&String>,
        (from, to): (Date, Date),
        need: usize,
        feed: &Feed,
    ) -> Result<Priced> {
        let legs = asset.legs();
        let symbols: Vec<(Option<&String>, &str)> = match legs[0] {
            "BIST100" => vec![(None, "XU100")],
            "SP500" => vec![(None, "^GSPC")],
            "USDTRY" => vec![(None, "TRY=X")],
            "BTC" => vec![(None, "BTC-USD")],
            code => {
                let first = contracts::select(&self.contracts, code, maturity);
                let mut all: Vec<&Contract> = self
                    .contracts
                    .iter()
                    .filter(|c| {
                        c.code == code && first.is_some_and(|f| c.deadline() >= f.deadline())
                    })
                    .collect();
                all.sort_by_key(|c| c.deadline());
                all.truncate(2);
                // Kodlayıcı varlığı değiştirdiyse kilitli kontrat listede yoktur.
                if let Some(c) = all.iter().find(|c| Some(&c.contract) == locked) {
                    all = vec![*c];
                }
                all.iter().map(|c| (Some(&c.contract), &*c.yahoo)).collect()
            }
        };
        let mut problem = anyhow::anyhow!("uygun kontrat yok");
        for (contract, symbol) in symbols {
            match self.leg(legs[0], symbol, from, to, feed) {
                Ok(mut found) if found.closes.len() >= need => {
                    found.contract = contract.cloned();
                    if legs.len() == 2 {
                        let fx = self.leg(legs[1], "TRY=X", from, to, feed)?;
                        found.raw_sha256.extend(fx.raw_sha256);
                        found.closes.retain(|day, _| fx.closes.contains_key(day));
                        for (day, close) in &mut found.closes {
                            *close *= fx.closes[day] / GRAMS_PER_OUNCE;
                        }
                    }
                    return Ok(found);
                }
                Ok(found) => problem = anyhow::anyhow!("{symbol}: {} kapanış", found.closes.len()),
                Err(e) => problem = e,
            }
        }
        Err(problem)
    }

    /// Sonuç fiyatları; `None`: kaynak bekleniyor. Bulunamayan fiyatta tablo boştur.
    fn settle(
        &self,
        item: &Item,
        asset: Asset,
        maturity: Date,
        feed: &Feed,
    ) -> Result<Option<Priced>> {
        let from = utc_day(item.published)
            .min(maturity)
            .checked_sub(days(20))?;
        let warn = |got: Result<Priced>| got.inspect_err(|e| eprintln!("UYARI fiyat: {e:#}")).ok();
        let key = (asset, maturity);
        let mut found = warn(self.prices(key, item.contract.as_ref(), (from, maturity), 1, feed));
        let span = |p: &Priced| self.calendars[&asset].span(item.since(), maturity, &p.closes);
        if let Some(p) = &found
            && span(p)?.is_none()
        {
            return Ok(found); // Vade bazdan önce; sonuç fiyata bağlı değil.
        }
        let ends = |p: &Option<Priced>| -> Result<Option<Ends>> {
            let Some(p) = p else { return Ok(None) };
            let Some((base, end)) = span(p)? else {
                return Ok(None);
            };
            let at = |day: Date| p.closes.get(&day).map(|c| (day, *c));
            Ok(at(base).zip(at(end)).map(|(base, end)| Ends { base, end }))
        };
        let age = settle::age_days(maturity, self.now);
        let second = match asset {
            Asset::Bist100 => "XU100.IS",
            Asset::Sp500 => "FRED",
            _ if ends(&found)?.is_some() => return Ok(found),
            _ => return Ok((age >= GIVE_UP_DAYS).then(Priced::default)),
        };
        let other = warn(self.leg(asset.legs()[0], second, from, maturity, feed));
        let (a, b) = (ends(&found)?, ends(&other)?);
        let Some(outcome) = settle::index_outcome(a, b, asset == Asset::Sp500, age) else {
            return Ok(None);
        };
        if outcome.status == "secondary" || a.is_none() {
            found = other;
        }
        let mut found = found.filter(|_| outcome.ends.is_some()).unwrap_or_default();
        outcome.status.clone_into(&mut found.status);
        Ok(Some(found))
    }
}

// --- Kilit ---

/// Dış kaynaklar; testte taklitleri verilir.
pub struct Sources<'a> {
    pub youtube: &'a YouTube,
    pub gemini: &'a Gemini,
    pub feed: &'a Feed<'a>,
    pub runner: &'a llm_panel::Runner<'a>,
}

/// Kişi, görüş ve yön içermeyen soru metni.
fn ai_prompt(cfg: &Config, questions: &[Question]) -> String {
    let mut out = String::from(
        "For each question, estimate the probability that the asset's close on the maturity date \
         is strictly higher than its first close after this question is asked. If the maturity \
         date is not a trading day, use the last close before it. The recent daily closes are \
         listed from oldest to newest.\n",
    );
    for q in questions {
        let contract = q.prices.contract.as_ref();
        let contract = contract
            .map(|c| format!(", contract {c}"))
            .unwrap_or_default();
        let closes = q
            .prices
            .closes
            .iter()
            .map(|(day, c)| format!("\n{day} {c}"));
        out += &format!(
            "\nid: {}\nasset: {}{contract}\nmaturity: {}\ncloses:{}\n",
            q.id,
            cfg.names[&q.asset],
            q.maturity,
            closes.collect::<String>()
        );
    }
    let ids: Vec<String> = questions
        .iter()
        .map(|q| format!("\"{}\": p", q.id))
        .collect();
    out + &format!(
        "\nReply with ONLY one JSON object, no other text. Use every id exactly once and replace \
         each p with a number from 0.01 to 0.99:\n{{{}}}\n",
        ids.join(", ")
    )
}

/// İlk geçerli Gemini yanıtı bağlayıcıdır; üç geçersiz yanıtta liste boş kilitlenir.
fn extract(
    root: &Path,
    cfg: &Config,
    chosen: &Chosen,
    now: Timestamp,
    gemini: &Gemini,
) -> Result<LockDetail> {
    let people = people(root)?.0;
    let person = people.iter().find(|p| p.code == chosen.code);
    let name = &person.context("kişi kodu yok")?.name;
    let mut extraction = Vec::new();
    let mut claims = Vec::new();
    for n in 1..=EXTRACT_ATTEMPTS {
        let path = root
            .join(DIR)
            .join(format!("extraction/{}/{n}.json", chosen.lock_id));
        if !path.exists() {
            match gemini.extract(cfg, name, &chosen.video) {
                Ok(raw) => save(&path, &raw)?,
                // Bağlantı hatası deneme sayılmaz; 48 saat dolduysa beklenmez.
                Err(e) if now < chosen.video.published_at + hours(cfg.lock_hours) => return Err(e),
                Err(_) => break,
            }
        }
        let raw: String = load(&path)?;
        extraction.push(sha256_hex(raw.as_bytes()));
        match parse_claims(&raw) {
            Ok(found) => {
                claims = found;
                break;
            }
            Err(e) => eprintln!("UYARI aday çıkarımı {n}: {e:#}"),
        }
    }
    Ok(LockDetail {
        salt: random_hex::<32>(),
        chosen: chosen.clone(),
        extraction,
        claims: claims
            .into_iter()
            .map(|c| (random_hex::<16>(), c))
            .collect(),
        questions: None,
        answers: BTreeMap::new(),
    })
}

/// Aynı varlık ve vade bir kez sorulur.
fn ask_about(
    market: &Market,
    claims: &[(String, Claim)],
    urgent: bool,
    feed: &Feed,
) -> Result<Vec<Question>> {
    let today = utc_day(market.now);
    let wanted: BTreeSet<(Asset, Date)> = claims
        .iter()
        .filter(|(_, c)| c.kind != Kind::LevelWithin)
        .filter_map(|(_, c)| c.asset.zip(c.maturity))
        .filter(|(_, maturity)| *maturity > today && *maturity <= LAST_MATURITY)
        .collect();
    let range = (today.checked_sub(days(150))?, today);
    let mut out = Vec::new();
    for (asset, maturity) in wanted {
        match market.prices((asset, maturity), None, range, features::CLOSES, feed) {
            Ok(mut prices) => {
                while prices.closes.len() > features::CLOSES {
                    prices.closes.pop_first();
                }
                out.push(Question {
                    id: format!("q{}", out.len() + 1),
                    asset,
                    maturity,
                    prices,
                });
            }
            Err(e) if urgent => eprintln!("UYARI soru: {e:#}"),
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

/// Adayları ve AI yanıtlarını birlikte kilitler. Taslak diskte durur; yeniden çalışınca
/// kimlikler ve istem değişmez.
fn lock(
    root: &Path,
    cfg: &Config,
    state: &State,
    chosen: &Chosen,
    now: Timestamp,
    sources: &Sources,
) -> Result<Value> {
    let path = root
        .join(DIR)
        .join(format!("draft/{}.json", chosen.lock_id));
    if !path.exists() {
        save(&path, &extract(root, cfg, chosen, now, sources.gemini)?)?;
    }
    let mut draft: LockDetail = load(&path)?;
    let urgent = now >= chosen.video.published_at + hours(cfg.lock_hours - URGENT_HOURS);
    if draft.questions.is_none() {
        let market = Market::new(root, cfg, now)?;
        draft.questions = Some(ask_about(&market, &draft.claims, urgent, sources.feed)?);
        save(&path, &draft)?;
    }
    let questions = draft.questions.as_deref().unwrap_or_default();
    let prompt = ai_prompt(cfg, questions);
    let ids: Vec<String> = questions.iter().map(|q| q.id.clone()).collect();
    for slot in cfg.slots.iter().filter(|_| !ids.is_empty()) {
        let question = llm_panel::Question {
            week: &chosen.lock_id,
            slot,
            successor: state.successor(slot, &format!("weekly-{}", chosen.period)),
            prompt: &prompt,
            ids: &ids,
            retry: urgent.then_some(llm_panel::RETRY_PAUSE),
        };
        match llm_panel::ask(root, &question, sources.runner) {
            Ok(Some(a)) => {
                let answered = Answered {
                    model: a.model,
                    p: a.p,
                    attempts_sha256: a.attempts,
                };
                draft.answers.insert(slot.clone(), answered);
            }
            Ok(None) => {}
            Err(e) if urgent => eprintln!("UYARI {slot}: {e:#}"),
            Err(e) => return Err(e),
        }
    }
    Ok(serde_json::to_value(LockEvent {
        lock_id: chosen.lock_id.clone().try_into()?,
        items: lock_items(state, &draft)?,
        detail_sha256: save_detail(root, &draft)?.try_into()?,
    })?)
}

impl LockDetail {
    fn question(&self, claim: &Claim) -> Option<&Question> {
        self.questions.iter().flatten().find(|q| {
            claim.kind != Kind::LevelWithin
                && (claim.asset, claim.maturity) == (Some(q.asset), Some(q.maturity))
        })
    }
}

/// Kilidin açık satırları; hem yayımda hem denetimde üretilir.
fn lock_items(state: &State, lock: &LockDetail) -> Result<Vec<LockItem>> {
    let week = format!("weekly-{}", lock.chosen.period);
    let mut out = Vec::new();
    for (id, claim) in &lock.claims {
        let (mut p_up, mut models) = (BTreeMap::new(), BTreeMap::new());
        if let Some(q) = lock.question(claim) {
            for (slot, a) in &lock.answers {
                ensure!(
                    state.model_for(slot, &week) == Some(&*a.model),
                    "{slot}: kayıtlı olmayan model {}",
                    a.model
                );
                p_up.insert(slot.clone(), a.p[&q.id]);
                models.insert(slot.clone(), a.model.clone());
            }
        }
        out.push(LockItem {
            claim_id: id.clone().try_into()?,
            maturity_month: claim.month().map(Safe::try_from).transpose()?,
            p_up,
            models,
        });
    }
    Ok(out)
}

// --- Kodlama ---

/// Boş görünenler dahil, videoların rastgele beşte biri. Yayın kimliği rastgeledir ve
/// kodlamadan önce defterdedir.
fn second_coded(lock_id: &str, one_in: u8) -> bool {
    u8::from_str_radix(&lock_id[..2], 16).is_ok_and(|n| n % one_in == 0)
}

/// Kodlanacak videoların dosyalarını açar; var olan dosyaya dokunmaz.
fn write_templates(
    root: &Path,
    cfg: &Config,
    book: &Book,
    history: Vec<Chosen>,
) -> Result<Vec<PathBuf>> {
    let mut wanted: Vec<_> = history.into_iter().map(|c| (c, 1, Vec::new())).collect();
    for (id, doc) in &book.locks {
        let lock: LockDetail = detail(root, &doc.sha256)?;
        if second_coded(id, cfg.second_coder_one_in) {
            wanted.push((lock.chosen.clone(), 2, Vec::new()));
        }
        let claims = lock.claims.into_iter().map(|(id, claim)| CodedClaim {
            claim_id: Some(id),
            claim: Some(claim),
        });
        wanted.push((lock.chosen, 1, claims.collect()));
    }
    let mut out = Vec::new();
    for (chosen, coder, claims) in wanted {
        let path = root
            .join(DIR)
            .join(format!("coding/{}-{coder}.json", chosen.lock_id));
        if !path.exists() {
            let file = CodingFile {
                salt: random_hex::<32>(),
                link: chosen.video.link(),
                coder,
                chosen,
                claims,
                note: String::new(),
            };
            save(&path, &file)?;
            out.push(path);
        }
    }
    Ok(out)
}

/// Doldurulmuş dosyadan kodlama içeriği. Yeni iddiaların kimlikleri dosyaya geri yazılır.
fn coding(root: &Path, path: &Path) -> Result<CodingEvent> {
    let mut file: CodingFile = load(path)?;
    if file.coder == 1 {
        for c in &mut file.claims {
            c.claim_id.get_or_insert_with(random_hex::<16>);
        }
        save(path, &file)?;
    }
    coding_event(&file, save_detail(root, &file)?)
}

fn coding_event(file: &CodingFile, sha256: String) -> Result<CodingEvent> {
    let ids = file.claims.iter().filter_map(|c| c.claim_id.clone());
    Ok(CodingEvent {
        lock_id: file.chosen.lock_id.clone().try_into()?,
        coder: file.coder,
        detail_sha256: sha256.try_into()?,
        items: ids.map(Safe::try_from).collect::<Result<_>>()?,
    })
}

/// Doldurulmuş kodlama dosyasını deftere yazar.
pub fn submit_coding(ledger: &Ledger, file: &Path) -> Result<String> {
    let event = coding(&ledger.root, file)?;
    ledger.append("expert_coding", serde_json::to_value(event)?)
}

/// Kodlamayı düzeltir. Gerekçe dosyanın `note` alanında, dayanağı `source` belgesindedir;
/// deftere yalnız özetleri girer.
pub fn correct_coding(ledger: &Ledger, file: &Path, source: &Path) -> Result<String> {
    let coding = coding(&ledger.root, file)?;
    let state = ledger.state()?;
    let old = state
        .experts
        .codings
        .get(&(coding.lock_id.0.clone(), coding.coder));
    let event = CorrectionEvent {
        corrects_seq: old.context("düzeltilecek kodlama yok")?.seq,
        reason: CORRECTION_REASON.into(),
        source_sha256: sha256_hex(&fs::read(source)?).try_into()?,
        items: [],
        coding,
    };
    ledger.append("correction", serde_json::to_value(event)?)
}

// --- Sonuç ---

/// Olay sırası → kanıtlı zaman.
type Proofs<'a> = dyn Fn(u64) -> Result<Proof> + 'a;

fn ledger_proof(root: &Path, state: &State, seq: u64) -> Result<Proof> {
    let dir = event_dirs(root)?.swap_remove(usize::try_from(seq - 1)?);
    let ev = Event::load(&dir)?;
    let key = &state.keys[str_of(&ev.body, "key_id")?];
    let found = verify::evidence(&dir, &ev, key, &root.join("ledger/trust"))?;
    Ok(Proof {
        stamped: found.stamped,
        rekor: found.rekor.map(|r| r.integrated),
    })
}

/// Kilit, kodlama ve kanıt zamanlarını iddia başına birleştirir.
fn items(root: &Path, book: &Book, proofs: &Proofs) -> Result<Vec<Item>> {
    let coded = book.codings.keys().filter(|(_, coder)| *coder == 1);
    let videos: BTreeSet<&String> = book.locks.keys().chain(coded.map(|(id, _)| id)).collect();
    let mut out = Vec::new();
    for video in videos {
        let lock = book.locks.get(video);
        let locked: Option<LockDetail> = lock.map(|l| detail(root, &l.sha256)).transpose()?;
        let coding = book.codings.get(&(video.clone(), 1));
        let coded: Option<CodingFile> = coding.map(|c| detail(root, &c.sha256)).transpose()?;
        let lock_proof = lock.map(|l| proofs(l.seq)).transpose()?;
        let coding_proof = coding.map(|c| proofs(c.seq)).transpose()?;
        let mut claims: BTreeMap<&String, (Option<&Claim>, Option<&Claim>)> = BTreeMap::new();
        for (id, claim) in locked.iter().flat_map(|l| &l.claims) {
            claims.entry(id).or_default().0 = Some(claim);
        }
        for c in coded.iter().flat_map(|c| &c.claims) {
            let id = c.claim_id.as_ref().context("iddia kimliği yok")?;
            claims.entry(id).or_default().1 = c.claim.as_ref();
        }
        let chosen = locked
            .as_ref()
            .map(|l| &l.chosen)
            .or(coded.as_ref().map(|c| &c.chosen));
        let chosen = chosen.context("yayın kaydı yok")?;
        for (id, (before, after)) in claims {
            let question = locked.as_ref().zip(before).and_then(|(l, c)| l.question(c));
            out.push(Item {
                claim_id: id.clone(),
                code: chosen.code.clone(),
                published: chosen.video.published_at,
                lock: lock_proof,
                locked: before.cloned(),
                contract: question.and_then(|q| q.prices.contract.clone()),
                median: lock.and_then(|l| median(l.claims.get(id)?)),
                coding: coding_proof,
                coded: after.cloned(),
            });
        }
    }
    Ok(out)
}

fn table_key(item: &Item, claim: &Claim) -> String {
    format!("{} {:?} {:?}", item.claim_id, claim.asset, claim.maturity)
}

/// Bütün vadeleri dolmuş ve kodlaması bitmiş (ya da süresi geçmiş) iddianın fiyatlarını
/// tabloya ekler; hazır değilse yanlış döner.
fn ready(market: &Market, item: &Item, tables: &mut Tables, feed: &Feed) -> Result<bool> {
    let now = market.now;
    if item.coding.is_none() && now <= item.published + days(market.cfg.coding_days) {
        return Ok(false);
    }
    for claim in item.locked.iter().chain(&item.coded) {
        let key = table_key(item, claim);
        let (None, Some(asset), Some(maturity)) = (claim.unscorable(), claim.asset, claim.maturity)
        else {
            continue;
        };
        if tables.contains_key(&key) {
            continue;
        }
        if settle::age_days(maturity, now) < 1 {
            return Ok(false);
        }
        let Some(table) = market.settle(item, asset, maturity, feed)? else {
            return Ok(false);
        };
        tables.insert(key, table);
    }
    Ok(true)
}

/// Hazır iddiaların açık satırları ve özeti; hem yayımda hem denetimde aynı işlev çalışır.
fn results(
    root: &Path,
    market: &Market,
    book: &Book,
    items: &[Item],
    tables: &Tables,
) -> Result<(Vec<PublicRow>, Value)> {
    let mut rows = Vec::new();
    for item in items {
        rows.push(evaluate(market.cfg, item, |claim| {
            let table = tables
                .get(&table_key(item, claim))
                .context("fiyat tablosu yok")?;
            let asset = claim.asset.context("varlık yok")?;
            Ok((&market.calendars[&asset], &table.closes))
        })?);
    }
    dedup(&mut rows, market.cfg);
    let mut double = Vec::new();
    for ((video, _), second) in book.codings.iter().filter(|((_, coder), _)| *coder == 2) {
        if let Some(first) = book.codings.get(&(video.clone(), 1)) {
            let claims = |doc: &Doc<_>| -> Result<Vec<Claim>> {
                let file: CodingFile = detail(root, &doc.sha256)?;
                Ok(file.claims.into_iter().filter_map(|c| c.claim).collect())
            };
            double.push((claims(first)?, claims(second)?));
        }
    }
    let public = rows.iter().map(Row::public).map(serde_json::from_value);
    let public = public.collect::<Result<_, _>>()?;
    Ok((public, summary(&rows, &double, market.cfg)))
}

/// Yeni veya değişen sonuçlar; yoksa `None`.
fn settlement(
    root: &Path,
    cfg: &Config,
    book: &Book,
    now: Timestamp,
    feed: &Feed,
    proofs: &Proofs,
) -> Result<Option<Value>> {
    let market = Market::new(root, cfg, now)?;
    let mut tables = match &book.settlement {
        Some(sha) => detail::<SettlementDetail>(root, sha)?.tables,
        None => Tables::new(),
    };
    let mut done = Vec::new();
    for item in items(root, book, proofs)? {
        if ready(&market, &item, &mut tables, feed)? {
            done.push(item);
        }
    }
    let (mut rows, summary) = results(root, &market, book, &done, &tables)?;
    rows.retain(|r| book.rows.get(&r.claim_id.0) != Some(r));
    if done.is_empty() || (rows.is_empty() && settle::same(&summary, &book.summary)) {
        return Ok(None);
    }
    let detail = SettlementDetail {
        salt: random_hex::<32>(),
        tables,
    };
    Ok(Some(serde_json::to_value(SettlementEvent {
        detail_sha256: save_detail(root, &detail)?.try_into()?,
        items: rows,
        summary,
    })?))
}

/// Altı saatlik çalışma: tarama, kilit, sonuç, kodlama dosyaları. Bir adımın hatası diğerini
/// durdurmaz; hatalar döndürülür.
pub fn run(ledger: &Ledger, now: Timestamp, sources: &Sources) -> Result<Vec<String>> {
    let root = &ledger.root;
    let approval = approval(root, now)?;
    let cfg = config(root)?;
    let state = ledger.state()?;
    ensure!(
        state.series.contains("weekly-2027"),
        "uzman kuralları haftalık seriyle birlikte kaydedilmeden başlanamaz"
    );
    let people_sha256 = Safe(people(root)?.1);
    let first = state.experts.people.as_ref();
    ensure!(
        first.is_none_or(|p| *p == people_sha256),
        "people.json ilk kayıttan sonra değişmiş"
    );
    let mut problems = Vec::new();
    let mut publish = |kind: &str, what: &str, payload: Result<Option<Value>>| match payload
        .and_then(|p| p.map(|p| ledger.append(kind, p)).transpose())
    {
        Ok(Some(event)) => eprintln!("yayımlandı: {event}"),
        Ok(None) => {}
        Err(e) => problems.push(format!("{what}: {e:#}")),
    };
    let mut history = Vec::new();
    for period in periods(&cfg, approval.start, cfg.day(now)?)? {
        let published = state.experts.samples.contains(&period.id);
        let path = root.join(DIR).join(format!("sample/{}.json", period.id));
        let sample = if published {
            load::<Sample>(&path)
        } else {
            scan(root, &cfg, &period, now, sources.youtube)
        };
        let sample = match sample {
            Ok(sample) => sample,
            Err(e) => {
                publish("expert_sample", &period.id, Err(e));
                continue;
            }
        };
        // Pazar gecesi biten yayının süresi sonradan belli olur.
        if !published && now >= cfg.midnight(period.to)? + hours(6) {
            let payload = save_detail(root, &sample).map(|sha| {
                Some(json!({
                    "period": period.id,
                    "detail_sha256": sha,
                    "people_sha256": people_sha256,
                    "ethics": approval,
                }))
            });
            publish("expert_sample", &period.id, payload);
        }
        for chosen in sample.picked {
            if chosen.history() {
                history.push(chosen);
            } else if !state.experts.locks.contains_key(&chosen.lock_id) {
                let payload = lock(root, &cfg, &state, &chosen, now, sources);
                publish("expert_lock", &chosen.lock_id, payload.map(Some));
            }
        }
    }
    let state = ledger.state()?;
    let proofs = |seq| ledger_proof(root, &state, seq);
    let payload = settlement(root, &cfg, &state.experts, now, sources.feed, &proofs);
    publish("expert_settlement", "sonuç", payload);
    match write_templates(root, &cfg, &state.experts, history) {
        Ok(files) => files
            .iter()
            .for_each(|f| eprintln!("kodlanacak: {}", f.display())),
        Err(e) => problems.push(format!("kodlama dosyası: {e:#}")),
    }
    Ok(problems)
}

// --- Site ve denetim ---

/// Site için toplu sonuç: kişi kodları ve sayılar. İlk kilitten önce `null`.
pub fn public_summary(root: &Path, state: &State) -> Result<Value> {
    let book = &state.experts;
    if book.locks.is_empty() {
        return Ok(Value::Null);
    }
    let cfg = config(root)?;
    let coded = |coder: u8| {
        let locked = |(id, c): &&(String, u8)| *c == coder && book.locks.contains_key(id);
        book.codings.keys().filter(locked).count()
    };
    Ok(json!({
        "rules": {
            "lock_hours": cfg.lock_hours,
            "coding_days": cfg.coding_days,
            "min_scored": cfg.min_scored,
        },
        "counts": {
            "weeks_sampled": book.samples.iter().filter(|p| p.contains('W')).count(),
            "videos_locked": book.locks.len(),
            "videos_coded": coded(1),
            "videos_second_coded": coded(2),
            "claims_locked": book.locks.values().map(|l| l.claims.len()).sum::<usize>(),
            "claims_settled": book.rows.len(),
            "claims_pending": book.claims().len().saturating_sub(book.rows.len()),
        },
        "results": book.summary,
    }))
}

/// Olay `state`'e işlendikten hemen sonra çağrılır; uzman olayı değilse bir şey yapmaz.
/// Özel ayrıntı yoksa açık alanlar yine denetlenir ve [`NeedsPrivate`] döner.
pub fn audit(root: &Path, state: &State, ev: &Event) -> Result<()> {
    audit_with(root, state, ev, &|seq| ledger_proof(root, state, seq))
}

fn audit_with(root: &Path, state: &State, ev: &Event, proofs: &Proofs) -> Result<()> {
    let payload = ev.payload();
    let same = |ok: bool| {
        ensure!(ok, "uzman kaydı özel ayrıntıyla uyuşmuyor");
        Ok(())
    };
    match ev.kind.as_str() {
        "expert_sample" => {
            let e: SampleEvent = event(payload)?;
            let cfg = config(root)?;
            let first = first_week(e.ethics.approved_on, &cfg)?;
            ensure!(
                !e.period.0.contains('W') || e.period.0 >= first.strftime("%G-W%V").to_string(),
                "örneklem etik onaydan önce"
            );
            let sample: Sample = detail(root, &e.detail_sha256.0)?;
            let (people, sha256) = people(root)?;
            audit_sample(&sample, &people, &cfg)?;
            same(sample.period == e.period.0 && sha256 == e.people_sha256.0)
        }
        "expert_lock" => {
            let e: LockEvent = event(payload)?;
            let lock: LockDetail = detail(root, &e.detail_sha256.0)?;
            same(lock.chosen.lock_id == e.lock_id.0 && lock_items(state, &lock)? == e.items)
        }
        "expert_coding" => audit_coding(root, payload),
        "correction" if payload.get("coding").is_some() => audit_coding(root, &payload["coding"]),
        "expert_settlement" => {
            let e: SettlementEvent = event(payload)?;
            let book = &state.experts;
            audit_public(book)?;
            let tables = detail::<SettlementDetail>(root, &e.detail_sha256.0)?.tables;
            let cfg = config(root)?;
            let market = Market::new(root, &cfg, Timestamp::MIN)?;
            let mut items = items(root, book, proofs)?;
            items.retain(|i| book.rows.contains_key(&i.claim_id));
            let (rows, summary) = results(root, &market, book, &items, &tables)?;
            let equal = rows.iter().all(|r| book.rows.get(&r.claim_id.0) == Some(r));
            same(equal && rows.len() == book.rows.len() && settle::same(&summary, &e.summary))
        }
        _ => Ok(()),
    }
}

fn audit_coding(root: &Path, payload: &Value) -> Result<()> {
    let e: CodingEvent = event(payload)?;
    let file: CodingFile = detail(root, &e.detail_sha256.0)?;
    let again = serde_json::to_value(coding_event(&file, e.detail_sha256.0)?)?;
    ensure!(again == *payload, "kodlama ayrıntıyla uyuşmuyor");
    Ok(())
}

/// Özel ayrıntı gerektirmeyen denetim: karşılaştırma tablosu açık satırlardan çıkmalıdır.
fn audit_public(book: &Book) -> Result<()> {
    let p: BTreeMap<&String, &Vec<f64>> = book.locks.values().flat_map(|l| &l.claims).collect();
    let pairs = |locked: bool| -> Result<Vec<Pair>> {
        let used = |r: &&PublicRow| {
            if locked {
                r.locked_compared
            } else {
                r.compared
            }
        };
        let pair = |r: &PublicRow| {
            let ai_hit = r.ai_hit?;
            Some(Pair {
                code: String::new(),
                month: r.maturity_month.clone()?.0,
                event: None,
                ai_hit,
                hit: if locked { r.locked_hit } else { r.hit }?,
                y: (median(p.get(&r.claim_id.0)?)? >= 0.5) == ai_hit,
            })
        };
        let rows = book.rows.values().filter(used);
        rows.map(|r| pair(r).context("eksik iddia karşılaştırılmış"))
            .collect()
    };
    for (locked, name) in [(false, "comparison"), (true, "locked_comparison")] {
        let stated = &book.summary[name];
        let mut again = comparison(&pairs(locked)?);
        for private in ["equal_weight_difference", "unique_asset_days"] {
            again[private] = stated[private].clone();
        }
        if !settle::same(&again, stated) {
            bail!("`{name}` satırlardan çıkmıyor");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{
        cell::RefCell,
        io::{BufRead, BufReader, Read, Write as _},
        net::TcpListener,
        sync::{Arc, Mutex},
        thread,
        time::Duration,
    };

    use jiff::civil::{Weekday, date};
    use p256::{
        ecdsa::{Signature, SigningKey, signature::Signer},
        elliptic_curve::Generate,
    };
    use reqwest::Url;
    use serde_json::Map;
    use tempfile::TempDir;

    use super::{rules::Direction, *};
    use crate::ledger::canonical;

    pub const KEY: &str = "gizli-anahtar";
    const PUBLISHED: &str = "2027-02-01T18:00:00Z";
    const LOCKED: &str = "2027-02-02T06:05:00Z";

    pub fn ts(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    pub fn root() -> TempDir {
        let dir = tempfile::tempdir().unwrap();
        let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../configs");
        let to = dir.path().join("configs");
        fs::create_dir(&to).unwrap();
        for name in [
            "experts-sample.json",
            "llm-panel.json",
            "contracts.csv",
            "holidays.csv",
        ] {
            fs::copy(from.join(name), to.join(name)).unwrap();
        }
        dir
    }

    pub fn approve(root: &Path) -> Approval {
        let file = json!({"approved_on": "2027-01-20", "document_sha256": "a".repeat(64)});
        save(&root.join(DIR).join("ethics-approval.json"), &file).unwrap();
        approval(root, ts("2027-02-01T00:00:00Z")).unwrap()
    }

    pub fn claim(asset: Asset, up: bool, maturity: Date) -> Claim {
        Claim {
            asset: Some(asset),
            kind: Kind::Direction,
            direction: Some(if up { Direction::Up } else { Direction::Down }),
            level: None,
            maturity: Some(maturity),
            conditional: false,
            quoted: false,
            by_expert: true,
            at_seconds: 60,
            explained: false,
            quote: String::new(),
            note: String::new(),
        }
    }

    pub struct Mock {
        pub url: String,
        pub seen: Arc<Mutex<Vec<String>>>,
    }

    impl Mock {
        /// `reply`, istek adresini alıp yanıt gövdesini döndürür.
        pub fn start(reply: impl Fn(&Url) -> Value + Send + 'static) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let seen = Arc::new(Mutex::new(Vec::new()));
            let log = seen.clone();
            thread::spawn(move || {
                for stream in listener.incoming() {
                    let mut stream = stream.unwrap();
                    let mut reader = BufReader::new(&stream);
                    let head: Vec<String> = reader
                        .by_ref()
                        .lines()
                        .map(|l| l.unwrap().to_lowercase())
                        .take_while(|l| !l.is_empty())
                        .collect();
                    let length = head
                        .iter()
                        .find_map(|l| l.strip_prefix("content-length: "))
                        .map_or(0, |n| n.parse().unwrap());
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body).unwrap();
                    assert!(head.contains(&format!("x-goog-api-key: {KEY}")));
                    let target = head[0].split(' ').nth(1).unwrap();
                    assert!(!target.contains(KEY));
                    let url = Url::parse(&format!("http://x{target}")).unwrap();
                    let text = reply(&url).to_string();
                    log.lock()
                        .unwrap()
                        .push(format!("{target} {}", String::from_utf8(body).unwrap()));
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{text}",
                        text.len()
                    )
                    .unwrap();
                }
            });
            Self { url, seen }
        }
    }

    /// Adresler küçük harfe çevrildiğinden kimlikler de küçük harflidir.
    pub fn youtube_reply(url: &Url) -> Value {
        let get = |name: &str| {
            url.query_pairs()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.into_owned())
        };
        let entry =
            |id: &str, at: &str| json!({"contentDetails": {"videoId": id, "videoPublishedAt": at}});
        match url.path() {
            "/channels" => json!({"items": [
                {"contentDetails": {"relatedPlaylists": {"uploads": "liste"}}}]}),
            "/playlistitems" => match get("pagetoken").as_deref() {
                None => json!({"nextPageToken": "p2", "items": [
                    entry("yeni", "2027-02-09T10:00:00Z"), entry("vid-gizli-1", PUBLISHED)]}),
                Some("p2") => json!({"nextPageToken": "p3", "items": [
                    entry("eski", "2027-01-05T10:00:00Z")]}),
                _ => panic!("eski sayfadan sonra devam edildi"),
            },
            "/search" => match get("pagetoken").as_deref() {
                None => json!({"nextPageToken": "s2", "items": [{"id": {"videoId": "k1"}}]}),
                _ => json!({"items": [{"id": {"videoId": "k2"}}]}),
            },
            "/videos" => {
                let items: Vec<Value> = get("id")
                    .unwrap()
                    .split(',')
                    .map(|id| {
                        json!({
                            "id": id,
                            "snippet": {"channelId": "kanal", "title": "BIST ve altın",
                                "publishedAt": PUBLISHED},
                            "contentDetails": {"duration": "PT1H2M3S"},
                        })
                    })
                    .collect();
                json!({"items": items})
            }
            other => panic!("beklenmeyen adres {other}"),
        }
    }

    /// İmzalı olayları bellekte zincirleyen defter.
    struct Chain {
        key: SigningKey,
        state: State,
        prev: String,
    }

    impl Chain {
        fn new() -> Self {
            let mut chain = Self {
                key: SigningKey::generate(),
                state: State::default(),
                prev: "0".repeat(64),
            };
            let models = json!({
                "llm_deepseek": "deepseek/deepseek-v4-pro-0813",
                "llm_gpt": "gpt-6.3-astra",
                "llm_gemini": "gemini-4-argon",
            });
            let pem = crate::ledger::public_pem(chain.key.verifying_key()).unwrap();
            chain
                .add(
                    "registration",
                    json!({"series": "weekly-2027", "matrix": [], "targets": [],
                        "models": models, "public_key_pem": pem}),
                    "2027-01-02T00:00:00Z",
                )
                .unwrap();
            chain
        }

        fn add(&mut self, kind: &str, payload: Value, at: &str) -> Result<Event> {
            let seq = self.state.count + 1;
            let body = json!({
                "schema": 1, "seq": seq, "type": kind,
                "key_id": crate::ledger::key_id(self.key.verifying_key())?,
                "created_at": at, "prev_sha256": self.prev, "code_commit": "c", "payload": payload,
            });
            let bytes = canonical(&body);
            let sig: Signature = self.key.sign(&bytes);
            let ev = Event {
                seq,
                kind: kind.into(),
                dir: PathBuf::new(),
                sig: sig.to_der().as_bytes().to_vec(),
                body,
                bytes,
            };
            self.state.apply(&ev)?;
            self.prev = sha256_hex(&ev.bytes);
            Ok(ev)
        }
    }

    fn write_people(root: &Path) {
        let expert = |code: &str, name: &str| json!({"code": code, "name": name, "channels": ["kanal"], "query": null});
        let people = json!({"salt": "c".repeat(64), "experts": [
            expert("U1", "Birinci Gizliad"), expert("U2", "İkinci Gizliad"),
            expert("U3", "Üçüncü Gizliad"), expert("U4", "Dördüncü Gizliad")]});
        save(&root.join(DIR).join("people.json"), &people).unwrap();
    }

    /// Hafta içi her gün 1 artan fiyat.
    #[allow(clippy::unnecessary_wraps)]
    fn rising(_: &str, from: Date, to: Date) -> Result<Fetched> {
        let mut closes = Closes::new();
        let mut day = from;
        while day <= to {
            if !matches!(day.weekday(), Weekday::Saturday | Weekday::Sunday) {
                let n = (day - date(2026, 1, 1)).get_days();
                closes.insert(day, 100.0 + f64::from(n));
            }
            day = day.tomorrow()?;
        }
        Ok(Fetched {
            closes,
            raw_sha256: "d".repeat(64),
        })
    }

    fn gemini_reply(_: &Url) -> Value {
        let base = json!({"asset": "BIST100", "kind": "direction", "direction": "up",
            "level": null, "maturity": "2027-03-01", "conditional": false, "quoted": false,
            "by_expert": true, "at_seconds": 30, "quote": "yükselir Gizliad"});
        let with = |changes: Value| {
            let mut claim = base.clone();
            for (k, v) in changes.as_object().unwrap() {
                claim[k] = v.clone();
            }
            claim
        };
        let claims = json!({"claims": [
            base,
            with(json!({"asset": "XAU_GRAM", "direction": "down"})),
            with(json!({"asset": "WTI", "conditional": true})),
            with(json!({"asset": "SP500", "maturity": null})),
        ]});
        json!({"candidates": [{"finishReason": "STOP",
            "content": {"parts": [{"text": claims.to_string()}]}}]})
    }

    /// Üçüncü modeli hep geçersiz yanıt veren AI paneli; iki model yeterlidir.
    fn panel(argv: &[String], prompt: &str) -> Result<Vec<u8>> {
        let i = argv.iter().position(|a| a == "--model").unwrap();
        let (provider, model) = argv[i + 1].split_once('/').unwrap();
        let ids = prompt.matches("\nid: ").count();
        let p: Map<String, Value> = (1..=ids).map(|i| (format!("q{i}"), json!(0.7))).collect();
        let text = if provider == "google" {
            "bilmiyorum".to_owned()
        } else {
            json!(p).to_string()
        };
        let event = json!({"type": "message_end", "message": {"role": "assistant",
            "provider": provider, "model": model, "stopReason": "stop",
            "content": [{"type": "text", "text": text}]}});
        Ok(event.to_string().into_bytes())
    }

    #[test]
    fn full_flow_locks_codes_settles_and_audits() {
        let dir = root();
        let root = dir.path();
        let cfg = config(root).unwrap();
        let approval = approve(root);
        write_people(root);
        let (tube, google) = (Mock::start(youtube_reply), Mock::start(gemini_reply));
        let youtube = YouTube::new(&approval, tube.url.clone(), KEY.into()).unwrap();
        let gemini = Gemini::new(&approval, google.url.clone(), KEY.into()).unwrap();
        let prompts = RefCell::new(Vec::new());
        let runner = |argv: &[String], prompt: &str, _: Duration| {
            prompts.borrow_mut().push(prompt.to_owned());
            panel(argv, prompt)
        };
        let sources = Sources {
            youtube: &youtube,
            gemini: &gemini,
            feed: &rising,
            runner: &runner,
        };
        let mut chain = Chain::new();
        assert!(public_summary(root, &chain.state).unwrap().is_null());

        // Örneklem ve kilit. Seçim ve ilk geçerli Gemini yanıtı değişmez.
        let now = ts("2027-02-02T06:00:00Z");
        let week = periods(&cfg, approval.start, cfg.day(now).unwrap())
            .unwrap()
            .pop()
            .unwrap();
        let mut sample = scan(root, &cfg, &week, now, &youtube).unwrap();
        let again = scan(root, &cfg, &week, now, &youtube).unwrap();
        assert_eq!((again.picked.len(), &again.picked), (4, &sample.picked));
        audit_sample(&sample, &people(root).unwrap().0, &cfg).unwrap();
        let mut pick = sample.picked.remove(0);
        assert!(audit_sample(&sample, &people(root).unwrap().0, &cfg).is_err());
        pick.lock_id.replace_range(..2, "05"); // İkinci kodlayıcıya da düşer.
        let first = lock(root, &cfg, &chain.state, &pick, now, &sources).unwrap();
        let again = lock(root, &cfg, &chain.state, &pick, now + hours(1), &sources).unwrap();
        assert_eq!(again["items"], first["items"]);
        assert_eq!(google.seen.lock().unwrap().len(), 1);
        for prompt in prompts.borrow().iter() {
            assert_eq!(prompt.matches("\nid: ").count(), 3);
            for hidden in ["Gizliad", "yükselir", "vid-gizli", "youtube"] {
                assert!(!prompt.contains(hidden));
            }
        }
        let locked = chain.add("expert_lock", first.clone(), LOCKED).unwrap();
        audit(root, &chain.state, &locked).unwrap();
        assert!(chain.add("expert_lock", first, LOCKED).is_err());

        // Kodlama: üçüncü iddia elenir, sonradan bir iddia eklenir.
        let files = write_templates(root, &cfg, &chain.state.experts, vec![]).unwrap();
        let mut blind: CodingFile = load(&files[0]).unwrap();
        assert_eq!((files.len(), blind.coder, blind.claims.len()), (2, 2, 0));
        blind.claims.push(CodedClaim {
            claim_id: None,
            claim: Some(claim(Asset::Bist100, true, date(2027, 3, 1))),
        });
        save(&files[0], &blind).unwrap();
        let mut file: CodingFile = load(&files[1]).unwrap();
        file.claims[2].claim = None;
        file.claims.push(CodedClaim {
            claim_id: None,
            claim: Some(claim(Asset::Btc, true, date(2027, 2, 26))),
        });
        save(&files[1], &file).unwrap();
        let mut submit = |file: &Path| {
            let payload = serde_json::to_value(coding(root, file).unwrap()).unwrap();
            let ev = chain
                .add("expert_coding", payload, "2027-02-05T10:00:00Z")
                .unwrap();
            audit(root, &chain.state, &ev).unwrap();
            ev
        };
        let coded = submit(&files[1]);
        submit(&files[0]);

        // Sonuç.
        let proofs = |seq| {
            let at = ts(if seq == locked.seq {
                LOCKED
            } else {
                "2027-02-05T10:00:00Z"
            });
            Ok(Proof {
                stamped: at,
                rekor: Some(at),
            })
        };
        let settle = |state: &State, now: &str| {
            settlement(root, &cfg, &state.experts, ts(now), &rising, &proofs).unwrap()
        };
        let early = settle(&chain.state, "2027-02-10T00:00:00Z").unwrap();
        // Yalnız vadesiz ve elenen iddia fiyat beklemez.
        assert_eq!(early["items"].as_array().unwrap().len(), 2);
        let payload = settle(&chain.state, "2027-03-10T00:00:00Z").unwrap();
        let result = &payload["summary"]["comparison"];
        // BIST: ikisi doğru. Gram altın düşer denmiş, yükselmiş: AI doğru.
        assert_eq!(
            (&result["n"], &result["difference"]),
            (&json!(2), &json!(0.5))
        );
        let u1 = &payload["summary"]["experts"][0];
        assert_eq!(
            u1["unscored_reasons"],
            json!({"no_maturity": 1, "rejected": 1})
        );
        assert_eq!(u1["separate"]["scored"], 1);
        assert_eq!(payload["summary"]["agreement"]["detection"]["matched"], 1);
        let settled = chain
            .add("expert_settlement", payload, "2027-03-10T00:00:00Z")
            .unwrap();
        audit_with(root, &chain.state, &settled, &proofs).unwrap();
        assert!(settle(&chain.state, "2027-03-11T00:00:00Z").is_none());

        // Herkese açık hiçbir alanda ad, başlık, video, bağlantı veya vade günü yoktur.
        let site = public_summary(root, &chain.state).unwrap();
        assert_eq!(site["counts"]["claims_settled"], 5);
        for public in [&locked.body, &coded.body, &settled.body, &site] {
            let text = public.to_string();
            for hidden in [
                "Gizliad",
                "vid-gizli",
                "BIST",
                "youtu",
                "kanal",
                "2027-03-01",
            ] {
                assert!(!text.contains(hidden), "{hidden}");
            }
        }

        // Ayrıntı yoksa DENETLENMEDİ; açık sayılar bozuksa doğrudan hata.
        let (details, away) = (root.join(DIR).join("detail"), root.join("away"));
        fs::rename(&details, &away).unwrap();
        let check = |state: &State| audit_with(root, state, &settled, &proofs).unwrap_err();
        assert!(check(&chain.state).is::<NeedsPrivate>());
        let n = chain.state.experts.summary["comparison"]["n"].take();
        assert!(!check(&chain.state).is::<NeedsPrivate>());
        chain.state.experts.summary["comparison"]["n"] = n;
        fs::rename(&away, &details).unwrap();

        // Düzeltme eski kodlamanın yerini alır ve sonuç yeniden yazılır.
        let mut file: CodingFile = load(&files[1]).unwrap();
        file.claims[0].claim.as_mut().unwrap().conditional = true;
        save(&files[1], &file).unwrap();
        let fix = json!({"corrects_seq": coded.seq, "reason": CORRECTION_REASON,
            "source_sha256": "e".repeat(64), "items": [], "coding": coding(root, &files[1]).unwrap()});
        let mut named = fix.clone();
        named["reason"] = json!("Gizliad öyle dememiş");
        assert!(
            chain
                .add("correction", named, "2027-03-12T00:00:00Z")
                .is_err()
        );
        let fix = chain
            .add("correction", fix, "2027-03-12T00:00:00Z")
            .unwrap();
        audit(root, &chain.state, &fix).unwrap();
        assert_eq!(chain.state.corrected, 1);
        let payload = settle(&chain.state, "2027-03-13T00:00:00Z").unwrap();
        assert_eq!(payload["summary"]["comparison"]["n"], 1);
        let again = chain
            .add("expert_settlement", payload, "2027-03-13T00:00:00Z")
            .unwrap();
        audit_with(root, &chain.state, &again, &proofs).unwrap();
    }

    #[test]
    fn free_text_is_refused_in_public_records() {
        let mut book = Book::default();
        let sha = "b".repeat(64);
        let mut lock = json!({"lock_id": "1".repeat(32), "detail_sha256": sha, "items": []});
        lock["title"] = json!("Borsa");
        assert!(book.apply(2, "expert_lock", &lock).is_err());
        let settled = json!({"detail_sha256": sha, "items": [],
            "summary": {"experts": ["Birinci Gizliad"]}});
        assert!(book.apply(3, "expert_settlement", &settled).is_err());
    }

    #[test]
    fn three_bad_extractions_lock_an_empty_list() {
        let dir = root();
        let root = dir.path();
        let approval = approve(root);
        write_people(root);
        let google = Mock::start(|_| json!({"candidates": [{"finishReason": "MAX_TOKENS"}]}));
        let gemini = Gemini::new(&approval, google.url.clone(), KEY.into()).unwrap();
        let pick = Chosen {
            lock_id: "1".repeat(32),
            code: "U1".into(),
            period: "2027-W05".into(),
            picked_at: ts(LOCKED),
            video: Video {
                video_id: "v".into(),
                channel_id: "kanal".into(),
                title: "Borsa".into(),
                published_at: ts(PUBLISHED),
                seconds: 900,
            },
        };
        let cfg = config(root).unwrap();
        for _ in 0..2 {
            let lock = extract(root, &cfg, &pick, ts(LOCKED), &gemini).unwrap();
            assert_eq!((lock.extraction.len(), lock.claims.len()), (3, 0));
        }
        assert_eq!(google.seen.lock().unwrap().len(), 3);
    }
}
