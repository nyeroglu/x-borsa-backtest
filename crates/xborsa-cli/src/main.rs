use std::{
    path::{Path, PathBuf},
    process::ExitCode,
};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use xborsa_core::{
    ledger::{Ledger, keygen},
    rekor, santa, verify,
};

/// Sonuç belli olmadan imzalanan piyasa tahminleri.
#[derive(Parser)]
#[command(name = "xborsa", version)]
struct Cli {
    /// Depo kökü.
    #[arg(long, default_value = ".", global = true)]
    root: PathBuf,
    /// İmza anahtarı (varsayılan: private/keys/signing.pem).
    #[arg(long, env = "XBORSA_KEY", global = true)]
    key: Option<PathBuf>,
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Yeni imza anahtarı üretir ve parmak izini yazar.
    Keygen,
    /// Noel Baba rallisi serisi.
    #[command(subcommand)]
    Santa(Santa),
    /// Yarım kalan olayı tamamlar ve gönderir.
    Resume,
    /// Eksik Rekor kayıtlarını ekler.
    BackfillRekor,
    /// Defteri denetler. Çıkış: 0 geçti, 1 hata, 2 denetlenemedi.
    Verify {
        /// Rekor'da bütün anahtarları arar.
        #[arg(long)]
        online: bool,
    },
}

#[derive(Subcommand)]
enum Santa {
    /// Geçmişi indirir, sezon dosyasını yazar.
    History,
    /// Seriyi ilk tahminden önce kaydeder.
    Register,
    /// Tahminleri kaydeder; son an geçtiyse `missed` yazar.
    Forecast,
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(code) => code.into(),
        Err(e) => {
            eprintln!("HATA: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<u8> {
    let root = cli
        .root
        .canonicalize()
        .with_context(|| cli.root.display().to_string())?;
    if let Cmd::Verify { online } = cli.command {
        let report = verify::run(
            &root,
            online.then_some(rekor::DEFAULT_URL),
            jiff::Timestamp::now(),
        );
        report.print();
        return Ok(report.exit_code());
    }
    let ledger = Ledger::open(&root, cli.key);
    match cli.command {
        Cmd::Keygen => println!("{}", keygen(&ledger.key_path)?),
        Cmd::Santa(Santa::History) => history(&root)?,
        Cmd::Santa(Santa::Register) => println!("{}", santa::register(&ledger)?),
        Cmd::Santa(Santa::Forecast) => println!("{}", santa::forecast(&ledger)?),
        Cmd::Resume => ledger.resume()?,
        Cmd::BackfillRekor => println!("{} kayıt eklendi", ledger.backfill_rekor()?),
        Cmd::Verify { .. } => unreachable!(),
    }
    Ok(0)
}

fn history(root: &Path) -> Result<()> {
    let cfg = santa::config(root)?;
    let (rows, _) = santa::download(root, &cfg)?;
    santa::write_history(root, &cfg, &rows)?;
    for m in &cfg.markets {
        let c = santa::count(&rows, m)?;
        println!(
            "{}: {}/{} yükseliş, p = {:.4}",
            m.asset,
            c.up,
            c.years,
            c.p_up()
        );
    }
    Ok(())
}
