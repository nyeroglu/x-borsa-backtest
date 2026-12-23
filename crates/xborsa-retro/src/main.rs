//! StockNet 2014–2015 geriye dönük testi: X metinleri hisse getirisini öngörüyor muydu?

mod config;
mod data;
mod fetch;
mod finbert;
mod model;
mod panel;
mod portfolio;
mod report;
mod stats;

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};
use finbert::DeviceKind;

#[derive(Parser)]
#[command(name = "xborsa-retro", version, about)]
struct Cli {
    /// Depo kökü.
    #[arg(long, default_value = ".", global = true)]
    root: PathBuf,
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// StockNet ve FinBERT'i sabitlenmiş sürümlerden indirir, özetlerini denetler.
    Fetch,
    /// FinBERT çıktısını resmî uygulamanın referansıyla karşılaştırır.
    Parity {
        #[arg(long, value_enum, default_value = "cpu")]
        device: DeviceKind,
    },
    /// Gönderilerin duygu olasılıklarını hesaplar; kesilirse kaldığı yerden sürer.
    Sentiment {
        #[arg(long, value_enum, default_value = "cpu")]
        device: DeviceKind,
        #[arg(long, default_value_t = 64)]
        batch: usize,
    },
    /// Panel, ileri test, portföy ve istatistikler → artifacts/retro/stocknet.json
    Run,
}

fn main() -> Result<()> {
    let Cli { root, command } = Cli::parse();
    let cfg = config::load(&root)?;
    match command {
        Cmd::Fetch => fetch::run(&root, &cfg),
        Cmd::Parity { device } => {
            let model = finbert::Model::load(&root, &cfg.finbert, device)?;
            let diff = finbert::parity(&root, &cfg.finbert, &model)?;
            println!("GEÇTİ: 20 cümle, en büyük fark {diff:.2e} (< 1e-3)");
            Ok(())
        }
        Cmd::Sentiment { device, batch } => {
            let prices = data::prices(&root, &cfg)?;
            let tweets = data::tweets(&root, &cfg, &prices)?;
            finbert::sentiment(&root, &cfg.finbert, device, batch, &tweets.texts)
        }
        Cmd::Run => report::run(&root, &cfg),
    }
}
