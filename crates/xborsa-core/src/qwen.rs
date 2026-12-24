//! Qwen3-32B, sabit ağırlıklı geriye dönük yeniden oynatma. İkincildir; H1/H2'ye girmez.

use std::{
    collections::{BTreeMap, HashMap},
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::Path,
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use jiff::{Timestamp, ToSpan, civil::Date, tz::TimeZone};
use reqwest::{blocking::Client, redirect, retry};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    contracts,
    ledger::sha256_hex,
    llm_panel::{AssetInput, parse, prompt, store},
    prices::Closes,
    stats::{brier, direction_ok, hac},
    weekly,
};

pub const CONFIG: &str = "configs/qwen-replay.json";
pub const INPUT: &str = "artifacts/qwen/input.json";
const CLOSES: usize = 61;
/// Endeks `p0` değeri için en az bu kadar geçmiş hafta gerekir.
const MIN_WEEKS: usize = 52;

#[derive(Deserialize)]
struct Config {
    model_file: String,
    model_sha256: String,
    model_commit: String,
    llama_cpp_commit: String,
    gpu: String,
    first_monday: Date,
    last_monday: Date,
    contract_target: Date,
    temperature: f64,
    seed: u64,
    max_tokens: u64,
    enable_thinking: bool,
    repeat_prompts: usize,
    system: String,
    assets: BTreeMap<String, String>,
}

/// Yapılandırma ve dosya özeti.
fn config(root: &Path) -> Result<(Config, String)> {
    let bytes = fs::read(root.join(CONFIG)).context(CONFIG)?;
    let cfg = serde_json::from_slice(&bytes).context(CONFIG)?;
    Ok((cfg, sha256_hex(&bytes)))
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Week {
    week: String,
    assets: Vec<AssetInput>,
    /// Kimlik → neden.
    missing: BTreeMap<String, String>,
}

/// Son hedef haftaya kadarki 17 fiyat serisi.
pub fn closes(root: &Path) -> Result<BTreeMap<String, Closes>> {
    let (cfg, _) = config(root)?;
    let until = cfg.last_monday.checked_add(4.days())?;
    weekly::replay_closes(root, until, cfg.contract_target)
}

/// `artifacts/qwen/input.json` dosyasını yazar ve özetini döndürür.
///
/// Anahtarlar `configs/qwen-replay.json` içindeki 17 varlık kodudur. Emtia serileri
/// `contract_target` haftası için seçilen kontratın kapanışlarıdır. Endeks serileri `p0`
/// örnekleminin başından başlamalıdır: ilk haftadan önce verilen bütün haftalar sayılır.
pub fn build_input(root: &Path, closes: &BTreeMap<String, Closes>) -> Result<String> {
    let (cfg, _) = config(root)?;
    let last = cfg.last_monday.checked_add(4.days())?;
    let today = Timestamp::now().to_zoned_datetime(TimeZone::UTC).date();
    ensure!(today > last, "son hedef hafta {last} günü bitiyor");
    let all = contracts::load(root)?;
    let mut names = cfg.assets.clone();
    for (id, name) in &mut names {
        if is_commodity(id) {
            let picked = contracts::select(&all, id, cfg.contract_target)
                .with_context(|| format!("{id}: kontrat yok"))?;
            *name = format!("{name} ({})", picked.contract);
        }
    }
    let bytes = serde_json::to_vec(&weeks(&cfg, &names, closes)?)?;
    let path = root.join(INPUT);
    fs::create_dir_all(path.parent().context("klasör")?)?;
    store(&path, &bytes)?;
    Ok(sha256_hex(&bytes))
}

fn is_commodity(id: &str) -> bool {
    contracts::CODES.contains(&id)
}

fn weeks(
    cfg: &Config,
    names: &BTreeMap<String, String>,
    closes: &BTreeMap<String, Closes>,
) -> Result<Vec<Week>> {
    ensure!(
        names.keys().eq(closes.keys()),
        "kapanış serileri {CONFIG} içindeki varlıklarla aynı olmalı"
    );
    let mut p0 = BTreeMap::new();
    for (id, series) in closes {
        let value = if is_commodity(id) {
            0.5
        } else {
            up_rate(series, cfg.first_monday).with_context(|| id.clone())?
        };
        p0.insert(id, value);
    }
    let mut out = Vec::new();
    let mut monday = cfg.first_monday;
    while monday <= cfg.last_monday {
        let iso = monday.iso_week_date();
        let mut week = Week {
            week: format!("{}-W{:02}", iso.year(), iso.week()),
            assets: Vec::new(),
            missing: BTreeMap::new(),
        };
        for (id, series) in closes {
            match window(series, monday)? {
                Ok((history, end_date)) => week.assets.push(AssetInput {
                    id: id.clone(),
                    name: names[id].clone(),
                    base_date: history[CLOSES - 1].0,
                    end_date,
                    p0: p0[id],
                    closes: history,
                }),
                Err(reason) => {
                    week.missing.insert(id.clone(), reason.to_owned());
                }
            }
        }
        out.push(week);
        monday = monday.checked_add(7.days())?;
    }
    Ok(out)
}

type Window = (Vec<(Date, f64)>, Date);

/// Pazartesiden önceki son 61 kapanış ve haftanın son seansı; yoksa nedeni.
/// Hedef haftadan yalnız seans tarihi alınır, fiyat alınmaz.
fn window(series: &Closes, monday: Date) -> Result<Result<Window, &'static str>> {
    let friday = monday.checked_add(4.days())?;
    let Some((&end, _)) = series.range(monday..=friday).next_back() else {
        return Ok(Err("hedef haftada seans yok"));
    };
    let mut history: Vec<_> = series
        .range(..monday)
        .rev()
        .take(CLOSES)
        .map(|(day, close)| (*day, *close))
        .collect();
    if history.len() < CLOSES {
        return Ok(Err("61 kapanış yok"));
    }
    if history[0].0 < monday.checked_sub(7.days())? {
        return Ok(Err("önceki haftada seans yok"));
    }
    if history.iter().any(|(_, close)| *close <= 0.0) {
        return Ok(Err("fiyat sıfır veya negatif"));
    }
    history.reverse();
    Ok(Ok((history, end)))
}

/// `before` öncesinde biten haftalardan `(yükselen + 1) / (hafta + 2)`.
fn up_rate(series: &Closes, before: Date) -> Result<f64> {
    let mut last = BTreeMap::new();
    for (day, close) in series.range(..before) {
        let offset = i64::from(day.weekday().to_monday_zero_offset());
        last.insert(day.checked_sub(offset.days())?, *close);
    }
    let (mut up, mut n) = (0, 0);
    for ((a, base), (b, end)) in last.iter().zip(last.iter().skip(1)) {
        if (*b - *a).get_days() == 7 {
            n += 1;
            up += usize::from(end > base);
        }
    }
    ensure!(n >= MIN_WEEKS, "p0 için yalnız {n} hafta var");
    Ok((up + 1) as f64 / (n + 2) as f64)
}

/// Çıktının bir satırı. Hiç varlığı olmayan haftada istek ve yanıt alanları boştur.
#[derive(Serialize, Deserialize)]
struct Row {
    week: String,
    config_sha256: String,
    input_sha256: String,
    build_info: String,
    finished_at: Timestamp,
    missing: BTreeMap<String, String>,
    request_sha256: Option<String>,
    response_sha256: Option<String>,
    /// Yanıt gövdesi kimlik ve süre taşıdığından tekrar denetimi yalnız metne bakar.
    content_sha256: Option<String>,
    response: Option<String>,
    p: Option<BTreeMap<String, f64>>,
    error: Option<String>,
}

/// Bütün haftaları sorar; yarım kalan çıktı dosyası kaldığı yerden sürer. Yeni satır sayısı.
pub fn replay(root: &Path, server_url: &str, out: &Path) -> Result<usize> {
    run(root, server_url, out, false)
}

/// Tekrar denetimi: istek içeren ilk `repeat_prompts` hafta ayrı bir dosyaya yeniden sorulur.
pub fn repeat(root: &Path, server_url: &str, out: &Path) -> Result<usize> {
    run(root, server_url, out, true)
}

fn run(root: &Path, server_url: &str, out: &Path, repeat: bool) -> Result<usize> {
    let (cfg, config_sha256) = config(root)?;
    ensure!(
        !cfg.llama_cpp_commit.is_empty() && !cfg.gpu.is_empty(),
        "{CONFIG}: `llama_cpp_commit` ve `gpu` çalıştırmadan önce doldurulmalı"
    );
    ensure!(
        cfg.model_sha256.len() == 64 && cfg.model_commit.len() == 40,
        "{CONFIG}: model özeti veya commit'i eksik"
    );
    let input = fs::read(root.join(INPUT)).context(INPUT)?;
    let input_sha256 = sha256_hex(&input);
    let mut weeks: Vec<Week> = serde_json::from_slice(&input).context(INPUT)?;
    if repeat {
        weeks.retain(|w| !w.assets.is_empty());
        weeks.truncate(cfg.repeat_prompts);
    }

    let http = Client::builder()
        .timeout(Duration::from_secs(900))
        .redirect(redirect::Policy::none())
        .retry(retry::never())
        .build()?;
    let build_info = server_build(&http, server_url, &cfg)?;

    let mut file = OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .open(out)
        .with_context(|| out.display().to_string())?;
    file.try_lock().context("çıktı dosyası kullanımda")?;
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    // Yarım kalmış son satır yeniden sorulur.
    let whole = text.rfind('\n').map_or(0, |i| i + 1);
    file.set_len(whole as u64)?;
    let done = rows(&text[..whole]).with_context(|| out.display().to_string())?;
    for row in done.values() {
        ensure!(
            row.config_sha256 == config_sha256
                && row.input_sha256 == input_sha256
                && row.build_info == build_info,
            "{}: {} başka yapılandırma, girdi veya sunucuyla üretilmiş",
            out.display(),
            row.week
        );
    }

    let mut added = 0;
    for week in weeks {
        if done.contains_key(&week.week) {
            continue;
        }
        let mut row = Row {
            week: week.week,
            config_sha256: config_sha256.clone(),
            input_sha256: input_sha256.clone(),
            build_info: build_info.clone(),
            finished_at: Timestamp::now(),
            missing: week.missing,
            request_sha256: None,
            response_sha256: None,
            content_sha256: None,
            response: None,
            p: None,
            error: None,
        };
        if !week.assets.is_empty() {
            ask(&http, server_url, &cfg, &week.assets, &mut row)
                .with_context(|| row.week.clone())?;
        }
        let line = serde_json::to_string(&row)? + "\n";
        file.write_all(line.as_bytes())?;
        file.sync_all()?;
        added += 1;
    }
    Ok(added)
}

/// Çalışan sunucunun yapılandırmadaki `llama.cpp` commit'inden derlendiğini doğrular.
/// `build_info` biçimi: `b<numara>-<kısa commit>`.
fn server_build(http: &Client, url: &str, cfg: &Config) -> Result<String> {
    let props: Value = http
        .get(format!("{url}/props"))
        .send()?
        .error_for_status()?
        .json()?;
    let build = props["build_info"].as_str().context("build_info yok")?;
    let commit = build.rsplit('-').next().unwrap_or_default();
    ensure!(
        commit.len() >= 7 && cfg.llama_cpp_commit.starts_with(commit),
        "sunucu {build}, yapılandırma {}",
        cfg.llama_cpp_commit
    );
    let model = props["model_path"].as_str().context("model_path yok")?;
    ensure!(
        Path::new(model).file_name() == Some(cfg.model_file.as_ref()),
        "sunucuda başka model var: {model}"
    );
    Ok(build.to_owned())
}

/// Sunucu hatası satır yazdırmadan durdurur; geçersiz yanıt ise satıra işlenir ve
/// yeniden sorulmaz, çünkü aynı istek aynı yanıtı verir.
fn ask(http: &Client, url: &str, cfg: &Config, assets: &[AssetInput], row: &mut Row) -> Result<()> {
    let body = serde_json::to_vec(&json!({
        "model": cfg.model_file,
        "messages": [
            {"role": "system", "content": cfg.system},
            {"role": "user", "content": prompt(&row.week, assets)},
        ],
        "temperature": cfg.temperature,
        "seed": cfg.seed,
        "max_tokens": cfg.max_tokens,
        "stream": false,
        "cache_prompt": false,
        "chat_template_kwargs": {"enable_thinking": cfg.enable_thinking},
    }))?;
    row.request_sha256 = Some(sha256_hex(&body));
    let response = http
        .post(format!("{url}/v1/chat/completions"))
        .header("content-type", "application/json")
        .body(body)
        .send()?;
    let status = response.status();
    let text = response.text()?;
    if status != 200 {
        bail!(
            "HTTP {status}: {}",
            text.chars().take(500).collect::<String>()
        );
    }
    row.response_sha256 = Some(sha256_hex(text.as_bytes()));
    let json: Value = serde_json::from_str(&text).context("sunucu yanıtı JSON değil")?;
    let choice = &json["choices"][0];
    let content = choice["message"]["content"]
        .as_str()
        .context("yanıtta içerik yok")?;
    row.content_sha256 = Some(sha256_hex(content.as_bytes()));
    let ids: Vec<_> = assets.iter().map(|a| a.id.clone()).collect();
    let answer = if choice["finish_reason"] == "stop" {
        parse(content.rsplit("</think>").next().unwrap_or(content), &ids)
    } else {
        Err(anyhow::anyhow!(
            "yanıt tamamlanmadı: {}",
            choice["finish_reason"]
        ))
    };
    match answer {
        Ok(p) => row.p = Some(p),
        Err(e) => row.error = Some(format!("{e:#}")),
    }
    row.response = Some(text);
    row.finished_at = Timestamp::now();
    Ok(())
}

fn rows(text: &str) -> Result<HashMap<String, Row>> {
    let mut out = HashMap::new();
    for line in text.lines() {
        let row: Row = serde_json::from_str(line)?;
        let week = row.week.clone();
        ensure!(
            out.insert(week.clone(), row).is_none(),
            "{week} yineleniyor"
        );
    }
    Ok(out)
}

#[derive(Debug, PartialEq)]
pub struct Comparison {
    /// Karşılaştırılan istem sayısı.
    pub prompts: usize,
    /// Yanıt metni harfi harfine aynı olmayan haftalar.
    pub different: Vec<String>,
    /// İkisi de geçerli olan yanıtlarda en büyük olasılık farkı.
    pub max_diff: f64,
}

/// `b` içindeki her istemi `a` içindeki aynı istemle karşılaştırır.
pub fn compare(a: &Path, b: &Path) -> Result<Comparison> {
    let load = |path: &Path| -> Result<_> {
        rows(&fs::read_to_string(path)?).with_context(|| path.display().to_string())
    };
    let (a, b) = (load(a)?, load(b)?);
    let mut out = Comparison {
        prompts: 0,
        different: Vec::new(),
        max_diff: 0.0,
    };
    for (week, second) in b.iter().filter(|(_, row)| row.request_sha256.is_some()) {
        let first = a
            .get(week)
            .with_context(|| format!("{week} ilk dosyada yok"))?;
        ensure!(
            first.request_sha256 == second.request_sha256,
            "{week}: istekler aynı değil"
        );
        out.prompts += 1;
        if first.content_sha256 != second.content_sha256 {
            out.different.push(week.clone());
        }
        if let (Some(p), Some(q)) = (&first.p, &second.p) {
            for (id, p) in p {
                out.max_diff = out.max_diff.max((p - q[id]).abs());
            }
        }
    }
    ensure!(out.prompts > 0, "karşılaştırılacak istem yok");
    out.different.sort();
    Ok(out)
}

/// Modelin Brier değeri, kıyasın Brier değeri, modelin yönü doğru mu.
type Scored = (f64, f64, bool);

/// Yeniden oynatmanın puanı. Endekste aynı tarihten önce eğitilmiş `price` modeli,
/// emtiada 0,50 ile karşılaştırılır. `closes`, girdideki kapanışlarla aynı olmalıdır.
pub fn score(root: &Path, out: &Path, closes: &BTreeMap<String, Closes>) -> Result<Value> {
    let (cfg, _) = config(root)?;
    let input: Vec<Week> = serde_json::from_slice(&fs::read(root.join(INPUT))?)?;
    let answers = rows(&fs::read_to_string(out)?)?;
    let mut reference = BTreeMap::new();
    for (id, series) in closes.iter().filter(|(id, _)| !is_commodity(id)) {
        reference.insert(id, weekly::frozen_price(series, cfg.first_monday)?);
    }
    let mut groups: BTreeMap<&str, Vec<Vec<Scored>>> = BTreeMap::new();
    for group in ["index", "commodity"] {
        groups.insert(group, vec![Vec::new(); input.len()]);
    }
    let (mut invalid, mut missing) = (0, 0);
    for (n, week) in input.iter().enumerate() {
        missing += week.missing.len();
        let row = answers
            .get(&week.week)
            .with_context(|| format!("{}: yanıt satırı yok", week.week))?;
        let Some(p) = &row.p else {
            invalid += usize::from(!week.assets.is_empty());
            continue;
        };
        let monday = cfg.first_monday.checked_add((7 * n as i64).days())?;
        for a in &week.assets {
            let (day, base) = *a.closes.last().context("kapanış yok")?;
            let series = &closes[&a.id];
            ensure!(
                series.get(&day) == Some(&base),
                "{}: {day} kapanışı değişmiş",
                a.id
            );
            let y = series[&a.end_date] > base;
            let (group, other) = match reference.get(&a.id) {
                Some(r) => ("index", *r.get(&monday).context("kıyas tahmini yok")?),
                None => ("commodity", 0.5),
            };
            let cell = (
                brier(p[&a.id], y),
                brier(other, y),
                direction_ok(p[&a.id], y),
            );
            groups.get_mut(group).context("grup")?[n].push(cell);
        }
    }
    let summary = |weeks: &Vec<Vec<Scored>>| {
        let all: Vec<_> = weeks.iter().flatten().collect();
        let n = all.len() as f64;
        let diff: Vec<Option<f64>> = weeks
            .iter()
            .map(|w| {
                let sum: f64 = w.iter().map(|c| c.1 - c.0).sum();
                (!w.is_empty()).then(|| sum / w.len() as f64)
            })
            .collect();
        let h = hac(&diff, 4);
        json!({
            "n": all.len(),
            "brier": all.iter().map(|c| c.0).sum::<f64>() / n,
            "brier_reference": all.iter().map(|c| c.1).sum::<f64>() / n,
            "direction_ok": all.iter().filter(|c| c.2).count(),
            "difference": {"weeks": h.weeks, "mean": h.mean, "t": h.t, "p": h.p},
        })
    };
    Ok(json!({
        "model": cfg.model_file, "weeks": input.len(), "invalid_weeks": invalid,
        "missing_cells": missing, "p0_index_reference": "price",
        "index": summary(&groups["index"]), "commodity": summary(&groups["commodity"]),
        "answers_sha256": sha256_hex(&fs::read(out)?),
    }))
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader},
        net::TcpListener,
        path::PathBuf,
        sync::{Arc, Mutex},
        thread,
    };

    use jiff::civil::date;
    use tempfile::TempDir;

    use super::*;

    const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

    fn test_config() -> Value {
        let mut cfg: Value =
            serde_json::from_str(include_str!("../../../configs/qwen-replay.json")).unwrap();
        cfg["llama_cpp_commit"] = COMMIT.into();
        cfg["gpu"] = "RTX PRO 6000".into();
        cfg["last_monday"] = "2025-06-23".into();
        cfg["assets"] = json!({"GC": "Gold futures", "SP500": "S&P 500 index"});
        cfg
    }

    /// Hafta içi her gün; tek sayılı haftalar yükselir.
    fn series(from: Date, to: Date) -> Closes {
        let mut out = Closes::new();
        let mut day = from;
        while day <= to {
            if day.weekday().to_monday_zero_offset() < 5 {
                out.insert(day, 100.0 + f64::from(day.iso_week_date().week() % 2));
            }
            day = day.tomorrow().unwrap();
        }
        out
    }

    fn closes() -> BTreeMap<String, Closes> {
        let end = date(2025, 6, 27);
        BTreeMap::from([
            // 61. kapanış 9 Haziran haftasından önce tamamlanır.
            ("GC".to_owned(), series(date(2025, 3, 14), end)),
            ("SP500".to_owned(), series(date(2023, 1, 2), end)),
        ])
    }

    fn build(cfg: &Value, closes: &BTreeMap<String, Closes>) -> Result<Vec<Week>> {
        let cfg: Config = serde_json::from_value(cfg.clone()).unwrap();
        weeks(&cfg, &cfg.assets, closes)
    }

    fn root() -> (TempDir, PathBuf) {
        let dir = TempDir::new().unwrap();
        for sub in ["configs", "artifacts/qwen"] {
            fs::create_dir_all(dir.path().join(sub)).unwrap();
        }
        let cfg = test_config();
        fs::write(dir.path().join(CONFIG), cfg.to_string()).unwrap();
        let mut weeks = build(&cfg, &closes()).unwrap();
        // Hiç varlığı olmayan hafta da çıktıda görünmelidir.
        weeks[2].assets.clear();
        fs::write(dir.path().join(INPUT), serde_json::to_vec(&weeks).unwrap()).unwrap();
        let out = dir.path().join("out.jsonl");
        (dir, out)
    }

    struct Mock {
        url: String,
        seen: Arc<Mutex<Vec<Value>>>,
    }

    /// `reply` istek numarasını ve istenen kimlikleri alır; durum ve içerik döndürür.
    fn serve(reply: impl Fn(usize, &[&str]) -> (u16, String) + Send + 'static) -> Mock {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(&stream);
                let (mut first, mut length) = (String::new(), 0);
                reader.read_line(&mut first).unwrap();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let (status, body) = if first.starts_with("GET /props ") {
                    let props = json!({
                        "build_info": "b7000-0123456",
                        "model_path": "/models/Qwen3-32B-Q4_K_M.gguf",
                    });
                    (200, props.to_string())
                } else {
                    assert!(first.starts_with("POST /v1/chat/completions "));
                    let request: Value = serde_json::from_slice(&body).unwrap();
                    let text = request["messages"][1]["content"].as_str().unwrap();
                    let ids: Vec<_> = text
                        .lines()
                        .filter_map(|l| l.strip_prefix("id: "))
                        .collect();
                    let n = log.lock().unwrap().len();
                    let (status, content) = reply(n, &ids);
                    log.lock().unwrap().push(request.clone());
                    let response = json!({"id": n, "choices": [
                        {"finish_reason": "stop", "message": {"content": content}}
                    ]});
                    (status, response.to_string())
                };
                write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        Mock { url, seen }
    }

    fn answer(ids: &[&str], p: f64) -> String {
        let p: BTreeMap<_, _> = ids.iter().map(|id| (*id, p)).collect();
        format!("<think>\n{{}}\n</think>\n{}", json!(p))
    }

    #[test]
    fn schedule_has_82_weeks() {
        let mut cfg = test_config();
        cfg["last_monday"] = "2026-12-21".into();
        let weeks = build(&cfg, &closes()).unwrap();
        assert_eq!(weeks.len(), 82);
        assert_eq!(weeks[0].week, "2025-W23");
        assert_eq!(weeks[81].week, "2026-W52");
        assert_eq!(weeks[81].missing["GC"], "hedef haftada seans yok");
    }

    #[test]
    fn input_uses_only_closes_before_the_target_week() {
        let mut data = closes();
        // 20 Haziran cuma tatil: bitiş perşembeye, sonraki haftanın bazı da perşembeye kayar.
        for series in data.values_mut() {
            series.remove(&date(2025, 6, 20));
        }
        let weeks = build(&test_config(), &data).unwrap();
        assert_eq!(weeks[0].missing["GC"], "61 kapanış yok");
        assert!(weeks[1].missing.is_empty());
        let gold = &weeks[2].assets[0];
        assert_eq!((gold.id.as_str(), gold.p0), ("GC", 0.5));
        assert_eq!(gold.base_date, date(2025, 6, 13));
        assert_eq!(gold.end_date, date(2025, 6, 19));
        assert_eq!(gold.closes.len(), CLOSES);
        assert_eq!(gold.closes[CLOSES - 1].0, gold.base_date);
        assert_eq!(weeks[3].assets[0].base_date, date(2025, 6, 19));

        let mut changed = data.clone();
        for series in changed.values_mut() {
            for (_, close) in series.range_mut(date(2025, 6, 23)..) {
                *close *= 2.0;
            }
        }
        assert_eq!(build(&test_config(), &changed).unwrap(), weeks);

        data.remove("GC");
        assert!(build(&test_config(), &data).is_err());
    }

    #[test]
    fn index_p0_counts_weeks_before_the_first_target() {
        // 3 Haziran 2024 – 30 Mayıs 2025: 52 hafta, 51 değişim; bir hafta eksik.
        let short = series(date(2024, 6, 3), date(2025, 6, 27));
        assert!(up_rate(&short, date(2025, 6, 2)).is_err());
        // 53 hafta: W22 (çift) ile başlar, 26 tek hafta yükselir.
        let enough = series(date(2024, 5, 27), date(2025, 6, 27));
        let p0 = up_rate(&enough, date(2025, 6, 2)).unwrap();
        assert_eq!(p0, 27.0 / 54.0);
    }

    #[test]
    fn replay_resumes_after_a_server_error_and_a_torn_line() {
        let (root, out) = root();
        let broken = serve(|n, ids| match n {
            0 => (200, answer(ids, 0.6)),
            _ => (500, String::new()),
        });
        assert!(replay(root.path(), &broken.url, &out).is_err());
        let mut file = OpenOptions::new().append(true).open(&out).unwrap();
        file.write_all(b"{\"week\":\"2025-W24\"").unwrap();

        let mock = serve(|n, ids| match n {
            0 => (200, "bilmiyorum".into()),
            _ => (200, answer(ids, 0.6)),
        });
        assert_eq!(replay(root.path(), &mock.url, &out).unwrap(), 3);
        assert_eq!(replay(root.path(), &mock.url, &out).unwrap(), 0);
        let seen = mock.seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0]["temperature"], 0.0);
        assert_eq!(seen[0]["seed"], 42);

        let rows = rows(&fs::read_to_string(&out).unwrap()).unwrap();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows["2025-W23"].p.as_ref().unwrap()["SP500"], 0.6);
        assert_eq!(rows["2025-W23"].missing["GC"], "61 kapanış yok");
        assert!(rows["2025-W24"].p.is_none() && rows["2025-W24"].error.is_some());
        assert!(rows["2025-W25"].request_sha256.is_none());
        let last = &rows["2025-W26"];
        let response = last.response.as_ref().unwrap();
        assert_eq!(last.response_sha256, Some(sha256_hex(response.as_bytes())));
        assert_eq!(
            last.request_sha256,
            Some(sha256_hex(&serde_json::to_vec(&seen[1]).unwrap()))
        );
    }

    #[test]
    fn replay_refuses_unfilled_config_other_server_and_changed_input() {
        let (root, out) = root();
        let mock = serve(|_, ids| (200, answer(ids, 0.6)));
        let with = |field: &str, value: &str| {
            let mut cfg = test_config();
            cfg[field] = value.into();
            fs::write(root.path().join(CONFIG), cfg.to_string()).unwrap();
            replay(root.path(), &mock.url, &out)
        };
        assert!(with("llama_cpp_commit", "").is_err());
        assert!(with("gpu", "").is_err());
        assert!(with("llama_cpp_commit", &COMMIT.replace('0', "f")).is_err());
        assert!(with("model_file", "baska.gguf").is_err());
        assert!(mock.seen.lock().unwrap().is_empty());
        assert_eq!(with("gpu", "RTX PRO 6000").unwrap(), 4);

        let path = root.path().join(INPUT);
        let changed = fs::read_to_string(&path).unwrap() + "\n";
        fs::write(&path, changed).unwrap();
        assert!(replay(root.path(), &mock.url, &out).is_err());
    }

    #[test]
    fn repeat_check_compares_answer_text() {
        let (root, out) = root();
        let second = root.path().join("repeat.jsonl");
        let mock = serve(|n, ids| (200, answer(ids, if n == 4 { 0.7 } else { 0.6 })));
        replay(root.path(), &mock.url, &out).unwrap();
        assert_eq!(repeat(root.path(), &mock.url, &second).unwrap(), 3);
        let result = compare(&out, &second).unwrap();
        assert_eq!(result.prompts, 3);
        assert_eq!(result.different, ["2025-W24"]);
        assert!((result.max_diff - 0.1).abs() < 1e-12);
        assert!(compare(&second, &out).is_ok());
    }

    #[test]
    fn score_uses_weekly_direction_and_rejects_changed_prices() {
        let (root, out) = root();
        let mut data = closes();
        data.insert("SP500".into(), series(date(2020, 6, 1), date(2025, 6, 27)));
        for series in data.values_mut() {
            for (day, close) in series.iter_mut() {
                *close += f64::from(day.day_of_year() * 37 % 17) / 100.0;
            }
        }
        let weeks = build(&test_config(), &data).unwrap();
        fs::write(root.path().join(INPUT), serde_json::to_vec(&weeks).unwrap()).unwrap();
        let mock = serve(|_, ids| (200, answer(ids, 0.6)));
        replay(root.path(), &mock.url, &out).unwrap();
        let got = score(root.path(), &out, &data).unwrap();
        // Altın: 24, 25 ve 26. haftalar; yalnız 25. hafta (tek) yükselir.
        let gold = &got["commodity"];
        assert_eq!((&gold["n"], &gold["direction_ok"]), (&json!(3), &json!(1)));
        let brier = gold["brier"].as_f64().unwrap();
        assert!((brier - (0.16 + 2.0 * 0.36) / 3.0).abs() < 1e-12);
        assert_eq!(gold["brier_reference"], 0.25);
        assert_eq!(got["index"]["n"], 4);
        assert_eq!(got["missing_cells"], 1);

        *data
            .get_mut("GC")
            .unwrap()
            .get_mut(&date(2025, 6, 13))
            .unwrap() += 1.0;
        assert!(score(root.path(), &out, &data).is_err());
    }
}
