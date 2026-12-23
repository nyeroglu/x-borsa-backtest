mod demo;

use std::{
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use jiff::Timestamp;
use serde_json::json;
use xborsa_core::{
    experts,
    ledger::{Event, Ledger, event_dirs, keygen, sha256_hex},
    llm_panel, power, qwen, rekor, report, santa, verify, weekly,
    xcounts::{self, XClient},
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
        /// Kapanışları kaynaktan yeniden indirir; varsa `private/` girdilerini denetler.
        #[arg(long)]
        source: bool,
    },
    /// Site verisini (`live.json`, `retro.json`) yazar; defter hatalıysa durur.
    Export {
        #[arg(long, default_value = "web/static/data")]
        out: PathBuf,
        #[arg(long)]
        online: bool,
    },
    /// Defterin geçici kopyalarını bozar ve denetimin yakaladığını gösterir.
    DemoTamper,
    /// Tanığın imzalayacağı metni, denetim sonucuyla doldurup yazar.
    WitnessStatement {
        /// Tanığın adı; yalnız çıktı dosyasına yazılır, deftere girmez.
        #[arg(long)]
        name: String,
        #[arg(long)]
        out: PathBuf,
    },
    /// Son anı bugün olan haftada boş hücre varsa listeler ve 1 ile çıkar.
    CheckWeek,
    /// Qwen3-32B geriye dönük yeniden oynatma.
    #[command(subcommand)]
    Qwen(Qwen),
    /// Yeni uzman yayınlarını bulur, iddiaları kilitler, vadesi gelenleri puanlar.
    /// Etik onay dosyası olmadan çalışmaz.
    ExpertsRun,
    /// Uzman kodlamaları.
    #[command(subcommand)]
    Experts(Experts),
    /// 2027 haftalık serisi.
    #[command(subcommand)]
    Weekly(Weekly),
    /// X gönderi sayımları (ücretli; $10 sınırı programda uygulanır).
    #[command(subcommand)]
    X(X),
    /// Pazar işi: yeni tahminler, sonra sonuçlandırma.
    LiveRun,
    /// Son anı geçmiş boş hücrelere `missed` yazar, bekleyen sonuçları tamamlar.
    CloseWeek,
    /// Bitişi kesinleşmiş bütün hedefleri sonuçlandırır (ralli dahil).
    Settle,
    /// Resmî uzlaşma fiyatını belgesiyle girer; sonuç bir sonraki `settle` ile yazılır.
    Official {
        forecast_id: String,
        #[arg(long)]
        base: f64,
        #[arg(long, allow_negative_numbers = true)]
        end: f64,
        #[arg(long)]
        document: PathBuf,
    },
    /// Yayımlanmış bir sonucu resmî belgeyle düzeltir.
    Correct {
        forecast_id: String,
        #[arg(long)]
        base: f64,
        #[arg(long, allow_negative_numbers = true)]
        end: f64,
        #[arg(long)]
        document: PathBuf,
        #[arg(long)]
        reason: String,
    },
    /// İmza yetkisini yeni açık anahtara devreder.
    KeyAdd { public_key: PathBuf },
    /// Kaldırılan AI modelinin resmî halefini kaydeder.
    ModelChange {
        forecaster: String,
        provider: String,
        model: String,
        /// İlk uygulanacak hafta, ör. 2027-W20.
        #[arg(long)]
        from_week: String,
        /// Sağlayıcının duyurusu.
        #[arg(long)]
        source: String,
        /// Duyurunun kaydedilmiş kopyası.
        #[arg(long)]
        document: PathBuf,
    },
    /// Bir dosyanın (video, dekont, tanık ifadesi) özetini kaydeder.
    Evidence {
        file: PathBuf,
        #[arg(long)]
        subject: String,
        /// Tanık ifadesi olarak kaydeder.
        #[arg(long)]
        witness: bool,
    },
}

#[derive(Subcommand)]
enum Weekly {
    /// 52 haftalık takvim dosyasını yazar.
    Calendar,
    /// Modelleri eğitir ve katsayı dosyasını yazar.
    Train,
    /// Kayıttan önceki güç hesabını yapar ve `results/power.json` dosyasına yazar.
    Power {
        #[arg(long, default_value_t = 2000)]
        sims: usize,
    },
    /// Seriyi ilk tahminden önce kaydeder.
    Register,
}

#[derive(Subcommand)]
enum Experts {
    /// Kodlayıcının doldurduğu dosyayı kaydeder.
    Submit { file: PathBuf },
    /// Kodlamayı düzeltir; neden, dosyanın `note` alanındadır.
    Correct {
        file: PathBuf,
        #[arg(long)]
        source: PathBuf,
    },
}

#[derive(Subcommand)]
enum Qwen {
    /// Girdiyi üretir ve özetini yazar.
    Input,
    /// Bütün haftaları sorar; yarım kalan dosya kaldığı yerden sürer.
    Replay {
        out: PathBuf,
        #[arg(long, default_value = "http://127.0.0.1:8080")]
        url: String,
        /// Tekrar denetimi: yalnız ilk 20 istem.
        #[arg(long)]
        repeat: bool,
    },
    /// Tekrar dosyasını ilk çalışmayla karşılaştırır.
    Compare { first: PathBuf, second: PathBuf },
    /// Puanlar ve `results/qwen.json` dosyasına yazar.
    Score { answers: PathBuf },
}

#[derive(Subcommand)]
enum X {
    /// Altı deneme isteği ($0.06).
    Probe,
    /// Eğitim geçmişini indirir (yaklaşık $5.64).
    History,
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
    let now = Timestamp::now();
    if let Cmd::Verify { online, source } = cli.command {
        let url = online.then_some(rekor::DEFAULT_URL);
        let report = verify::run(&root, url, source, now).report;
        report.print();
        return Ok(report.exit_code());
    }
    if let Cmd::Export { out, online } = cli.command {
        return export(&root, &root.join(out), online, now);
    }
    if let Cmd::DemoTamper = cli.command {
        return demo::run(&root);
    }
    let ledger = Ledger::open(&root, cli.key);
    match cli.command {
        Cmd::Keygen => println!("{}", keygen(&ledger.key_path)?),
        Cmd::Santa(Santa::History) => history(&root)?,
        Cmd::Santa(Santa::Register) => println!("{}", santa::register(&ledger)?),
        Cmd::Santa(Santa::Forecast) => println!("{}", santa::forecast(&ledger)?),
        Cmd::Resume => ledger.resume()?,
        Cmd::BackfillRekor => println!("{} kayıt eklendi", ledger.backfill_rekor()?),
        Cmd::Weekly(Weekly::Calendar) => println!("{} hedef", weekly::write_calendar(&root)?),
        Cmd::Weekly(Weekly::Train) => print_models(&weekly::train(&root)?),
        Cmd::Weekly(Weekly::Power { sims }) => {
            let text = serde_json::to_string_pretty(&power::run(sims))? + "\n";
            fs::create_dir_all(root.join("results"))?;
            fs::write(root.join("results/power.json"), text)?;
        }
        Cmd::Weekly(Weekly::Register) => println!("{}", weekly::register(&ledger)?),
        Cmd::X(X::Probe) => {
            for ((market, kind), n) in x_client(&root)?.probe()? {
                println!("{market:?} {kind:?}: {n}");
            }
        }
        Cmd::X(X::History) => {
            let cfg = weekly::config(&root)?;
            x_client(&root)?.history(cfg.x_from, cfg.train_until.tomorrow()?)?;
        }
        Cmd::LiveRun => {
            let x = x_client(&root);
            if let Err(e) = &x {
                eprintln!("UYARI X: {e:#}");
            }
            let sources = weekly::Sources {
                x: x.as_ref().ok(),
                llm: Some(&llm_panel::run_command),
            };
            let made = weekly::forecast(&ledger, &sources, now);
            return Ok(outcome([
                made,
                weekly::settle_all(&ledger, Timestamp::now()),
            ]));
        }
        Cmd::CloseWeek => {
            let closed = weekly::close(&ledger, now).map(|name| {
                println!("{}", name.as_deref().unwrap_or("boş hücre yok"));
                Vec::new()
            });
            return Ok(outcome([closed, weekly::settle_all(&ledger, now)]));
        }
        Cmd::Settle => return Ok(outcome([weekly::settle_all(&ledger, now)])),
        Cmd::Official {
            forecast_id,
            base,
            end,
            document,
        } => weekly::enter_official(&ledger, &forecast_id, base, end, &document)?,
        Cmd::Correct {
            forecast_id,
            base,
            end,
            document,
            reason,
        } => println!(
            "{}",
            weekly::correct(&ledger, &forecast_id, base, end, &document, &reason)?
        ),
        Cmd::KeyAdd { public_key } => {
            let pem = fs::read_to_string(public_key)?;
            println!(
                "{}",
                ledger.append("key_add", json!({"public_key_pem": pem}))?
            );
        }
        Cmd::ModelChange {
            forecaster,
            provider,
            model,
            from_week,
            source,
            document,
        } => {
            let payload = json!({
                "forecaster": forecaster,
                "run": llm_panel::Slot::successor(&root, &forecaster, &provider, &model)?,
                "effective_from": format!("weekly-{from_week}"),
                "source": source,
                "source_sha256": sha256_hex(&fs::read(document)?),
            });
            println!("{}", ledger.append("model_change", payload)?);
        }
        Cmd::Evidence {
            file,
            subject,
            witness,
        } => {
            let kind = if witness { "witness" } else { "evidence" };
            let payload = json!({"subject": subject, "sha256": sha256_hex(&fs::read(file)?)});
            println!("{}", ledger.append(kind, payload)?);
        }
        Cmd::WitnessStatement { name, out } => return witness(&root, &name, &out, now),
        Cmd::CheckWeek => {
            let state = ledger.state()?;
            let empty = weekly::empty_today(&state, now);
            let overdue = weekly::overdue(&state, now);
            for cell in &empty {
                println!("BOŞ: {cell}");
            }
            for id in &overdue {
                println!("SONUÇ BEKLİYOR (resmî fiyat gerekebilir): {id}");
            }
            return Ok(u8::from(!empty.is_empty() || !overdue.is_empty()));
        }
        Cmd::ExpertsRun => {
            ledger.resume()?;
            let approval = experts::approval(&root, now)?;
            let key = |name: &str| -> Result<String> {
                let path = credential(&root, name);
                let text = fs::read_to_string(&path).with_context(|| path.display().to_string())?;
                Ok(text.trim().to_owned())
            };
            let youtube =
                experts::YouTube::new(&approval, experts::YOUTUBE_URL.into(), key("youtube")?)?;
            let gemini =
                experts::Gemini::new(&approval, experts::GEMINI_URL.into(), key("gemini")?)?;
            let sources = experts::Sources {
                youtube: &youtube,
                gemini: &gemini,
                feed: &experts::live_feed(&root),
                runner: &llm_panel::run_command,
            };
            return Ok(outcome([experts::run(&ledger, now, &sources)]));
        }
        Cmd::Experts(Experts::Submit { file }) => {
            println!("{}", experts::submit_coding(&ledger, &file)?);
        }
        Cmd::Experts(Experts::Correct { file, source }) => {
            println!("{}", experts::correct_coding(&ledger, &file, &source)?);
        }
        Cmd::Qwen(Qwen::Input) => {
            println!(
                "{}",
                qwen::build_input(&root, &weekly::replay_closes(&root)?)?
            );
        }
        Cmd::Qwen(Qwen::Replay { out, url, repeat }) => {
            let run = if repeat { qwen::repeat } else { qwen::replay };
            println!("{} yeni satır", run(&root, &url, &out)?);
        }
        Cmd::Qwen(Qwen::Compare { first, second }) => {
            println!("{:#?}", qwen::compare(&first, &second)?);
        }
        Cmd::Qwen(Qwen::Score { answers }) => {
            let result = qwen::score(&root, &answers, &weekly::replay_closes(&root)?)?;
            fs::create_dir_all(root.join("results"))?;
            fs::write(
                root.join("results/qwen.json"),
                serde_json::to_string_pretty(&result)? + "\n",
            )?;
        }
        Cmd::DemoTamper | Cmd::Verify { .. } | Cmd::Export { .. } => unreachable!(),
    }
    Ok(0)
}

fn export(root: &Path, out: &Path, online: bool, now: Timestamp) -> Result<u8> {
    let audit = verify::run(root, online.then_some(rekor::DEFAULT_URL), false, now);
    audit.report.print();
    let code = audit.report.exit_code();
    if code != 1 {
        fs::create_dir_all(out)?;
        fs::write(
            out.join("live.json"),
            report::live(root, &audit, now)?.to_string(),
        )?;
        fs::write(out.join("retro.json"), report::retro(root)?.to_string())?;
    }
    Ok(code)
}

/// Docker görüntüsünde git yoktur; commit doğrudan `.git` klasöründen okunur.
fn head_commit(root: &Path) -> Option<String> {
    let read = |p: &str| fs::read_to_string(root.join(".git").join(p)).ok();
    let head = read("HEAD")?;
    let commit = match head.trim().strip_prefix("ref: ") {
        Some(name) => read(name)?,
        None => head,
    };
    Some(commit.trim().to_owned())
}

fn witness(root: &Path, name: &str, out: &Path, now: Timestamp) -> Result<u8> {
    let report = verify::run(root, Some(rekor::DEFAULT_URL), false, now).report;
    report.print();
    if report.exit_code() != 0 {
        println!("Denetim geçmeden tanık metni yazılmaz.");
        return Ok(report.exit_code());
    }
    let at = |t: Timestamp| -> Result<String> {
        let local = t.in_tz("Europe/Istanbul")?;
        Ok(local.strftime("%d.%m.%Y %H:%M:%S TSİ").to_string())
    };
    let dirs = event_dirs(root)?;
    let last = Event::load(dirs.last().context("defter boş")?)?;
    let text = format!(
        "TANIK BEYANI\n\n\
         Ben, {name}, {} tarihinde https://github.com/nyeroglu/x-borsa-backtest deposunu \
         kendi bilgisayarımda temiz bir klasöre indirdim ve `xborsa verify --online` \
         komutunu çalıştırdım.\n\n\
         Gördüklerim:\n\
         - Denetim sonucu: GEÇTİ\n\
         - Depo commit'i: {}\n\
         - Denetim programının SHA-256 özeti: {}\n\
         - Olay sayısı: {}\n\
         - Son olay: {}\n\
         - Zincir ucu (SHA-256): {}\n\
         - Geçerli imza anahtarlarının parmak izleri: {}\n\
         - Planlanan {} | yayımlanan {} | kanıtsız {} | kaçırılan {} | bekleyen {}\n\n\
         Parmak izini bana önceden gönderilenle karşılaştırdım: [ ] aynı  [ ] farklı\n\
         Ekran kaydı kesintisizdir: [ ] evet  [ ] hayır\n\n\
         Bu beyan yalnız gördüklerimi anlatır; tahminlerin doğru çıkacağına ilişkin değildir.\n\n\
         Ad soyad: {name}\nTarih:\nİmza:\n",
        at(now)?,
        head_commit(root).unwrap_or_else(|| "okunamadı".into()),
        sha256_hex(&fs::read(std::env::current_exe()?)?),
        report.events,
        last.dir_name(),
        report.head,
        report.key_ids.join(", "),
        report.planned,
        report.published,
        report.unproven,
        report.missed,
        report.pending,
    );
    fs::write(out, text)?;
    println!("{}", out.display());
    Ok(0)
}

/// Bir parça hata verse de diğerleri çalışmış olur; hata varsa çıkış kodu 1.
fn outcome<const N: usize>(parts: [Result<Vec<String>>; N]) -> u8 {
    let mut code = 0;
    for part in parts {
        for line in part.unwrap_or_else(|e| vec![format!("{e:#}")]) {
            eprintln!("EKSİK: {line}");
            code = 1;
        }
    }
    code
}

/// systemd `LoadCredential` klasörü, yoksa `private/credentials/`.
fn credential(root: &Path, name: &str) -> PathBuf {
    std::env::var_os("CREDENTIALS_DIRECTORY")
        .map_or_else(|| root.join("private/credentials"), PathBuf::from)
        .join(name)
}

fn x_client(root: &Path) -> Result<XClient> {
    let token = xcounts::read_token(&credential(root, "x-bearer"))?;
    XClient::new(root, xcounts::BASE_URL.into(), token)
}

fn print_models(m: &weekly::Models) {
    println!(
        "emtia: {} satır, alpha {}",
        m.commodity.rows, m.commodity.alpha
    );
    for (asset, i) in &m.index {
        println!("{asset}: {}/{} yükseliş, p0 {:.4}", i.ups, i.weeks, i.p0);
        println!(
            "  alpha: price {}, price_x {}",
            i.price.alpha, i.price_x.alpha
        );
        println!(
            "  {} sonrası {} haftada Brier: {:?}",
            i.retro.from, i.retro.weeks, i.retro.brier
        );
    }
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
