//! AI paneli: haftada bir kilitlenen ortak istem ve model başına en fazla üç deneme.
//! Bütün denemeler `private/llm/<hafta>/<yuva>/<n>.json` altında kalır. İstem İngilizcedir.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::{self, Write as _},
    fs::{self, File},
    io::{ErrorKind, Write as _},
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use jiff::{Timestamp, civil::Date};
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{Error, MapAccess, Visitor},
};
use serde_json::Value;

use crate::ledger::sha256_hex;

pub const CONFIG: &str = "configs/llm-panel.json";
const DIR: &str = "private/llm";
const ATTEMPTS: usize = 3;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AssetInput {
    pub id: String,
    pub name: String,
    pub base_date: Date,
    pub end_date: Date,
    pub p0: f64,
    /// Son 61 kapanış, eskiden yeniye.
    pub closes: Vec<(Date, f64)>,
}

/// En fazla dört ondalık; Yahoo'nun `f32` artıkları atılır, fiyat adımları korunur.
fn decimal(x: f64) -> String {
    let text = format!("{x:.4}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Aynı girdiye her zaman aynı metni üretir.
pub fn prompt(week: &str, assets: &[AssetInput]) -> String {
    let mut out = format!(
        "Forecast week: {week}\n\n\
         For each of the {} assets below, estimate the probability that its close on end_date \
         is strictly higher than its close on base_date. An equal close counts as not higher. \
         p0 is the reference probability used for scoring. Closes are daily, oldest first.\n",
        assets.len()
    );
    for a in assets {
        write!(
            out,
            "\nid: {}\nname: {}\nbase_date: {}\nend_date: {}\np0: {}\ncloses:",
            a.id,
            a.name,
            a.base_date,
            a.end_date,
            decimal(a.p0)
        )
        .expect("metne yazma");
        for (day, close) in &a.closes {
            write!(out, "\n{day} {}", decimal(*close)).expect("metne yazma");
        }
        out.push('\n');
    }
    let ids: Vec<_> = assets.iter().map(|a| format!("\"{}\": p", a.id)).collect();
    write!(
        out,
        "\nReply with ONLY one JSON object, no other text. Use every id exactly once and replace \
         each p with a number from 0.01 to 0.99:\n{{{}}}\n",
        ids.join(", ")
    )
    .expect("metne yazma");
    out
}

#[derive(Deserialize)]
struct Config {
    timeout_seconds: u64,
    slots: BTreeMap<String, Slot>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Slot {
    pub provider: String,
    pub model: String,
    pub argv: Vec<String>,
}

impl Slot {
    /// Kayıtlı komutun aynısı; yalnız model değişir.
    pub fn successor(root: &Path, slot: &str, provider: &str, model: &str) -> Result<Self> {
        let mut out = config(root)?.slot(slot)?;
        let at = out.argv.iter().position(|a| a == "--model");
        let name = at.and_then(|i| out.argv.get_mut(i + 1));
        *name.context("komutta `--model` yok")? = format!("{provider}/{model}");
        (out.provider, out.model) = (provider.to_owned(), model.to_owned());
        Ok(out)
    }
    /// `--mode json` çıktısında son asistan iletisinin metni; başka modele geçilmişse hata.
    /// Bu bayrak yoksa çıktının kendisi yanıttır.
    fn answer_text(&self, raw: &str) -> Result<String> {
        if !self.argv.windows(2).any(|w| w == ["--mode", "json"]) {
            return Ok(raw.to_owned());
        }
        let message = raw
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .rfind(|e| e["type"] == "message_end" && e["message"]["role"] == "assistant")
            .context("çıktıda asistan iletisi yok")?["message"]
            .take();
        ensure!(
            message["provider"] == *self.provider && message["model"] == *self.model,
            "yanıt başka modelden: {}/{}",
            message["provider"],
            message["model"]
        );
        ensure!(
            message["stopReason"] == "stop",
            "yanıt tamamlanmadı: {}",
            message["stopReason"]
        );
        let parts = message["content"].as_array().context("içerik yok")?;
        Ok(parts.iter().filter_map(|p| p["text"].as_str()).collect())
    }
}

impl Config {
    fn slot(&self, name: &str) -> Result<Slot> {
        let slot = self.slots.get(name).cloned();
        slot.with_context(|| format!("{CONFIG}: `{name}` yok"))
    }
}

fn config(root: &Path) -> Result<Config> {
    serde_json::from_slice(&fs::read(root.join(CONFIG))?).context(CONFIG)
}

#[derive(Debug, PartialEq)]
pub struct Answer {
    pub model: String,
    pub p: BTreeMap<String, f64>,
    /// O ana kadarki her deneme kaydının SHA-256 özeti, sırayla.
    pub attempts: Vec<String>,
}

/// Çağrıdan önce `finished_at` boş olarak yazılır; süreç ölürse kayıt öyle kalır.
#[derive(Serialize, Deserialize)]
struct Attempt {
    model: String,
    argv: Vec<String>,
    request_sha256: String,
    started_at: Timestamp,
    finished_at: Option<Timestamp>,
    raw: Option<String>,
    error: Option<String>,
    p: Option<BTreeMap<String, f64>>,
}

/// Komut, istem ve süre sınırı → ham çıktı.
pub type Runner<'a> = dyn Fn(&[String], &str, Duration) -> Result<Vec<u8>> + 'a;

/// Yanıtsız denemeden sonra aynı çalışmada yeniden denemeden önceki bekleme.
pub const RETRY_PAUSE: Duration = Duration::from_secs(60);

#[derive(Clone, Copy)]
pub struct Question<'a> {
    pub week: &'a str,
    pub slot: &'a str,
    /// `model_change` ile gelen halef model.
    pub successor: Option<&'a Slot>,
    pub prompt: &'a str,
    pub ids: &'a [String],
    /// Yanıt hiç gelmediğinde: `None` ise kalan denemeler sonraki çalışmaya saklanır,
    /// değilse bu kadar beklenip yeniden denenir (sonraki çalışma yoktur).
    pub retry: Option<Duration>,
}

/// İlk geçerli yanıt bağlayıcıdır; hafta ve yuva başına en fazla üç deneme yapılır.
/// `Ok(None)`: üç deneme de bitti.
pub fn ask(root: &Path, question: &Question<'_>, runner: &Runner<'_>) -> Result<Option<Answer>> {
    let &Question {
        week,
        slot,
        successor,
        prompt,
        ids,
        retry,
    } = question;
    let config = config(root)?;
    let cfg = match successor {
        Some(s) => s.clone(),
        None => config.slot(slot)?,
    };
    let dir = private_dir(root, &[week, slot])?;
    let lock = File::create(dir.join(".lock"))?;
    lock.lock()?;

    let request_sha256 = sha256_hex(prompt.as_bytes());
    let mut attempts = Vec::new();
    for n in 1..=ATTEMPTS {
        let path = dir.join(format!("{n}.json"));
        let mut unanswered = false;
        let (attempt, bytes) = match fs::read(&path) {
            Ok(bytes) => {
                let attempt: Attempt =
                    serde_json::from_slice(&bytes).with_context(|| path.display().to_string())?;
                ensure!(
                    attempt.request_sha256 == request_sha256,
                    "{}: bu hafta başka bir istem sorulmuş",
                    path.display()
                );
                (attempt, bytes)
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {
                let mut attempt = Attempt {
                    model: cfg.model.clone(),
                    argv: cfg.argv.clone(),
                    request_sha256: request_sha256.clone(),
                    started_at: Timestamp::now(),
                    finished_at: None,
                    raw: None,
                    error: None,
                    p: None,
                };
                store(&path, &serde_json::to_vec(&attempt)?)?;
                let timeout = Duration::from_secs(config.timeout_seconds);
                let result = runner(&cfg.argv, prompt, timeout).and_then(|raw| {
                    let raw = attempt
                        .raw
                        .insert(String::from_utf8_lossy(&raw).into_owned());
                    cfg.answer_text(raw)
                });
                unanswered = result.is_err();
                let result = result.and_then(|text| parse(&text, ids));
                match result {
                    Ok(p) => attempt.p = Some(p),
                    Err(e) => attempt.error = Some(format!("{e:#}")),
                }
                attempt.finished_at = Some(Timestamp::now());
                let bytes = serde_json::to_vec(&attempt)?;
                store(&path, &bytes)?;
                (attempt, bytes)
            }
            Err(e) => return Err(e).with_context(|| path.display().to_string()),
        };
        attempts.push(sha256_hex(&bytes));
        if let Some(p) = attempt.p {
            return Ok(Some(Answer {
                model: attempt.model,
                p,
                attempts,
            }));
        }
        if unanswered && n < ATTEMPTS {
            let error = attempt.error.unwrap_or_default();
            let Some(pause) = retry else {
                bail!("{n}. deneme yanıtsız: {error}");
            };
            eprintln!("UYARI {slot}: {n}. deneme yanıtsız: {error}");
            thread::sleep(pause);
        }
    }
    Ok(None)
}

/// Haftanın istemini bir kez yazar; varsa saklanan metni döndürür.
pub fn lock_prompt(root: &Path, week: &str, text: &str) -> Result<String> {
    let dir = private_dir(root, &[week])?;
    let lock = File::create(dir.join(".lock"))?;
    lock.lock()?;
    let path = dir.join("prompt.txt");
    if !path.exists() {
        store(&path, text.as_bytes())?;
    }
    Ok(fs::read_to_string(path)?)
}

/// Komutu boş bir geçici klasörde çalıştırır; istem standart girdiden verilir.
pub fn run_command(argv: &[String], prompt: &str, timeout: Duration) -> Result<Vec<u8>> {
    let base = std::env::temp_dir().join(format!("llm-{:016x}", rand::random::<u64>()));
    fs::DirBuilder::new().mode(0o700).create(&base)?;
    let result = run_in(&base, argv, prompt, timeout);
    fs::remove_dir_all(&base)?;
    result
}

fn run_in(base: &Path, argv: &[String], prompt: &str, timeout: Duration) -> Result<Vec<u8>> {
    let (program, args) = argv.split_first().context("komut boş")?;
    let cwd = base.join("run");
    let [input, out, err] = ["in", "out", "err"].map(|name| base.join(name));
    fs::create_dir(&cwd)?;
    fs::write(&input, prompt)?;
    let mut child = Command::new(program)
        .args(args)
        .current_dir(&cwd)
        .env("PWD", &cwd)
        .stdin(File::open(&input)?)
        .stdout(File::create(&out)?)
        .stderr(File::create(&err)?)
        .spawn()
        .with_context(|| program.clone())?;
    let end = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= end {
            child.kill()?;
            child.wait()?;
            bail!("{program}: {} saniyede bitmedi", timeout.as_secs());
        }
        thread::sleep(Duration::from_millis(50));
    };
    let stdout = fs::read(&out)?;
    if !status.success() {
        let tail = |bytes: &[u8]| {
            String::from_utf8_lossy(&bytes[bytes.len().saturating_sub(2000)..]).into_owned()
        };
        bail!(
            "{program}: {status}\nstderr: {}\nstdout: {}",
            tail(&fs::read(&err)?),
            tail(&stdout)
        );
    }
    Ok(stdout)
}

/// Yinelenen anahtarları görebilmek için sıralı çiftler.
struct Pairs(Vec<(String, f64)>);

impl<'de> Deserialize<'de> for Pairs {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Pairs;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("kimlik → olasılık nesnesi")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Pairs, A::Error> {
                let mut seen = BTreeSet::new();
                let mut pairs = Vec::new();
                while let Some((id, p)) = map.next_entry::<String, f64>()? {
                    if !seen.insert(id.clone()) {
                        return Err(A::Error::custom(format!("yinelenen kimlik: {id}")));
                    }
                    pairs.push((id, p));
                }
                Ok(Pairs(pairs))
            }
        }
        d.deserialize_map(V)
    }
}

/// İlk `{` ile son `}` arası tek ve eksiksiz yanıt nesnesi olmalıdır; dışındaki metin atılır.
pub(crate) fn parse(text: &str, ids: &[String]) -> Result<BTreeMap<String, f64>> {
    let object = text
        .find('{')
        .zip(text.rfind('}'))
        .and_then(|(from, to)| text.get(from..=to))
        .context("yanıtta JSON nesnesi yok")?;
    let Pairs(pairs) = serde_json::from_str(object).context("yanıt JSON'u geçersiz")?;
    let p: BTreeMap<_, _> = pairs.into_iter().collect();
    ensure!(
        p.keys().collect::<BTreeSet<_>>() == ids.iter().collect(),
        "yanıttaki kimlikler istenenlerle aynı değil"
    );
    for (id, p) in &p {
        ensure!((0.01..=0.99).contains(p), "{id}: olasılık aralık dışı: {p}");
    }
    Ok(p)
}

/// İkiden az değerde `None`; iki değerde aritmetik ortalama.
pub fn median(p: &[f64]) -> Option<f64> {
    if p.len() < 2 {
        return None;
    }
    let mut p = p.to_vec();
    p.sort_by(f64::total_cmp);
    let mid = p.len() / 2;
    Some(if p.len() % 2 == 1 {
        p[mid]
    } else {
        (p[mid - 1] + p[mid]) / 2.0
    })
}

/// `private/llm/...` klasörünü açar ve her yeni klasörü diske işler.
fn private_dir(root: &Path, parts: &[&str]) -> Result<PathBuf> {
    let mut dir = root.to_owned();
    for part in DIR.split('/').chain(parts.iter().copied()) {
        let parent = File::open(&dir)?;
        dir.push(part);
        match fs::DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => parent.sync_all()?,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e).with_context(|| dir.display().to_string()),
        }
    }
    Ok(dir)
}

pub(crate) fn store(path: &Path, data: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    let mut file = File::create(&tmp)?;
    file.write_all(data)?;
    file.sync_all()?;
    fs::rename(&tmp, path)?;
    File::open(path.parent().context("klasör")?)?.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, panic};

    use jiff::civil::date;
    use serde_json::json;
    use tempfile::TempDir;

    use super::*;

    const WEEK: &str = "2027-W01";
    const GOOD: &str = r#"{"a": 0.6, "b": 0.4}"#;

    fn root() -> TempDir {
        let root = TempDir::new().unwrap();
        fs::create_dir(root.path().join("configs")).unwrap();
        fs::write(
            root.path().join(CONFIG),
            include_str!("../../../configs/llm-panel.json"),
        )
        .unwrap();
        root
    }

    fn ids() -> Vec<String> {
        vec!["a".into(), "b".into()]
    }

    fn events(model: &str, stop: &str, text: &str) -> String {
        let message = |stop: &str, text: &str| {
            json!({"type": "message_end", "message": {
                "role": "assistant", "provider": "orcarouter", "model": model, "stopReason": stop,
                "content": [{"type": "thinking", "thinking": "{"}, {"type": "text", "text": text}],
            }})
        };
        format!(
            "{}\n{}\n{}\n{}\n",
            json!({"type": "session"}),
            message("error", ""),
            message(stop, text),
            json!({"type": "agent_end"})
        )
    }

    fn ok(text: &str) -> Result<Vec<u8>> {
        Ok(events("deepseek/deepseek-v4-pro-0813", "stop", text).into_bytes())
    }

    fn question(ids: &[String]) -> Question<'_> {
        Question {
            week: WEEK,
            slot: "llm_deepseek",
            successor: None,
            prompt: "istem",
            ids,
            retry: None,
        }
    }

    /// Sırayla verilen yanıtlarla sorar; sonuç ve yapılan çağrı sayısı.
    fn ask_with(root: &Path, replies: &[&str]) -> (Option<Answer>, usize) {
        let calls = Cell::new(0);
        let runner = |_: &[String], _: &str, _: Duration| {
            let n = calls.get();
            calls.set(n + 1);
            ok(replies[n])
        };
        let answer = ask(root, &question(&ids()), &runner);
        (answer.unwrap(), calls.get())
    }

    fn assets() -> Vec<AssetInput> {
        let asset = |id: &str| AssetInput {
            id: id.into(),
            name: format!("Asset {id}"),
            base_date: date(2026, 12, 31),
            end_date: date(2027, 1, 8),
            p0: 0.5,
            closes: vec![
                (date(2026, 12, 30), 6012.2998046875),
                (date(2026, 12, 31), 6000.0),
            ],
        };
        vec![asset("a"), asset("b")]
    }

    #[test]
    fn prompt_is_stable_and_complete() {
        let text = prompt(WEEK, &assets());
        assert_eq!(text, prompt(WEEK, &assets()));
        assert!(text.contains("\n2026-12-30 6012.2998\n2026-12-31 6000\n"));
        assert!(text.ends_with("{\"a\": p, \"b\": p}\n"));
        let mut other = assets();
        other[1].closes[0].1 += 0.01;
        assert_ne!(text, prompt(WEEK, &other));
    }

    #[test]
    fn first_valid_answer_is_binding() {
        let root = root();
        let (first, calls) = ask_with(root.path(), &["bozuk", GOOD]);
        let first = first.unwrap();
        assert_eq!((calls, first.attempts.len()), (2, 2));
        assert_eq!(first.model, "deepseek/deepseek-v4-pro-0813");
        assert_eq!(first.p["a"], 0.6);
        let (again, calls) = ask_with(root.path(), &[]);
        assert_eq!((again.unwrap(), calls), (first, 0));
    }

    #[test]
    fn three_failures_are_final() {
        let root = root();
        assert_eq!(ask_with(root.path(), &["", "{", "{}"]), (None, 3));
        assert_eq!(ask_with(root.path(), &[]), (None, 0));
        let ids = ids();
        let next_week = Question {
            week: "2027-W02",
            prompt: "x",
            ..question(&ids)
        };
        let other = ask(root.path(), &next_week, &|_, _, _| ok(GOOD));
        assert!(other.unwrap().is_some());
    }

    #[test]
    fn crash_after_claim_counts() {
        let root = root();
        let crash = || {
            panic::catch_unwind(|| {
                ask(root.path(), &question(&ids()), &|_, _, _| {
                    panic!("süreç öldü")
                })
            })
        };
        assert!(crash().is_err());
        assert!(crash().is_err());
        let (answer, calls) = ask_with(root.path(), &["bozuk"]);
        assert_eq!((answer, calls), (None, 1));
    }

    #[test]
    fn an_outage_spends_one_attempt_per_run() {
        let root = root();
        let run = || {
            let quota = |_: &[String], _: &str, _: Duration| bail!("kota doldu");
            ask(root.path(), &question(&ids()), &quota)
        };
        assert!(run().is_err());
        assert!(run().is_err());
        assert_eq!(run().unwrap(), None);
        let path = root.path().join("private/llm/2027-W01/llm_deepseek/3.json");
        let record: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(record["error"], "kota doldu");
        assert_eq!(record["request_sha256"], sha256_hex("istem".as_bytes()));
    }

    #[test]
    fn last_run_retries_an_outage() {
        let root = root();
        let ids = ids();
        let last = Question {
            retry: Some(Duration::ZERO),
            ..question(&ids)
        };
        let calls = Cell::new(0);
        let answer = ask(root.path(), &last, &|_, _, _| {
            calls.set(calls.get() + 1);
            ensure!(calls.get() == 3, "503");
            ok(GOOD)
        });
        assert_eq!(answer.unwrap().unwrap().attempts.len(), 3);
    }

    #[test]
    fn successor_runs_the_same_command_with_its_own_model() {
        let root = root();
        let next = Slot::successor(
            root.path(),
            "llm_deepseek",
            "orcarouter",
            "deepseek/deepseek-v5",
        )
        .unwrap();
        let run = |argv: &[String], _: &str, _: Duration| {
            assert!(argv.contains(&"orcarouter/deepseek/deepseek-v5".to_owned()));
            Ok(events("deepseek/deepseek-v5", "stop", GOOD).into_bytes())
        };
        let ids = ids();
        let changed = Question {
            successor: Some(&next),
            ..question(&ids)
        };
        let answer = ask(root.path(), &changed, &run);
        assert_eq!(answer.unwrap().unwrap().model, "deepseek/deepseek-v5");
    }

    #[test]
    fn a_different_prompt_in_the_same_week_is_an_error() {
        let root = root();
        ask_with(root.path(), &[GOOD]);
        let ids = ids();
        let changed = Question {
            prompt: "başka",
            ..question(&ids)
        };
        let other = ask(root.path(), &changed, &|_, _, _| ok(GOOD));
        assert!(other.is_err());
    }

    #[test]
    fn answers_from_another_model_or_cut_answers_are_invalid() {
        let config: Config =
            serde_json::from_str(include_str!("../../../configs/llm-panel.json")).unwrap();
        let slot = &config.slots["llm_deepseek"];
        let text = |model, stop| slot.answer_text(&events(model, stop, GOOD));
        assert_eq!(text("deepseek/deepseek-v4-pro-0813", "stop").unwrap(), GOOD);
        assert!(text("gpt-6.3-astra", "stop").is_err());
        assert!(text("deepseek/deepseek-v4-pro-0813", "length").is_err());
        assert!(slot.answer_text(GOOD).is_err());
    }

    #[test]
    fn only_complete_and_exact_objects_parse() {
        for text in [
            GOOD.to_owned(),
            format!("```json\n{GOOD}\n```"),
            format!("Tahminlerim:\n{GOOD}\nBu kadar."),
            r#"{"b": 0.01, "a": 0.99}"#.to_owned(),
        ] {
            assert!(parse(&text, &ids()).is_ok(), "{text}");
        }
        for text in [
            "",
            "} {",
            r#"{"a": 0.6}"#,
            r#"{"a": 0.6, "b": 0.4, "c": 0.5}"#,
            r#"{"a": 0.6, "b": 0.4, "a": 0.6}"#,
            r#"{"a": 0.6, "b": 0.4, "\u0061": 0.6}"#,
            r#"{"a": 0.6, "b": 1.0}"#,
            r#"{"a": 0.6, "b": 0.009}"#,
            r#"{"a": 0.6, "b": NaN}"#,
            r#"{"a": 0.6, "b": 1e999}"#,
            r#"{"a": 0.6, "b": "0.4"}"#,
            r#"{"a": 0.6, "b": null}"#,
            r#"{"p": {"a": 0.6, "b": 0.4}}"#,
            r#"{"a": 0.6, "b": 0.4"#,
            r#"{"a": 0.6, "b": 0.4} {"a": 0.5, "b": 0.5}"#,
        ] {
            assert!(parse(text, &ids()).is_err(), "{text}");
        }
    }

    #[test]
    fn median_needs_two_models() {
        assert_eq!(median(&[]), None);
        assert_eq!(median(&[0.7]), None);
        assert_eq!(median(&[0.75, 0.25]), Some(0.5));
        assert_eq!(median(&[0.9, 0.2, 0.6]), Some(0.6));
    }

    #[test]
    fn prompt_is_locked_once() {
        let root = root();
        assert_eq!(lock_prompt(root.path(), WEEK, "ilk").unwrap(), "ilk");
        assert_eq!(lock_prompt(root.path(), WEEK, "ikinci").unwrap(), "ilk");
    }

    #[test]
    fn run_command_uses_an_empty_folder_and_stops_on_time() {
        let sh = |script: &str, timeout| {
            let argv = ["sh", "-c", script].map(String::from);
            run_command(&argv, "istem", timeout)
        };
        let long = Duration::from_secs(20);
        assert_eq!(sh("ls -A; cat", long).unwrap(), b"istem");
        let error = sh("echo neden >&2; exit 3", long).unwrap_err().to_string();
        assert!(error.contains("neden"));
        let started = Instant::now();
        assert!(sh("exec sleep 20", Duration::from_millis(200)).is_err());
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}
