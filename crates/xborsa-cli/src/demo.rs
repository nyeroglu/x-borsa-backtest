//! `demo-tamper`: defterin geçici kopyalarını bozar ve denetimin her birini yakaladığını
//! gösterir. Asıl deftere dokunmaz.

use std::{fs, path::Path};

use anyhow::{Context, Result, ensure};
use jiff::Timestamp;
use serde_json::Value;
use xborsa_core::{
    ledger::{canonical, event_dirs},
    rekor, verify,
};

/// Denetimin okuduğu klasörler.
const PARTS: [&str; 3] = ["ledger", "configs", "docs"];

type Damage = fn(&Path) -> Result<()>;

pub fn run(root: &Path) -> Result<u8> {
    println!("ASIL DEFTER");
    let original = verify::run(root, Some(rekor::DEFAULT_URL), false, Timestamp::now()).report;
    original.print();
    if original.exit_code() != 0 {
        println!("Asıl defter geçmeden deneme anlamlı değildir.");
        return Ok(original.exit_code());
    }
    let trials: [(&str, Damage); 3] = [
        ("İlk tahminin yönü çevrildi", flip),
        ("İlk olay silindi", |r| remove(r, false)),
        ("Son olay silindi", |r| remove(r, true)),
    ];
    let mut code = 0;
    for (n, (title, damage)) in trials.into_iter().enumerate() {
        println!("\nDENEME {}: {title}", n + 1);
        let tmp = tempfile::tempdir()?;
        for part in PARTS {
            copy(&root.join(part), &tmp.path().join(part))?;
        }
        damage(tmp.path())?;
        let report = verify::run(
            tmp.path(),
            Some(rekor::DEFAULT_URL),
            false,
            Timestamp::now(),
        )
        .report;
        for e in &report.errors {
            println!("  {e}");
        }
        match report.exit_code() {
            1 => println!("  YAKALANDI"),
            2 => {
                println!("  DENETLENEMEDİ: {:?}", report.unauditable);
                code = code.max(2);
            }
            _ => {
                println!("  YAKALANAMADI");
                return Ok(1);
            }
        }
    }
    Ok(code)
}

fn flip(root: &Path) -> Result<()> {
    for dir in event_dirs(root)? {
        let path = dir.join("event.json");
        let mut event: Value = serde_json::from_slice(&fs::read(&path)?)?;
        if event["type"] != "forecast" {
            continue;
        }
        let ps = event["payload"]["items"][0]["p_up"]
            .as_object_mut()
            .context("olasılık yok")?;
        for p in ps.values_mut() {
            let old = p.as_f64().context("olasılık")?;
            *p = (1.0 - old).into();
            println!("  {old:.4} yerine {:.4} yazıldı", 1.0 - old);
        }
        fs::write(path, canonical(&event))?;
        return Ok(());
    }
    anyhow::bail!("defterde tahmin yok")
}

fn remove(root: &Path, last: bool) -> Result<()> {
    let mut dirs = event_dirs(root)?;
    ensure!(!dirs.is_empty(), "defter boş");
    let dir = if last {
        dirs.pop()
    } else {
        dirs.into_iter().next()
    };
    Ok(fs::remove_dir_all(dir.context("olay yok")?)?)
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}
