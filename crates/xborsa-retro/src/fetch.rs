//! StockNet ve FinBERT indirme; içerik sabitlenmiş özetlerle karşılaştırılır.

use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader},
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, ensure};
use reqwest::blocking::Client;
use sha2::{Digest, Sha256};
use xborsa_core::ledger::sha256_hex;

use crate::config::{Config, FinBert, StockNet};

pub fn stocknet_dir(root: &Path) -> PathBuf {
    root.join("data/retro/stocknet")
}

pub fn finbert_dir(root: &Path) -> PathBuf {
    root.join("data/retro/finbert")
}

/// `dir` altındaki dosyaları yol sırasıyla `visit`e verir. Dönen özet, her dosya için
/// `<sha256>  <göreli yol>\n` satırlarının SHA-256 değeridir.
pub fn walk(dir: &Path, mut visit: impl FnMut(&Path, &[u8]) -> Result<()>) -> Result<String> {
    let mut manifest = Sha256::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(path) = stack.pop() {
        if path.is_dir() {
            let mut children = fs::read_dir(&path)?
                .map(|e| Ok(e?.path()))
                .collect::<Result<Vec<_>>>()?;
            children.sort_unstable_by(|a, b| b.cmp(a));
            stack.append(&mut children);
            continue;
        }
        let body = fs::read(&path)?;
        let rel = path.strip_prefix(dir)?;
        manifest.update(format!("{}  {}\n", sha256_hex(&body), rel.display()));
        visit(rel, &body).with_context(|| path.display().to_string())?;
    }
    Ok(hex::encode(manifest.finalize()))
}

pub fn check(what: &str, expected: &str, found: &str) -> Result<()> {
    ensure!(
        expected == found,
        "{what}: beklenen SHA-256 {expected}, bulunan {found}"
    );
    Ok(())
}

pub fn run(root: &Path, cfg: &Config) -> Result<()> {
    stocknet(&stocknet_dir(root), &cfg.stocknet)?;
    finbert(&finbert_dir(root), &cfg.finbert)
}

fn stocknet(dir: &Path, cfg: &StockNet) -> Result<()> {
    if !dir.join(".git").exists() {
        fs::create_dir_all(dir)?;
        git(dir, &["init", "-q"])?;
        git(dir, &["remote", "add", "origin", &cfg.repo])?;
    }
    if git(dir, &["rev-parse", "HEAD"]).ok().as_deref() != Some(&cfg.commit) {
        git(dir, &["fetch", "-q", "--depth", "1", "origin", &cfg.commit])?;
        git(dir, &["checkout", "-q", "--detach", &cfg.commit])?;
    }
    for (name, expected) in [
        ("price/raw", &cfg.price_manifest_sha256),
        ("tweet/raw", &cfg.tweet_manifest_sha256),
    ] {
        let found = walk(&dir.join(name), |_, _| Ok(()))?;
        check(name, expected, &found)?;
        println!("{found}  stocknet/{name}");
    }
    Ok(())
}

fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let out = Command::new("git").current_dir(dir).args(args).output()?;
    ensure!(
        out.status.success(),
        "git {}: {}",
        args.join(" "),
        String::from_utf8_lossy(&out.stderr).trim()
    );
    Ok(String::from_utf8(out.stdout)?.trim().to_owned())
}

fn finbert(dir: &Path, cfg: &FinBert) -> Result<()> {
    fs::create_dir_all(dir)?;
    // Model 438 MB; `prices::http` içindeki 60 saniyelik sınır yetmez.
    let http = Client::builder().timeout(None).build()?;
    for (name, expected) in &cfg.files {
        let path = dir.join(name);
        if !path.exists() {
            let url = format!(
                "https://huggingface.co/{}/resolve/{}/{name}",
                cfg.repo, cfg.revision
            );
            let part = dir.join(format!("{name}.part"));
            let mut body = http.get(&url).send()?.error_for_status()?;
            io::copy(&mut body, &mut File::create(&part)?).context(url)?;
            fs::rename(part, &path)?;
        }
        check(name, expected, &file_sha256(&path)?)?;
        println!("{expected}  finbert/{name}");
    }
    Ok(())
}

pub fn file_sha256(path: &Path) -> Result<String> {
    let mut hasher = Sha256::new();
    let mut file = BufReader::with_capacity(1 << 20, File::open(path)?);
    loop {
        let part = file.fill_buf()?;
        if part.is_empty() {
            break;
        }
        hasher.update(part);
        let read = part.len();
        file.consume(read);
    }
    Ok(hex::encode(hasher.finalize()))
}
