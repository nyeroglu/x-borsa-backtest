//! X gönderi sayımları (`/2/tweets/counts/all`). Her sayfa geldiği anda `private/x_cache/`
//! altına, her istek gönderilmeden önce `private/x_cost.jsonl` içine yazılır.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use jiff::{
    Timestamp, ToSpan,
    civil::{Date, Time, Weekday},
    tz::TimeZone,
};
use reqwest::{Url, blocking::Response, redirect, retry};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ledger::sha256_hex;

pub const BASE_URL: &str = "https://api.x.com";
pub const QUERIES: &str = "configs/x-queries.json";
const CACHE: &str = "private/x_cache";
const COST: &str = "private/x_cost.jsonl";

/// Bütün isteklerin üst sınırı, sent.
const HARD_CAP: usize = 1000;
/// Deneme + geçmiş çekimi; kalan 312 sent canlı yıla ayrılmıştır.
const SETUP_CAP: usize = 688;
/// 429 ve 5xx dahil sayfa başına en fazla deneme.
const ATTEMPTS: u32 = 3;
/// 15 dakikalık kota penceresi ve pay. Daha uzun bekleme sonraki çalışmaya bırakılır.
const MAX_WAIT: Duration = Duration::from_secs(16 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Market {
    US,
    TR,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Total,
    Bull,
    Bear,
}

pub type Daily = BTreeMap<(Market, Kind), BTreeMap<Date, u64>>;

#[derive(Deserialize)]
struct Query {
    market: Market,
    kind: Kind,
    query: String,
}

impl Query {
    /// Sorgu metni değişirse eski sayfalar kullanılmaz.
    fn prefix(&self) -> String {
        let hash = sha256_hex(self.query.as_bytes());
        format!("{:?}-{:?}-{}", self.market, self.kind, &hash[..12]).to_lowercase()
    }
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Budget {
    Setup,
    Live,
}

#[derive(Serialize, Deserialize)]
struct Cost {
    at: Timestamp,
    budget: Budget,
}

#[derive(Serialize, Deserialize)]
struct Page {
    query: String,
    fetched_at: Timestamp,
    next_token: Option<String>,
    body: String,
}

impl Page {
    /// Sayfadaki günler; yarım gün, yinelenen gün ve aradaki eksik gün hatadır.
    fn days(&self) -> Result<BTreeMap<Date, u64>> {
        let json: Value = serde_json::from_str(&self.body).context("X: yanıt JSON değil")?;
        let mut days = BTreeMap::new();
        for row in json["data"].as_array().context("X: data yok")? {
            let start = utc(&row["start"])?;
            let end = utc(&row["end"])?;
            let day = start.date();
            ensure!(
                start.time() == Time::midnight() && end == day.tomorrow()?.into(),
                "X: yarım gün {start} – {end}"
            );
            // Resmî örnekler `tweet_count`, resmî OpenAPI şeması `post_count` yazıyor.
            let count = row["tweet_count"]
                .as_u64()
                .or_else(|| row["post_count"].as_u64())
                .context("X: günlük sayım yok")?;
            ensure!(days.insert(day, count).is_none(), "X: {day} yineleniyor");
        }
        let (first, last) = ends(&days).context("X: sayfada gün yok")?;
        ensure!(
            days.len() == day_count(first, last)? + 1,
            "X: {first} – {last} arasında eksik gün var"
        );
        Ok(days)
    }
}

fn utc(value: &Value) -> Result<jiff::civil::DateTime> {
    let stamp: Timestamp = value.as_str().context("X: gün sınırı yok")?.parse()?;
    Ok(stamp.to_zoned_datetime(TimeZone::UTC).datetime())
}

fn ends(days: &BTreeMap<Date, u64>) -> Option<(Date, Date)> {
    Some((*days.first_key_value()?.0, *days.last_key_value()?.0))
}

fn day_count(from: Date, to: Date) -> Result<usize> {
    Ok(usize::try_from((to - from).get_days())?)
}

fn today() -> Date {
    Timestamp::now().to_zoned_datetime(TimeZone::UTC).date()
}

pub fn read_token(path: &Path) -> Result<String> {
    let token = fs::read_to_string(path).with_context(|| path.display().to_string())?;
    let token = token.trim();
    ensure!(!token.is_empty(), "{}: anahtar boş", path.display());
    Ok(token.to_owned())
}

fn queries(root: &Path) -> Result<Vec<Query>> {
    let list: Vec<Query> = serde_json::from_slice(&fs::read(root.join(QUERIES))?)?;
    let keys: BTreeSet<_> = list.iter().map(|q| (q.market, q.kind)).collect();
    ensure!(
        list.len() == 6 && keys.len() == 6,
        "{QUERIES}: iki piyasanın üç sorgusu tam birer kez yazılmalı"
    );
    Ok(list)
}

pub struct XClient {
    root: PathBuf,
    base_url: String,
    token: String,
    http: reqwest::blocking::Client,
    queries: Vec<Query>,
}

impl XClient {
    pub fn new(root: &Path, base_url: String, token: String) -> Result<Self> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(root.join(CACHE))?;
        File::open(root.join("private"))?.sync_all()?;
        Ok(Self {
            root: root.to_owned(),
            base_url,
            token,
            // Kütüphanenin kendi yeniden denemesi ve yönlendirme bütçeye yazılmazdı.
            http: reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(60))
                .redirect(redirect::Policy::none())
                .retry(retry::never())
                .build()?,
            queries: queries(root)?,
        })
    }

    /// Son 7 tam UTC günü için sorgu başına tek istek; sorgu toplamlarını döndürür.
    pub fn probe(&self) -> Result<BTreeMap<(Market, Kind), u64>> {
        let to = today();
        let from = to.checked_sub(7.days())?;
        let mut totals = BTreeMap::new();
        for q in &self.queries {
            let days = self.range(q, from, to, Budget::Setup, 1)?;
            let total = days.values().sum();
            ensure!(total > 0, "X {:?} {:?}: toplam sıfır", q.market, q.kind);
            totals.insert((q.market, q.kind), total);
        }
        Ok(totals)
    }

    /// `[from, to_exclusive)` UTC günleri, sorgu başına tek aralık.
    pub fn history(&self, from: Date, to_exclusive: Date) -> Result<()> {
        self.all(from, to_exclusive, Budget::Setup)
    }

    /// Cumartesi–cuma UTC haftası.
    pub fn week(&self, saturday: Date) -> Result<()> {
        ensure!(
            saturday.weekday() == Weekday::Saturday,
            "{saturday} cumartesi değil"
        );
        self.all(saturday, saturday.checked_add(7.days())?, Budget::Live)
    }

    fn all(&self, from: Date, to: Date, budget: Budget) -> Result<()> {
        for q in &self.queries {
            self.range(q, from, to, budget, usize::MAX)?;
        }
        Ok(())
    }

    /// Saklı sayfaları okur, kalanını çeker. Sayfaların hangi uçtan başladığı varsayılmaz;
    /// her sayfa o ana kadarki kesintisiz aralığa bitişik olmalıdır.
    fn range(
        &self,
        q: &Query,
        from: Date,
        to: Date,
        budget: Budget,
        max_pages: usize,
    ) -> Result<BTreeMap<Date, u64>> {
        ensure!(from < to, "boş aralık: {from} – {to}");
        ensure!(to <= today(), "{to} öncesindeki günler henüz tamamlanmadı");
        let cache = self.root.join(CACHE);
        let stem = format!("{}_{from}_{to}", q.prefix());
        let lock = File::create(cache.join(format!("{stem}.lock")))?;
        lock.lock()?;

        let total = day_count(from, to)?;
        let mut days = BTreeMap::new();
        let mut token = None;
        for n in 0..max_pages {
            let path = cache.join(format!("{stem}_{n:03}.json"));
            let fresh = !path.exists();
            let page = if fresh {
                self.fetch(q, from, to, token.as_deref(), budget)?
            } else {
                read_page(&path)?
            };
            // Bozuk yanıt önbelleğe girmez; incelemek için `.bad` adıyla kalır.
            let bad = path.with_extension("bad");
            if fresh {
                store(&bad, &serde_json::to_vec(&page)?)?;
            }
            let context = || format!("{stem}_{n:03}");
            let got = page.days().with_context(context)?;
            let (first, last) = ends(&got).with_context(context)?;
            let joined = match ends(&days) {
                Some((lo, hi)) => last.tomorrow()? == lo || first == hi.tomorrow()?,
                None => first == from || last.tomorrow()? == to,
            };
            ensure!(
                joined && first >= from && last < to,
                "{}: {first} – {last} günleri beklenen aralığa bitişik değil",
                context()
            );
            days.extend(got);
            let done = days.len() == total;
            ensure!(
                done || page.next_token.is_some(),
                "{}: eksik gün var ama next_token yok",
                context()
            );
            if fresh {
                fs::rename(&bad, &path)?;
            }
            if done {
                break;
            }
            token = page.next_token;
        }
        ensure!(
            days.len() == total,
            "{stem}: {total} günün yalnız {} günü geldi",
            days.len()
        );
        Ok(days)
    }

    fn fetch(
        &self,
        q: &Query,
        from: Date,
        to: Date,
        token: Option<&str>,
        budget: Budget,
    ) -> Result<Page> {
        let mut url = Url::parse_with_params(
            &format!("{}/2/tweets/counts/all", self.base_url),
            [
                ("query", q.query.as_str()),
                ("start_time", &format!("{from}T00:00:00Z")),
                ("end_time", &format!("{to}T00:00:00Z")),
                ("granularity", "day"),
            ],
        )?;
        if let Some(token) = token {
            url.query_pairs_mut().append_pair("next_token", token);
        }
        for attempt in 1.. {
            reserve(&self.root, budget)?;
            let response = self.http.get(url.clone()).bearer_auth(&self.token).send()?;
            let status = response.status();
            if status == 200 {
                let body = response.text()?;
                let next_token = serde_json::from_str::<Value>(&body)
                    .ok()
                    .and_then(|json| Some(json["meta"]["next_token"].as_str()?.to_owned()));
                return Ok(Page {
                    query: q.query.clone(),
                    fetched_at: Timestamp::now(),
                    next_token,
                    body,
                });
            }
            let wait = if status == 429 {
                rate_limit_wait(&response)
            } else if status.is_server_error() {
                Some(Duration::from_secs(attempt.into()))
            } else {
                None
            };
            match wait {
                Some(wait) if attempt < ATTEMPTS && wait <= MAX_WAIT => thread::sleep(wait),
                _ => {
                    let body: String = response.text()?.chars().take(500).collect();
                    bail!(
                        "X {:?} {:?}: HTTP {status}, {attempt}. deneme, bekleme {wait:?}: {body}",
                        q.market,
                        q.kind
                    );
                }
            }
        }
        unreachable!()
    }
}

fn rate_limit_wait(response: &Response) -> Option<Duration> {
    let header =
        |name| -> Option<i64> { response.headers().get(name)?.to_str().ok()?.parse().ok() };
    let seconds = header("retry-after").or_else(|| {
        // Saniyeye yuvarlanmış sıfırlama anının içine düşmemek için bir saniye pay.
        Some(header("x-rate-limit-reset")? - Timestamp::now().as_second() + 1)
    })?;
    Some(Duration::from_secs(seconds.max(1).unsigned_abs()))
}

/// İstek gönderilmeden önce 1 sent ayırır; sınır aşılacaksa hata verir.
fn reserve(root: &Path, budget: Budget) -> Result<()> {
    let mut file = OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .mode(0o600)
        .open(root.join(COST))?;
    file.lock()?;
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    // Yarım kalmış son satırın isteği hiç gönderilmemiştir.
    let whole = text.rfind('\n').map_or(0, |i| i + 1);
    if whole < text.len() {
        file.set_len(whole as u64)?;
    }
    let (mut total, mut setup) = (0, 0);
    for line in text[..whole].lines() {
        let cost: Cost = serde_json::from_str(line).context(COST)?;
        total += 1;
        setup += usize::from(cost.budget == Budget::Setup);
    }
    ensure!(
        total < HARD_CAP,
        "X bütçesi doldu: {total}/{HARD_CAP} sent; istek gönderilmedi"
    );
    ensure!(
        budget == Budget::Live || setup < SETUP_CAP,
        "X deneme ve geçmiş bütçesi doldu: {setup}/{SETUP_CAP} sent; istek gönderilmedi"
    );
    let at = Timestamp::now();
    let line = serde_json::to_string(&Cost { at, budget })? + "\n";
    file.write_all(line.as_bytes())?;
    file.sync_all()?;
    if whole == 0 {
        File::open(root.join("private"))?.sync_all()?;
    }
    Ok(())
}

fn store(path: &Path, data: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    let mut file = File::create(&tmp)?;
    file.write_all(data)?;
    file.sync_all()?;
    fs::rename(&tmp, path)?;
    File::open(path.parent().context("önbellek klasörü")?)?.sync_all()?;
    Ok(())
}

fn read_page(path: &Path) -> Result<Page> {
    serde_json::from_slice(&fs::read(path)?).with_context(|| path.display().to_string())
}

/// Önbellekteki bütün günler; bir gün birden çok kez çekildiyse ilk görülen değer kalır.
pub fn daily(root: &Path) -> Result<Daily> {
    let cache = root.join(CACHE);
    let mut paths = Vec::new();
    if cache.exists() {
        for entry in fs::read_dir(cache)? {
            paths.push(entry?.path());
        }
    }
    let mut out = Daily::new();
    for q in queries(root)? {
        let prefix = q.prefix();
        let mut pages = paths
            .iter()
            .filter(|p| p.extension().is_some_and(|e| e == "json"))
            .filter(|p| {
                let name = p.file_name().and_then(|n| n.to_str());
                name.is_some_and(|n| n.starts_with(&prefix))
            })
            .map(|p| Ok((read_page(p)?, p)))
            .collect::<Result<Vec<_>>>()?;
        pages.sort_by_key(|(page, _)| page.fetched_at);
        let days = out.entry((q.market, q.kind)).or_default();
        for (page, path) in pages {
            for (day, count) in page.days().with_context(|| path.display().to_string())? {
                days.entry(day).or_insert(count);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader},
        net::TcpListener,
        sync::{Arc, Mutex},
        time::Instant,
    };

    use jiff::civil::date;
    use serde_json::json;
    use tempfile::TempDir;

    use super::*;

    type Params = BTreeMap<String, String>;
    type Reply = (u16, &'static str, String);
    const TOKEN: &str = "gizli-anahtar";

    struct Mock {
        url: String,
        seen: Arc<Mutex<Vec<Params>>>,
    }

    impl Mock {
        /// `reply` sıfırdan başlayan istek numarasını ve sorgu parametrelerini alır.
        fn start(reply: impl Fn(usize, &Params) -> Reply + Send + 'static) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let seen = Arc::new(Mutex::new(Vec::new()));
            let log = seen.clone();
            thread::spawn(move || {
                for stream in listener.incoming() {
                    let mut stream = stream.unwrap();
                    let head: Vec<String> = BufReader::new(&stream)
                        .lines()
                        .map(|l| l.unwrap())
                        .take_while(|l| !l.is_empty())
                        .collect();
                    let auth = format!("authorization: bearer {TOKEN}");
                    assert!(head.iter().any(|l| l.to_lowercase() == auth));
                    let target = head[0].split(' ').nth(1).unwrap();
                    let url = Url::parse(&format!("http://x{target}")).unwrap();
                    assert_eq!(url.path(), "/2/tweets/counts/all");
                    let params: Params = url.query_pairs().into_owned().collect();
                    let n = log.lock().unwrap().len();
                    let (status, headers, body) = reply(n, &params);
                    log.lock().unwrap().push(params);
                    let length = body.len();
                    write!(
                        stream,
                        "HTTP/1.1 {status} X\r\nconnection: close\r\ncontent-length: {length}\r\n{headers}\r\n{body}"
                    )
                    .unwrap();
                }
            });
            Self { url, seen }
        }

        fn client(&self, root: &Path) -> XClient {
            XClient::new(root, self.url.clone(), TOKEN.into()).unwrap()
        }

        fn seen(&self) -> Vec<Params> {
            self.seen.lock().unwrap().clone()
        }
    }

    fn day_param(params: &Params, name: &str) -> Date {
        params[name]
            .strip_suffix("T00:00:00Z")
            .unwrap()
            .parse()
            .unwrap()
    }

    fn body(from: Date, to: Date, count: u64, next: Option<Date>) -> String {
        let data: Vec<_> = from
            .series(1.day())
            .take_while(|d| *d < to)
            .map(|d| {
                json!({
                    "start": format!("{d}T00:00:00.000Z"),
                    "end": format!("{}T00:00:00.000Z", d.tomorrow().unwrap()),
                    "tweet_count": count,
                })
            })
            .collect();
        let meta = next.map_or(json!({}), |d| json!({"next_token": d.to_string()}));
        json!({"data": data, "meta": meta}).to_string()
    }

    /// X gibi en yeni 31 günden geriye doğru sayfalar.
    fn counts(params: &Params, count: u64) -> Reply {
        let from = day_param(params, "start_time");
        let to = match params.get("next_token") {
            Some(token) => token.parse().unwrap(),
            None => day_param(params, "end_time"),
        };
        let start = from.max(to.checked_sub(31.days()).unwrap());
        let next = (start > from).then_some(start);
        (200, "", body(start, to, count, next))
    }

    fn root() -> TempDir {
        let root = TempDir::new().unwrap();
        fs::create_dir(root.path().join("configs")).unwrap();
        fs::write(
            root.path().join(QUERIES),
            include_str!("../../../configs/x-queries.json"),
        )
        .unwrap();
        root
    }

    fn spend(root: &Path, setup: usize, live: usize) {
        fs::create_dir_all(root.join("private")).unwrap();
        let line = |budget| {
            serde_json::to_string(&Cost {
                at: Timestamp::UNIX_EPOCH,
                budget,
            })
            .unwrap()
                + "\n"
        };
        let text = line(Budget::Setup).repeat(setup) + &line(Budget::Live).repeat(live);
        fs::write(root.join(COST), text).unwrap();
    }

    fn spent(root: &Path) -> usize {
        fs::read_to_string(root.join(COST)).unwrap().lines().count()
    }

    const FROM: Date = date(2020, 1, 1);
    const TO: Date = date(2020, 3, 11); // 70 gün: 3 sayfa
    const SATURDAY: Date = date(2020, 3, 14);

    #[test]
    fn sentiment_queries_extend_the_total_query() {
        let list = queries(root().path()).unwrap();
        for q in &list {
            let total = list
                .iter()
                .find(|t| t.market == q.market && t.kind == Kind::Total)
                .unwrap();
            if q.kind != Kind::Total {
                let clause = q.query.strip_prefix(&total.query).unwrap();
                assert!(clause.starts_with(" (") && clause.ends_with(')'));
            }
            assert!(q.query.chars().count() <= 1024);
        }
    }

    #[test]
    fn history_resumes_from_the_last_stored_page() {
        let root = root();
        let broken = Mock::start(|n, p| match n {
            2 => (403, "", "kapalı".into()),
            _ => counts(p, 1),
        });
        assert!(broken.client(root.path()).history(FROM, TO).is_err());
        assert_eq!(broken.seen().len(), 3);

        let mock = Mock::start(|_, p| counts(p, 2));
        mock.client(root.path()).history(FROM, TO).unwrap();
        let seen = mock.seen();
        assert_eq!(seen.len(), 6 * 3 - 2);
        assert_eq!(seen[0]["next_token"], broken.seen()[2]["next_token"]);
        assert_eq!(seen[0]["granularity"], "day");
        assert!(!seen[1].contains_key("next_token"));
        assert_eq!(spent(root.path()), 6 * 3 + 1);

        mock.client(root.path()).history(FROM, TO).unwrap();
        assert_eq!(mock.seen().len(), 16);

        let daily = daily(root.path()).unwrap();
        assert_eq!(daily.len(), 6);
        assert!(daily.values().all(|days| days.len() == 70));
        let total: u64 = daily[&(Market::US, Kind::Total)].values().sum();
        assert_eq!(total, 62 + 8 * 2);
        assert_eq!(daily[&(Market::TR, Kind::Bear)].values().sum::<u64>(), 140);
    }

    #[test]
    fn setup_budget_leaves_the_live_year_untouched() {
        let root = root();
        spend(root.path(), SETUP_CAP - 1, 0);
        let mock = Mock::start(|_, p| counts(p, 1));
        let client = mock.client(root.path());
        assert!(client.history(FROM, TO).is_err());
        assert!(client.probe().is_err());
        assert_eq!(mock.seen().len(), 1);
        client.week(SATURDAY).unwrap();
        assert_eq!(mock.seen().len(), 7);
        assert_eq!(spent(root.path()), SETUP_CAP + 6);
    }

    #[test]
    fn hard_cap_stops_before_sending() {
        let root = root();
        spend(root.path(), 600, HARD_CAP - 600 - 2);
        let mock = Mock::start(|_, p| counts(p, 1));
        let client = mock.client(root.path());
        assert!(client.week(SATURDAY).is_err());
        assert!(client.history(FROM, TO).is_err());
        assert_eq!(mock.seen().len(), 2);
        assert_eq!(spent(root.path()), HARD_CAP);
    }

    #[test]
    fn torn_cost_line_is_dropped() {
        let root = root();
        spend(root.path(), 1, 0);
        let mut file = OpenOptions::new()
            .append(true)
            .open(root.path().join(COST))
            .unwrap();
        file.write_all(b"{\"at\":").unwrap();
        reserve(root.path(), Budget::Live).unwrap();
        reserve(root.path(), Budget::Live).unwrap();
        assert_eq!(spent(root.path()), 3);
    }

    #[test]
    fn rate_limit_waits_as_told() {
        let root = root();
        let mock = Mock::start(|n, p| match n {
            0 => (
                429,
                "retry-after: 2\r\nx-rate-limit-reset: 1\r\n",
                String::new(),
            ),
            1 => (429, "x-rate-limit-reset: 1\r\n", String::new()),
            _ => counts(p, 1),
        });
        let started = Instant::now();
        mock.client(root.path()).week(SATURDAY).unwrap();
        assert!(started.elapsed() >= Duration::from_secs(3));
        assert_eq!(spent(root.path()), 8);
    }

    #[test]
    fn long_rate_limit_is_left_to_the_next_run() {
        let root = root();
        let mock = Mock::start(|_, _| (429, "retry-after: 86400\r\n", String::new()));
        assert!(mock.client(root.path()).week(SATURDAY).is_err());
        assert_eq!(mock.seen().len(), 1);
    }

    #[test]
    fn server_errors_are_tried_three_times_and_paid_each_time() {
        let root = root();
        let mock = Mock::start(|_, _| (503, "", String::new()));
        assert!(mock.client(root.path()).week(SATURDAY).is_err());
        assert_eq!(mock.seen().len(), 3);
        assert_eq!(spent(root.path()), 3);
    }

    #[test]
    fn bad_request_stops_without_leaking_the_token() {
        let root = root();
        let mock = Mock::start(|_, _| (400, "", "geçersiz sorgu".into()));
        let error = format!("{:#}", mock.client(root.path()).probe().unwrap_err());
        assert!(error.contains("400") && error.contains("geçersiz sorgu"));
        assert!(!error.contains(TOKEN));
        assert_eq!(mock.seen().len(), 1);
    }

    #[test]
    fn probe_asks_once_per_query_and_rejects_zero() {
        let good = root();
        let mock = Mock::start(|_, p| counts(p, 3));
        let totals = mock.client(good.path()).probe().unwrap();
        assert_eq!(totals.len(), 6);
        assert!(totals.values().all(|t| *t == 21));
        assert_eq!(mock.seen().len(), 6);

        let empty = root();
        let mock = Mock::start(|_, p| counts(p, 0));
        assert!(mock.client(empty.path()).probe().is_err());
        assert_eq!(mock.seen().len(), 1);
    }

    #[test]
    fn probe_rejects_a_short_page_with_a_next_token() {
        let root = root();
        let mock = Mock::start(|_, p| {
            let end = day_param(p, "end_time");
            let start = end.checked_sub(3.days()).unwrap();
            (200, "", body(start, end, 1, Some(start)))
        });
        assert!(mock.client(root.path()).probe().is_err());
        assert_eq!(mock.seen().len(), 1);
    }

    #[test]
    fn first_seen_value_is_kept() {
        let root = root();
        Mock::start(|_, p| counts(p, 5))
            .client(root.path())
            .week(SATURDAY)
            .unwrap();
        Mock::start(|_, p| counts(p, 9))
            .client(root.path())
            .history(date(2020, 3, 1), date(2020, 4, 1))
            .unwrap();
        let days = &daily(root.path()).unwrap()[&(Market::TR, Kind::Total)];
        assert_eq!(days.len(), 31);
        assert_eq!(days[&date(2020, 3, 13)], 9);
        assert_eq!(days[&date(2020, 3, 14)], 5);
        assert_eq!(days[&date(2020, 3, 20)], 5);
        assert_eq!(days[&date(2020, 3, 21)], 9);
    }

    #[test]
    fn incomplete_pages_are_errors() {
        let end = SATURDAY.checked_add(7.days()).unwrap();
        let full = body(SATURDAY, end, 1, None);
        let mut hole: Value = serde_json::from_str(&full).unwrap();
        hole["data"].as_array_mut().unwrap().remove(3);
        let bad = [
            full.replace("2020-03-21T00:00:00.000Z", "2020-03-20T17:00:00.000Z"),
            hole.to_string(),
            body(SATURDAY, date(2020, 3, 20), 1, None),
            body(date(2020, 3, 15), date(2020, 3, 20), 1, Some(FROM)),
            json!({"meta": {}}).to_string(),
        ];
        for text in bad {
            let root = root();
            let mock = Mock::start(move |_, _| (200, "", text.clone()));
            let client = mock.client(root.path());
            assert!(client.week(SATURDAY).is_err());
            assert_eq!(mock.seen().len(), 1);
            // Bozuk sayfa saklanmaz: X düzelince aynı hafta alınabilir.
            Mock::start(|_, p| counts(p, 5))
                .client(root.path())
                .week(SATURDAY)
                .unwrap();
        }
    }

    #[test]
    fn unfinished_or_misaligned_weeks_are_not_requested() {
        let root = root();
        let mock = Mock::start(|_, p| counts(p, 1));
        let client = mock.client(root.path());
        assert!(client.week(date(2020, 3, 13)).is_err());
        assert!(client.history(FROM, today().tomorrow().unwrap()).is_err());
        assert!(mock.seen().is_empty());
    }

    #[test]
    fn token_file_is_trimmed() {
        let root = root();
        let path = root.path().join("bearer");
        fs::write(&path, " abc\n").unwrap();
        assert_eq!(read_token(&path).unwrap(), "abc");
        fs::write(&path, "\n").unwrap();
        assert!(read_token(&path).is_err());
    }
}
