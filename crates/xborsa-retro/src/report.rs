//! Bütün testi çalıştırır ve kendini açıklayan JSON'u yazar. Ham gönderi içermez.

use std::{collections::BTreeMap, fs, path::Path};

use anyhow::Result;
use serde_json::{Value, json};
use xborsa_core::ledger::{canonical, sha256_hex};

use crate::{
    config::Config,
    data, finbert,
    model::{FULL, MODELS, PLACEBO, PRICE, daily_brier, walk_forward},
    panel,
    portfolio::{self, Pick},
    stats::{hac, mean, sharpe, sharpe_diff},
};

const LIMITATIONS: [&str; 10] = [
    "88 hisse sonradan, bilinen büyük şirketlerden seçildi (sağ kalma yanlılığı).",
    "GMRE'nin dönem içinde fiyatı ve gönderisi yok; panele en çok 87 hisse girer.",
    "FinBERT test döneminden sonra eğitildi; 2014–2015'te kullanılamazdı.",
    "Kısa satış (ödünç) maliyeti, fiyat etkisi ve portföyün son kapatma maliyeti yok.",
    "Getiriler günlük açılış fiyatındandır; 09:30 açılışında tam o fiyattan işlem varsayılır.",
    "Az işlem gören AGFS ve SPLP'de sıfır hacimli günlerin fiyatı işlem fiyatı olmayabilir.",
    "Gönderiler veri kümesinin 'cashtag' seçimidir; dönemin bütün gönderileri değildir ve silinenler eksiktir.",
    "Yeniden paylaşımlar da gönderi sayılır; diller süzülmez, FinBERT ise İngilizce içindir.",
    "Portföy brüt ve net getirisi varsayımsaldır; gerçekleşmiş işlem değildir.",
    "Destekleyici bulgudur; canlı serideki H1'in tekrarı veya kanıtı sayılmaz.",
];

pub fn run(root: &Path, cfg: &Config) -> Result<()> {
    let sentiment = finbert::read(root)?;
    anyhow::ensure!(
        sentiment.meta.model_sha256 == cfg.finbert.files["model.safetensors"]
            && sentiment.meta.max_length == cfg.finbert.max_length,
        "duygu dosyası başka model ayarıyla üretilmiş"
    );
    let prices = data::prices(root, cfg)?;
    let tweets = data::tweets(root, cfg, &prices)?;
    let days = data::panel_days(&prices.sessions, cfg)?;
    let (rows, row_counts) =
        panel::build(&prices, &tweets, &sentiment.by_text, days.clone(), cfg.seed)?;
    let forecasts = walk_forward(&rows, &prices.sessions, &days, cfg)?;

    let brier: Vec<Vec<f64>> = forecasts
        .p
        .iter()
        .map(|p| daily_brier(forecasts.rows, p.view()))
        .collect();
    let diff = |a: usize, b: usize| {
        let d: Vec<f64> = brier[a].iter().zip(&brier[b]).map(|(x, y)| x - y).collect();
        hac(&d, cfg.hac_lag)
    };
    let paths: Vec<portfolio::Path> = forecasts
        .p
        .iter()
        .map(|p| {
            let picks: Vec<Vec<Pick>> = {
                let mut all = forecasts.rows.iter().zip(p).map(|(r, &p)| Pick {
                    ticker: r.ticker,
                    p,
                    ret: r.ret,
                });
                forecasts
                    .rows
                    .chunk_by(|a, b| a.day == b.day)
                    .map(|day| all.by_ref().take(day.len()).collect())
                    .collect()
            };
            portfolio::simulate(picks.iter().map(Vec::as_slice), cfg.portfolio.fraction)
        })
        .collect();

    let models: BTreeMap<&str, Value> = MODELS
        .iter()
        .enumerate()
        .map(|(m, name)| {
            let hits = forecasts
                .rows
                .iter()
                .zip(&forecasts.p[m])
                .filter(|(r, p)| (**p >= 0.5) == r.up)
                .count();
            let costs: Vec<Value> = cfg
                .portfolio
                .cost_bp
                .iter()
                .map(|&bp| {
                    let net = paths[m].net(bp);
                    json!({
                        "cost_bp": bp,
                        "mean_daily_return": mean(&net),
                        "cumulative_return": net.iter().fold(1.0, |v, r| v * (1.0 + r)) - 1.0,
                        "sharpe_annualized": sharpe(&net),
                    })
                })
                .collect();
            let body = json!({
                "brier": mean(&brier[m]),
                "direction_accuracy": hits as f64 / forecasts.rows.len() as f64,
                "portfolio": { "mean_daily_turnover": mean(&paths[m].turnover), "by_cost": costs },
            });
            (*name, body)
        })
        .collect();
    let sharpe_differences: Vec<Value> = cfg
        .portfolio
        .cost_bp
        .iter()
        .map(|&bp| {
            let result = sharpe_diff(
                &paths[FULL].net(bp),
                &paths[PRICE].net(bp),
                cfg.bootstrap.block_days,
                cfg.bootstrap.repeats,
                cfg.seed,
            );
            json!({ "cost_bp": bp, "full_minus_price": result })
        })
        .collect();

    let up = forecasts.rows.iter().filter(|r| r.up).count();
    let sessions = &prices.sessions;
    let test = (
        sessions[forecasts.rows[0].day],
        sessions[forecasts.rows[forecasts.rows.len() - 1].day],
    );
    // Dosya satır sırası kesintilere bağlıdır; özet metin özetine göre sıralı içerikten alınır.
    let sorted: BTreeMap<_, _> = sentiment.by_text.iter().collect();
    let report = json!({
        "schema": "xborsa-retro-stocknet-1",
        "title": "StockNet 2014–2015: X metinleri hisse getirisini öngörüyor muydu?",
        "role": "destekleyici",
        "hashes": {
            "stocknet_commit": cfg.stocknet.commit,
            "stocknet_price_manifest_sha256": cfg.stocknet.price_manifest_sha256,
            "stocknet_tweet_manifest_sha256": cfg.stocknet.tweet_manifest_sha256,
            "finbert_revision": cfg.finbert.revision,
            "finbert_files_sha256": cfg.finbert.files,
            "sentiment_sha256": sha256_hex(&serde_json::to_vec(&sorted)?),
            "config_sha256": sha256_hex(&fs::read(root.join("configs/retro-stocknet.json"))?),
        },
        "licenses": { "stocknet": cfg.stocknet.license, "finbert": cfg.finbert.license },
        "sentiment": {
            "device": sentiment.meta.device,
            "max_length": sentiment.meta.max_length,
            "parity_max_abs_diff": sentiment.meta.parity_max_diff,
        },
        "definitions": {
            "decision": "09:00 New York; gönderiler (önceki seans 09:00, t 09:00], created_at alanına göre",
            "target": "adj_open(t+1)/adj_open(t)-1 getirisi o günkü evren ortalamasının üzerinde mi",
            "features": panel::FEATURES,
            "models": {
                "price": "P (6)", "attention": "P + A (9)", "full": "P + A + T (12)",
                "placebo": "P + A + aynı günün hisseleri arasında karıştırılmış T (12)",
            },
            "sentiment_score": "P(olumlu) - P(olumsuz); olumlu payı en olası sınıfa göre; gönderi yoksa 0",
            "fit": "L2 logistic; alpha doğrulama Brier'ine göre; model yalnız eğitim aylarıyla kurulur, doğrulama ayları eklenmez",
            "brier": "önce gün içi ortalama, sonra günlerin ortalaması; küçük olan iyidir",
            "brier_difference": "ilk model - ikinci model; pozitifse ikinci model daha iyi",
            "turnover": "Σ|yeni ağırlık - kaymış ağırlık|; ilk gün 1",
            "sharpe": "günlük ortalama / örneklem sapması × √252; risksiz faiz 0",
            "bootstrap": "dairesel bloklar, iki seri aynı günlerle, %95 yüzdelik aralık",
        },
        "counts": {
            "tweets": tweets.counts,
            "rows": row_counts,
            "panel_days": days.len(),
            "test_rows": forecasts.rows.len(),
            "test_days": brier[PRICE].len(),
        },
        "test_period": { "first_day": test.0, "last_day": test.1 },
        "test_share_up": up as f64 / forecasts.rows.len() as f64,
        "brier_of_constant_half": 0.25,
        "folds": forecasts.folds,
        "models": models,
        "brier_difference": {
            "price_minus_full": diff(PRICE, FULL)?,
            "price_minus_attention": diff(PRICE, 1)?,
            "price_minus_placebo": diff(PRICE, PLACEBO)?,
            "placebo_minus_full": diff(PLACEBO, FULL)?,
        },
        "sharpe_difference": sharpe_differences,
        "seed": cfg.seed,
        "limitations": LIMITATIONS,
    });
    let path = root.join("artifacts/retro/stocknet.json");
    let body = canonical(&report);
    fs::write(&path, &body)?;
    println!("{}  {}", sha256_hex(&body), path.display());
    Ok(())
}
