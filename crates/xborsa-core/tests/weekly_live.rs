//! Haftalık serinin uçtan uca denemesi: gerçek fiyat, TSA ve Rekor; geçici anahtar,
//! yapay X sayımı ve yapay AI yanıtı. 14–18 Aralık 2026 haftası bugünün son anıyla oynatılır.
//! `cargo test -p xborsa-core --test weekly_live -- --ignored --nocapture`

use std::{collections::BTreeMap, fs, path::Path, process::Command, time::Duration};

use jiff::{Timestamp, ToSpan, civil::date};
use serde_json::{Value, json};
use xborsa_core::{
    ledger::{Ledger, keygen, sha256_hex},
    settle, verify, weekly,
    xcounts::XClient,
};

fn sh(dir: &Path, cmd: &str, args: &[&str]) {
    let ok = Command::new(cmd)
        .args(args)
        .current_dir(dir)
        .status()
        .unwrap();
    assert!(ok.success(), "{cmd} {args:?}");
}

fn edit(path: &Path, change: impl Fn(&mut Value)) {
    let mut v: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    change(&mut v);
    fs::write(path, v.to_string()).unwrap();
}

/// Geçmiş ve canlı hafta için önbellek sayfaları; canlı hafta X'e istek göndermez.
fn fake_x(root: &Path) {
    let queries: Value =
        serde_json::from_slice(&fs::read(root.join("configs/x-queries.json")).unwrap()).unwrap();
    fs::create_dir_all(root.join("private/x_cache")).unwrap();
    for (k, q) in queries.as_array().unwrap().iter().enumerate() {
        for (from, to) in [
            (date(2019, 1, 5), date(2026, 12, 5)),
            (date(2026, 12, 5), date(2026, 12, 12)),
        ] {
            let (mut day, mut rows, mut i) = (from, Vec::new(), 0_u64);
            while day < to {
                let next = day.tomorrow().unwrap();
                let count = 500 + (i * 7919 + k as u64 * 104_729) % 300;
                rows.push(json!({
                    "start": format!("{day}T00:00:00.000Z"), "end": format!("{next}T00:00:00.000Z"),
                    "tweet_count": count,
                }));
                (day, i) = (next, i + 1);
            }
            let text = q["query"].as_str().unwrap();
            let name = format!(
                "{}-{}-{}_{from}_{to}_000.json",
                q["market"].as_str().unwrap().to_lowercase(),
                q["kind"].as_str().unwrap(),
                &sha256_hex(text.as_bytes())[..12]
            );
            let page = json!({
                "query": text, "fetched_at": Timestamp::now(), "next_token": null,
                "body": json!({"data": rows}).to_string(),
            });
            fs::write(root.join("private/x_cache").join(name), page.to_string()).unwrap();
        }
    }
}

/// Kaynağı veya bekleme süresi kurala uymayan sonuçlar defterin kopyasında denenir.
fn forged_settlements_are_caught(root: &Path) {
    let tmp = tempfile::tempdir().unwrap();
    let copy = tmp.path().join("copy");
    sh(
        root,
        "cp",
        &["-R", root.to_str().unwrap(), copy.to_str().unwrap()],
    );
    let mut ledger = Ledger::open(&copy, None);
    ledger.rekor_url = "http://127.0.0.1:9".into();
    let state = ledger.state().unwrap();
    let ends = |base, end| {
        Some(settle::Ends {
            base: (date(2026, 12, 11), base),
            end: (date(2026, 12, 18), end),
        })
    };
    let forged = [
        ("GC", "unresolved", None, json!({})),
        ("SP500", "void", None, json!({})),
        (
            "SI",
            "ok",
            ends(1.0, 999.0),
            json!({"yahoo": {"closes": [43.0, 42.0]}, "cnbc-2026-12-11": {"price": 43.0},
                "cnbc-2026-12-18": {"price": 42.0}}),
        ),
    ];
    for (asset, status, ends, sources) in forged {
        let id = format!("weekly-2026-W51-{asset}");
        let contract = state.items[&id]["contract"].as_str();
        let outcome = settle::Outcome { status, ends };
        let item = settle::item(&state, &id, contract, &outcome, sources).unwrap();
        ledger
            .append(
                "settlement",
                json!({"series": "weekly-2027", "items": [item]}),
            )
            .unwrap();
    }
    let r = verify::run(&copy, None, false, Timestamp::now()).report;
    println!("sahte sonuçlar: {:#?}", r.math);
    assert_eq!(r.math.len(), 3);
}

#[test]
#[ignore = "gerçek fiyat kaynakları, TSA ve Rekor"]
fn one_week_from_training_to_settlement() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &tmp.path().canonicalize().unwrap();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    for dir in ["configs", "docs"] {
        sh(&repo, "cp", &["-R", dir, root.join(dir).to_str().unwrap()]);
    }
    fs::create_dir_all(root.join("ledger/events")).unwrap();
    sh(
        &repo,
        "cp",
        &[
            "-R",
            "ledger/trust",
            root.join("ledger/trust").to_str().unwrap(),
        ],
    );
    fs::write(root.join(".gitignore"), "/private/\n").unwrap();
    edit(&root.join(weekly::CONFIG), |c| {
        c["first_sunday"] = json!("2026-12-13");
        c["train_until"] = json!("2026-12-11");
        c["weeks"] = json!(1);
    });
    edit(&root.join("configs/llm-panel.json"), |c| {
        for slot in ["llm_deepseek", "llm_gpt", "llm_gemini"] {
            c["slots"][slot]["argv"] = json!([slot]);
        }
    });
    if !root.join("docs/analysis-plan-weekly.md").exists() {
        fs::write(root.join("docs/analysis-plan-weekly.md"), "deneme\n").unwrap();
    }
    fake_x(root);

    let trained = weekly::train(root).unwrap();
    println!(
        "emtia satırı {}, {:?}",
        trained.commodity.rows, trained.contracts
    );
    for (asset, m) in &trained.index {
        println!(
            "{asset}: n {}, p0 {:.4}, geriye dönük {:?}",
            m.weeks, m.p0, m.retro.brier
        );
    }

    // Kural aynı; yalnız son an bugünün 20 dakika sonrasına alınır.
    let cfg = weekly::config(root).unwrap();
    let mut slots = weekly::build_calendar(root, &cfg).unwrap();
    let deadline = Timestamp::now() + 20.minutes();
    for s in &mut slots {
        s.deadline = deadline;
    }
    let mut out = csv::Writer::from_path(root.join(weekly::CALENDAR)).unwrap();
    for s in &slots {
        out.serialize(s).unwrap();
    }
    out.flush().unwrap();
    for args in [
        &["init", "-q", "-b", "main"][..],
        &["config", "user.name", "test"],
        &["config", "user.email", "test@example.invalid"],
        &["add", "."],
        &["commit", "-q", "-m", "init"],
    ] {
        sh(root, "git", args);
    }
    let ledger = Ledger::open(root, None);
    keygen(&ledger.key_path).unwrap();
    let payload = weekly::registration(&ledger, &cfg, &slots).unwrap();
    assert_eq!(payload["matrix"].as_array().unwrap().len(), 87);
    ledger.append("registration", payload).unwrap();

    let sunday: Timestamp = "2026-12-13T09:00:00Z".parse().unwrap();
    // X geçmişinde kapatılamayan boşluk ve başka süreçten kalan git kilidi varken
    // base ve price yine yayımlanır.
    let x = XClient::new(root, "http://127.0.0.1:9".into(), "yok".into()).unwrap();
    let only_x = weekly::Sources {
        x: Some(&x),
        llm: None,
    };
    let (cache, hidden) = (root.join("private/x_cache"), root.join("private/x_hidden"));
    fs::rename(&cache, &hidden).unwrap();
    fs::create_dir(&cache).unwrap();
    let lock = root.join(".git/index.lock");
    fs::write(&lock, "").unwrap();
    let problems = weekly::forecast(&ledger, &only_x, sunday).unwrap();
    println!("1. çalışma: {problems:#?}");
    assert!(problems.iter().any(|p| p.starts_with("X: ")));
    fs::remove_dir_all(&cache).unwrap();
    fs::rename(&hidden, &cache).unwrap();
    sh(
        root,
        "touch",
        &["-t", "202601010000", lock.to_str().unwrap()],
    );
    let state = ledger.state().unwrap();
    assert!(
        state
            .cells
            .contains_key(&("weekly-2026-W51-SP500".into(), "price".into()))
    );
    assert!(
        !state
            .cells
            .contains_key(&("weekly-2026-W51-SP500".into(), "price_x".into()))
    );
    assert_eq!(
        state.cells.len(),
        34,
        "X ve AI olmadan base ve price yayımlanır"
    );

    // Gemini hep bozuk yanıt verir; diğer ikisi geçerlidir.
    let answer = |argv: &[String], _: &str, _: Duration| {
        if argv[0] == "llm_gemini" {
            return Ok(b"{bozuk".to_vec());
        }
        let p: BTreeMap<String, f64> = slots.iter().map(|s| (s.id(), 0.61)).collect();
        Ok(serde_json::to_vec(&p).unwrap())
    };
    let all = weekly::Sources {
        x: Some(&x),
        llm: Some(&answer),
    };
    let problems = weekly::forecast(&ledger, &all, sunday).unwrap();
    println!("2. çalışma: {problems:#?}");
    let events = ledger.state().unwrap().count;
    weekly::forecast(&ledger, &all, sunday).unwrap();
    assert_eq!(
        ledger.state().unwrap().count,
        events,
        "ikinci çalıştırma yeni olay yazmaz"
    );
    let state = ledger.state().unwrap();
    assert_eq!(state.cells.len(), 34 + 2 + 34);
    assert!(!lock.exists());
    sh(root, "git", &["diff", "--quiet", "HEAD"]);
    forged_settlements_are_caught(root);

    let r = verify::run(root, None, true, Timestamp::now()).report;
    r.print();
    assert_eq!(
        r.exit_code(),
        0,
        "{:?} {:?} {:?}",
        r.errors,
        r.math,
        r.source.map(|s| s.errors)
    );

    // Sonuç: gerçek 18 Aralık kapanışları.
    let later: Timestamp = "2026-12-28T12:00:00Z".parse().unwrap();
    let waiting = weekly::settle_all(&ledger, later).unwrap();
    println!("sonuç: {waiting:#?}");
    let state = ledger.state().unwrap();
    assert_eq!(state.settled.len() + waiting.len(), 17);
    let r = verify::run(root, None, true, Timestamp::now()).report;
    r.print();
    assert_eq!(
        r.exit_code(),
        0,
        "{:?} {:?} {:?}",
        r.errors,
        r.math,
        r.source.map(|s| s.errors)
    );
    assert_eq!(
        r.planned,
        r.missed + r.invalid + r.pending + r.right + r.wrong
    );
}
