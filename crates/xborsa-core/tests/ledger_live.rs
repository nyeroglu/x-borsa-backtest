//! Gerçek TSA ve Rekor'a geçici anahtarla uçtan uca denemeler.
//! `cargo test -p xborsa-core --test ledger_live -- --ignored`

use std::{
    fs,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    process::Command,
    thread::sleep,
    time::Duration,
};

use jiff::{Timestamp, ToSpan};
use serde_json::{Value, json};
use tempfile::TempDir;
use xborsa_core::{
    ledger::{Event, Ledger, Stage, canonical, event_dirs, keygen, public_pem},
    rekor,
    verify::{self, Report},
};

const DEAD: &str = "http://127.0.0.1:9";

fn sh(dir: &Path, cmd: &str, args: &[&str]) {
    let ok = Command::new(cmd)
        .args(args)
        .current_dir(dir)
        .status()
        .unwrap();
    assert!(ok.success(), "{cmd} {args:?}");
}

fn new_ledger() -> (TempDir, Ledger) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::create_dir_all(root.join("ledger/events")).unwrap();
    fs::write(root.join(".gitignore"), "/private/\n").unwrap();
    sh(
        root,
        "cp",
        &[
            "-R",
            repo.join("ledger/trust").to_str().unwrap(),
            "ledger/trust",
        ],
    );
    sh(root, "git", &["init", "-q", "-b", "main"]);
    sh(root, "git", &["config", "user.name", "test"]);
    sh(
        root,
        "git",
        &["config", "user.email", "test@example.invalid"],
    );
    sh(root, "git", &["add", "."]);
    sh(root, "git", &["commit", "-q", "-m", "init"]);
    let ledger = Ledger::open(root, None);
    keygen(&ledger.key_path).unwrap();
    (tmp, ledger)
}

fn register(l: &Ledger, deadline: Timestamp, ids: &[&str]) {
    let due = deadline + 720.hours();
    let targets: Vec<Value> = ids
        .iter()
        .map(|id| {
            json!({"forecast_id": id, "asset": "SP500", "base_session": "2026-12-11",
                "end_session": "2026-12-18", "deadline": deadline, "settle_due": due})
        })
        .collect();
    let matrix: Vec<Value> = ids.iter().map(|id| json!([id, "m"])).collect();
    let pem = public_pem(l.signing_key().unwrap().verifying_key()).unwrap();
    l.append(
        "registration",
        json!({"series": "test", "public_key_pem": pem, "targets": targets, "matrix": matrix, "files": []}),
    )
    .unwrap();
}

fn forecast(id: &str, p: f64) -> Value {
    json!({"series": "test", "items": [{"forecast_id": id, "p0": 0.5, "p_up": {"m": p}}]})
}

fn soon(secs: i64) -> Timestamp {
    Timestamp::now() + secs.seconds()
}

fn copy(root: &Path) -> (TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let to = tmp.path().join("copy");
    sh(
        root,
        "cp",
        &["-R", root.to_str().unwrap(), to.to_str().unwrap()],
    );
    (tmp, to)
}

fn offline(root: &Path) -> Report {
    verify::run(root, None, false, Timestamp::now()).report
}

/// Arama dizini yeni kaydı gecikmeli gösterebilir; yalnız "denetlenemedi" beklenir.
fn online(root: &Path) -> Report {
    for _ in 0..10 {
        let r = verify::run(root, Some(rekor::DEFAULT_URL), false, Timestamp::now()).report;
        if r.exit_code() != 2 {
            return r;
        }
        sleep(Duration::from_secs(5));
    }
    panic!("Rekor araması sonuç vermedi");
}

fn rekor_records(l: &Ledger) -> usize {
    let key = l.signing_key().unwrap();
    rekor::search_by_key(rekor::DEFAULT_URL, key.verifying_key())
        .unwrap()
        .len()
}

#[test]
#[ignore = "gerçek TSA ve Rekor"]
fn tampering_and_hidden_forecasts_are_caught() {
    let (_tmp, l) = new_ledger();
    register(&l, soon(3600), &["a", "b"]);
    let (_fork_tmp, fork) = copy(&l.root);
    l.append("forecast", forecast("a", 0.6)).unwrap();
    l.append("forecast", forecast("b", 0.4)).unwrap();
    let ok = online(&l.root);
    assert_eq!(ok.exit_code(), 0, "{:?}", ok.errors);
    assert_eq!(
        (ok.planned, ok.published, ok.unproven, ok.pending),
        (2, 2, 0, 2)
    );

    // Aynı hücreye ikinci tahmin.
    let again = l.append("forecast", forecast("a", 0.1)).unwrap_err();
    assert!(format!("{again:#}").contains("ikinci kayıt"), "{again:#}");

    let dirs = |root: &Path| event_dirs(root).unwrap();
    // Tek bayt.
    let (_t, c) = copy(&l.root);
    let file = dirs(&c)[1].join("event.json");
    let text = fs::read_to_string(&file).unwrap().replace("0.6", "0.7");
    fs::write(&file, text).unwrap();
    assert_eq!(offline(&c).exit_code(), 1);
    // Ortadan silme.
    let (_t, c) = copy(&l.root);
    fs::remove_dir_all(&dirs(&c)[1]).unwrap();
    assert_eq!(offline(&c).exit_code(), 1);
    // Sıra değiştirme.
    let (_t, c) = copy(&l.root);
    let d = dirs(&c);
    fs::rename(&d[1], c.join("x")).unwrap();
    fs::rename(&d[2], &d[1]).unwrap();
    fs::rename(c.join("x"), &d[2]).unwrap();
    assert_eq!(offline(&c).exit_code(), 1);
    // Başka anahtarla yeniden imzalama.
    let (_t, c) = copy(&l.root);
    let other = Ledger::open(&c, Some(c.join("other.pem")));
    keygen(&other.key_path).unwrap();
    use p256::ecdsa::{Signature, signature::Signer};
    let d = &dirs(&c)[2];
    let sig: Signature = other
        .signing_key()
        .unwrap()
        .sign(&fs::read(d.join("event.json")).unwrap());
    fs::write(d.join("event.sig"), sig.to_der().as_bytes()).unwrap();
    assert_eq!(offline(&c).exit_code(), 1);
    // Rekor yanıtının zamanını değiştirme.
    let (_t, c) = copy(&l.root);
    let file = dirs(&c)[2].join("rekor.json");
    let mut entry: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let item = entry.as_object_mut().unwrap().values_mut().next().unwrap();
    item["integratedTime"] = json!(item["integratedTime"].as_i64().unwrap() - 60);
    fs::write(&file, canonical(&entry)).unwrap();
    assert_eq!(offline(&c).exit_code(), 1);
    // Sondan kesme: çevrimdışı görünmez, Rekor'da görünür.
    let (_t, c) = copy(&l.root);
    fs::remove_dir_all(&dirs(&c)[2]).unwrap();
    assert_eq!(offline(&c).exit_code(), 0);
    let cut = online(&c);
    assert!(
        cut.errors.iter().any(|e| e.contains("DEFTER DIŞI KAYIT")),
        "{:?}",
        cut.errors
    );
    // Aynı anahtarla gizli ikinci tahmin.
    let hidden = Ledger::open(&fork, None);
    hidden.append("forecast", forecast("a", 0.1)).unwrap();
    let r = online(&l.root);
    assert_eq!(r.errors.len(), 1, "{:?}", r.errors);
    assert!(r.errors[0].contains("DEFTER DIŞI KAYIT"));
}

#[test]
#[ignore = "gerçek TSA ve Rekor"]
fn stamp_after_deadline_is_rejected_then_missed() {
    let (_tmp, mut l) = new_ledger();
    let deadline = soon(25);
    register(&l, deadline, &["a"]);
    l.on_stage = Box::new(move |s| {
        if s == Stage::Signed {
            let wait = deadline.as_millisecond() + 1000 - Timestamp::now().as_millisecond();
            sleep(Duration::from_millis(wait.max(0) as u64));
        }
    });
    let err = l.append("forecast", forecast("a", 0.6)).unwrap_err();
    assert!(
        format!("{err:#}").contains("damga son andan sonra"),
        "{err:#}"
    );
    assert_eq!(event_dirs(&l.root).unwrap().len(), 1);
    assert_eq!(offline(&l.root).exit_code(), 1, "boş hücre hata olmalı");
    l.on_stage = Box::new(|_| {});
    let late = l.append("forecast", forecast("a", 0.6)).unwrap_err();
    assert!(format!("{late:#}").contains("son an geçti"), "{late:#}");
    l.append("missed", json!({"cells": [["a", "m"]], "reason": "test"}))
        .unwrap();
    let r = online(&l.root);
    assert_eq!((r.exit_code(), r.missed), (0, 1), "{:?}", r.errors);
}

#[test]
#[ignore = "gerçek TSA ve Rekor"]
fn outages_and_kills_resume_with_one_signature() {
    let (_tmp, mut l) = new_ledger();
    register(&l, soon(3600), &["a", "b", "c", "d"]);
    let sig = |l: &Ledger, n: usize| Event::load(&event_dirs(&l.root).unwrap()[n]).unwrap().sig;

    // TSA'lar kapalı: olay oluşmaz, sonra aynı imzayla tamamlanır.
    let tsa = std::mem::replace(
        &mut l.tsa_urls,
        vec![("digicert", DEAD.into()), ("freetsa", DEAD.into())],
    );
    l.append("forecast", forecast("a", 0.6)).unwrap_err();
    assert_eq!(event_dirs(&l.root).unwrap().len(), 1);
    let held = fs::read(l.root.join("private/outbox/000002/event.sig")).unwrap();
    l.tsa_urls = tsa;
    l.resume().unwrap();
    assert_eq!(sig(&l, 1), held);

    // Rekor kapalı: olay girer, etiketlenir, sonradan tamamlanır.
    l.rekor_url = DEAD.into();
    l.append("forecast", forecast("b", 0.6)).unwrap();
    let r = offline(&l.root);
    assert_eq!((r.exit_code(), r.unproven), (0, 1), "{:?}", r.errors);
    assert!(
        r.notes
            .iter()
            .any(|n| n.contains("ZAMANINDA TAAHHÜT KANITI YOK"))
    );
    l.rekor_url = rekor::DEFAULT_URL.into();
    assert_eq!(l.backfill_rekor().unwrap(), 1);
    assert_eq!(offline(&l.root).unproven, 0);

    for (at, id) in [(Stage::RekorStored, "c"), (Stage::Renamed, "d")] {
        l.on_stage = Box::new(move |s| assert_ne!(s, at, "kesinti"));
        let killed = catch_unwind(AssertUnwindSafe(|| l.append("forecast", forecast(id, 0.6))));
        assert!(killed.is_err());
        l.on_stage = Box::new(|_| {});
        l.resume().unwrap();
    }
    assert_eq!(event_dirs(&l.root).unwrap().len(), 5);
    let r = online(&l.root);
    assert_eq!((r.exit_code(), r.published), (0, 4), "{:?}", r.errors);
    assert_eq!(rekor_records(&l), 5);
    let dirty = Command::new("git")
        .arg("-C")
        .arg(&l.root)
        .args(["status", "--porcelain"])
        .output()
        .unwrap();
    assert!(dirty.stdout.is_empty());
}
