//! RFC 3161 zaman damgası. `event.sig` dosyasının özeti damgalanır.

use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use jiff::{Timestamp, civil::DateTime, tz::TimeZone};

pub const NAMES: [&str; 2] = ["digicert", "freetsa"];

pub fn default_url(name: &str) -> &'static str {
    match name {
        "digicert" => "http://timestamp.digicert.com",
        "freetsa" => "https://freetsa.org/tsr",
        _ => unreachable!("bilinmeyen TSA"),
    }
}

fn openssl(args: &[&str], dir: &Path) -> Result<String> {
    let out = Command::new("openssl")
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .context("openssl çalıştırılamadı")?;
    if !out.status.success() {
        bail!(
            "openssl {}: {}",
            args[..2.min(args.len())].join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// `dir/event.sig` için damga alır; `dir/<name>.tsq` ve `dir/<name>.tsr` yazar.
pub fn stamp(dir: &Path, name: &str, url: &str, root: &Path) -> Result<Timestamp> {
    let (tsq, tsr) = (format!("{name}.tsq"), format!("{name}.tsr"));
    openssl(
        &[
            "ts",
            "-query",
            "-data",
            "event.sig",
            "-sha256",
            "-cert",
            "-out",
            &tsq,
        ],
        dir,
    )?;
    let body = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()?
        .post(url)
        .header("Content-Type", "application/timestamp-query")
        .body(fs::read(dir.join(&tsq))?)
        .send()?
        .error_for_status()?
        .bytes()?;
    let pending = dir.join(format!("{tsr}.tmp"));
    fs::write(&pending, &body)?;
    fs::File::open(&pending)?.sync_all()?;
    fs::rename(&pending, dir.join(&tsr))?;
    verify(dir, name, root).inspect_err(|_| {
        let _ = fs::remove_file(dir.join(&tsr));
        let _ = fs::remove_file(dir.join(&tsq));
    })
}

/// Özet, nonce ve sertifika zincirini damganın kendi anına göre denetler.
pub fn verify(dir: &Path, name: &str, root: &Path) -> Result<Timestamp> {
    let root = fs::canonicalize(root).with_context(|| format!("{}", root.display()))?;
    let root = root.to_str().context("yol UTF-8 değil")?;
    let (tsq, tsr) = (format!("{name}.tsq"), format!("{name}.tsr"));
    ensure!(dir.join(&tsq).is_file(), "{tsq} yok");
    let at = gen_time(&openssl(&["ts", "-reply", "-in", &tsr, "-text"], dir)?)?;
    let attime = at.as_second().to_string();
    for source in [["-queryfile", tsq.as_str()], ["-data", "event.sig"]] {
        openssl(
            &[
                "ts", "-verify", source[0], source[1], "-in", &tsr, "-CAfile", root, "-attime",
                &attime,
            ],
            dir,
        )?;
    }
    Ok(at)
}

fn gen_time(text: &str) -> Result<Timestamp> {
    let line = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("Time stamp: "))
        .context("damgada zaman yok")?;
    let line = line
        .strip_suffix(" GMT")
        .context("damga zamanı GMT değil")?;
    let at = DateTime::strptime("%b %e %H:%M:%S%.f %Y", line)
        .with_context(|| format!("damga zamanı okunamadı: {line}"))?;
    Ok(at.to_zoned_datetime(TimeZone::UTC)?.timestamp())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_both_openssl_time_forms() {
        let t = |s: &str| gen_time(s).unwrap().to_string();
        assert_eq!(
            t("Time stamp: Dec 23 12:22:45 2026 GMT"),
            "2026-12-23T12:22:45Z"
        );
        assert_eq!(
            t("Time stamp: Jan  3 12:22:46.294 2027 GMT"),
            "2027-01-03T12:22:46.294Z"
        );
    }
}
