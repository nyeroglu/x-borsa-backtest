//! Yalnız eklenen, imzalı ve zincirli olay defteri.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use anyhow::{Context, Result, anyhow, bail, ensure};
use jiff::{Timestamp, Unit, civil::Date};
use p256::{
    SecretKey,
    ecdsa::{
        Signature, SigningKey, VerifyingKey,
        signature::{Signer, Verifier},
    },
    pkcs8::{DecodePublicKey, EncodePublicKey, LineEnding},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{experts::Book, llm_panel::Slot, prices, rekor, tsa, verify::evidence};

pub const SCHEMA: u64 = 1;
const ZERO: &str = "0000000000000000000000000000000000000000000000000000000000000000";
const FROZEN: [&str; 6] = [
    "crates",
    "configs",
    "docs",
    "Cargo.lock",
    "Cargo.toml",
    "rust-toolchain.toml",
];

pub type Cell = (String, String);

pub fn sha256_hex(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

/// Sıralı anahtar, boşluksuz, sonda `\n`. `serde_json` nesneleri `BTreeMap` tutar.
pub fn canonical(value: &Value) -> Vec<u8> {
    let mut out = serde_json::to_vec(value).expect("Value her zaman yazılabilir");
    out.push(b'\n');
    out
}

pub fn key_id(key: &VerifyingKey) -> Result<String> {
    Ok(sha256_hex(key.to_public_key_der()?.as_bytes()))
}

pub fn str_of<'a>(value: &'a Value, field: &str) -> Result<&'a str> {
    value[field]
        .as_str()
        .with_context(|| format!("`{field}` metni yok"))
}

pub fn time_of(value: &Value, field: &str) -> Result<Timestamp> {
    Ok(str_of(value, field)?.parse()?)
}

pub fn list_of<'a>(value: &'a Value, field: &str) -> Result<&'a Vec<Value>> {
    value[field]
        .as_array()
        .with_context(|| format!("`{field}` listesi yok"))
}

fn pair_of(value: &Value) -> Result<Cell> {
    match value.as_array().map(Vec::as_slice) {
        Some([Value::String(id), Value::String(who)]) => Ok((id.clone(), who.clone())),
        _ => bail!("hücre `[kimlik, tahminci]` biçiminde değil"),
    }
}

pub struct Event {
    pub seq: u64,
    pub kind: String,
    pub body: Value,
    pub bytes: Vec<u8>,
    pub sig: Vec<u8>,
    pub dir: PathBuf,
}

impl Event {
    pub fn load(dir: &Path) -> Result<Self> {
        let bytes = fs::read(dir.join("event.json"))?;
        let sig = fs::read(dir.join("event.sig"))?;
        let body: Value = serde_json::from_slice(&bytes)?;
        // Yinelenen anahtar, boşluk ve standart dışı sayı burada yakalanır.
        ensure!(
            canonical(&body) == bytes,
            "event.json standart biçimde değil"
        );
        Ok(Self {
            seq: body["seq"].as_u64().context("`seq` yok")?,
            kind: str_of(&body, "type")?.to_owned(),
            body,
            bytes,
            sig,
            dir: dir.to_owned(),
        })
    }

    pub fn payload(&self) -> &Value {
        &self.body["payload"]
    }

    pub fn dir_name(&self) -> String {
        format!("{:06}-{}", self.seq, self.kind)
    }

    pub fn cells(&self) -> Result<Vec<Cell>> {
        match self.kind.as_str() {
            "forecast" => {
                let mut out = Vec::new();
                for item in list_of(self.payload(), "items")? {
                    let id = str_of(item, "forecast_id")?;
                    let p_up = item["p_up"].as_object().context("`p_up` yok")?;
                    for (who, p) in p_up {
                        let p = p.as_f64().context("olasılık sayı değil")?;
                        ensure!((0.0..=1.0).contains(&p), "olasılık 0–1 dışında");
                        out.push((id.to_owned(), who.clone()));
                    }
                }
                ensure!(!out.is_empty(), "boş tahmin");
                Ok(out)
            }
            "missed" => list_of(self.payload(), "cells")?
                .iter()
                .map(pair_of)
                .collect(),
            _ => Ok(Vec::new()),
        }
    }
}

pub struct Target {
    pub series: String,
    pub asset: String,
    pub base_session: Date,
    pub end_session: Date,
    pub deadline: Timestamp,
    pub settle_due: Timestamp,
    /// Sanal bahsi belirleyen tahminci.
    pub official: String,
}

pub enum CellState {
    Forecast { seq: u64, p: f64, p0: f64 },
    Missed { seq: u64 },
}

pub struct Settled {
    pub seq: u64,
    pub item: Value,
}

struct ModelChange {
    slot: String,
    model: String,
    effective: String,
    /// Halefin çalıştırma ayarı; kayıttaki ilk model için boştur.
    run: Option<Slot>,
}

/// Olaylar sırayla uygulanarak oluşur; ekleme ve doğrulama aynı kuralları kullanır.
#[derive(Default)]
pub struct State {
    pub count: u64,
    pub prev: Option<String>,
    pub keys: BTreeMap<String, VerifyingKey>,
    pub series: BTreeSet<String>,
    pub targets: BTreeMap<String, Target>,
    pub matrix: BTreeSet<Cell>,
    pub cells: BTreeMap<Cell, CellState>,
    /// Hedefin ilk yayımlanan kalemi; kontrat, baz ve `p0` burada kilitlenir.
    pub items: BTreeMap<String, Value>,
    pub settled: BTreeMap<String, Settled>,
    pub corrected: usize,
    pub errata: Vec<String>,
    pub experts: Book,
    active: String,
    models: Vec<ModelChange>,
}

impl State {
    pub fn apply(&mut self, ev: &Event) -> Result<()> {
        let body = &ev.body;
        ensure!(body["schema"] == SCHEMA, "bilinmeyen şema");
        ensure!(
            ev.seq == self.count + 1,
            "sıra bozuk: {} beklenirdi",
            self.count + 1
        );
        ensure!(
            str_of(body, "prev_sha256")? == self.prev.as_deref().unwrap_or(ZERO),
            "zincir kopuk: önceki olayın özeti farklı"
        );
        time_of(body, "created_at")?;
        str_of(body, "code_commit")?;
        let id = str_of(body, "key_id")?;
        if ev.seq == 1 {
            ensure!(ev.kind == "registration", "ilk olay `registration` olmalı");
            let key = VerifyingKey::from_public_key_pem(str_of(ev.payload(), "public_key_pem")?)?;
            self.active = key_id(&key)?;
            self.keys.insert(self.active.clone(), key);
        }
        ensure!(
            self.keys.contains_key(id),
            "defterde tanımlı olmayan anahtar"
        );
        ensure!(id == self.active, "devredilmiş eski anahtarla imzalanmış");
        let key = self
            .keys
            .get(id)
            .context("defterde tanımlı olmayan anahtar")?;
        key.verify(&ev.bytes, &Signature::from_der(&ev.sig)?)
            .map_err(|_| anyhow!("imza geçersiz"))?;
        match ev.kind.as_str() {
            "registration" => self.register(ev.payload())?,
            "forecast" => {
                self.claim(ev)?;
                for item in list_of(ev.payload(), "items")? {
                    self.publish(ev.seq, item)?;
                }
            }
            "missed" => {
                for cell in self.claim(ev)? {
                    self.cells.insert(cell, CellState::Missed { seq: ev.seq });
                }
            }
            "settlement" => {
                for item in list_of(ev.payload(), "items")? {
                    let id = str_of(item, "forecast_id")?;
                    ensure!(self.targets.contains_key(id), "kayıtsız hedef: {id}");
                    ensure!(!self.settled.contains_key(id), "ikinci sonuç: {id}");
                    self.settle(ev.seq, id, item);
                }
            }
            "correction" => self.correct(ev)?,
            "key_add" => {
                let pem = str_of(ev.payload(), "public_key_pem")?;
                let key = VerifyingKey::from_public_key_pem(pem)?;
                self.active = key_id(&key)?;
                ensure!(
                    self.keys.insert(self.active.clone(), key).is_none(),
                    "anahtar zaten tanımlı"
                );
            }
            "model_change" => self.change_model(ev.payload())?,
            "expert_sample" | "expert_lock" | "expert_coding" | "expert_settlement" => {
                self.experts.apply(ev.seq, &ev.kind, ev.payload())?;
            }
            "evidence" | "witness" => {
                str_of(ev.payload(), "sha256")?;
                str_of(ev.payload(), "subject")?;
            }
            other => bail!("bilinmeyen olay türü: {other}"),
        }
        self.count = ev.seq;
        self.prev = Some(sha256_hex(&ev.bytes));
        Ok(())
    }

    fn register(&mut self, payload: &Value) -> Result<()> {
        let series = str_of(payload, "series")?;
        ensure!(
            self.series.insert(series.to_owned()),
            "seri zaten kayıtlı: {series}"
        );
        let cells: Vec<Cell> = list_of(payload, "matrix")?
            .iter()
            .map(pair_of)
            .collect::<Result<_>>()?;
        for target in list_of(payload, "targets")? {
            let id = str_of(target, "forecast_id")?;
            let sole = || {
                let mut who = cells.iter().filter(|c| c.0 == id).map(|c| c.1.clone());
                who.next().filter(|_| who.next().is_none())
            };
            let official = target["official"].as_str().map(str::to_owned).or_else(sole);
            let entry = Target {
                series: series.to_owned(),
                asset: str_of(target, "asset")?.to_owned(),
                base_session: str_of(target, "base_session")?.parse()?,
                end_session: str_of(target, "end_session")?.parse()?,
                deadline: time_of(target, "deadline")?,
                settle_due: time_of(target, "settle_due")?,
                official: official.with_context(|| format!("{id}: resmî tahminci yok"))?,
            };
            ensure!(
                self.targets.insert(id.to_owned(), entry).is_none(),
                "hedef iki kez kayıtlı: {id}"
            );
        }
        for cell in cells {
            ensure!(
                self.targets.contains_key(&cell.0),
                "matriste hedefi olmayan hücre"
            );
            ensure!(self.matrix.insert(cell), "matriste yinelenen hücre");
        }
        if let Some(models) = payload["models"].as_object() {
            for (slot, model) in models {
                self.models.push(ModelChange {
                    slot: slot.clone(),
                    model: model.as_str().context("model adı metin değil")?.to_owned(),
                    effective: String::new(),
                    run: None,
                });
            }
        }
        Ok(())
    }

    /// Hücrelerin kayıtlı ve boş olduğunu denetler.
    fn claim(&self, ev: &Event) -> Result<BTreeSet<Cell>> {
        let mut seen = BTreeSet::new();
        for cell in ev.cells()? {
            ensure!(self.matrix.contains(&cell), "kayıtsız hücre: {cell:?}");
            ensure!(
                !self.cells.contains_key(&cell) && seen.insert(cell.clone()),
                "aynı hücreye ikinci kayıt: {cell:?}"
            );
        }
        Ok(seen)
    }

    fn publish(&mut self, seq: u64, item: &Value) -> Result<()> {
        let id = str_of(item, "forecast_id")?;
        let p0 = item["p0"].as_f64().context("`p0` yok")?;
        ensure!(p0 > 0.0 && p0 < 1.0, "`p0` 0–1 dışında");
        if let Some(first) = self.items.get(id) {
            for field in ["contract", "base", "p0"] {
                ensure!(
                    first[field] == item[field],
                    "{id}: `{field}` sonradan değişmiş"
                );
            }
        } else {
            self.items.insert(id.to_owned(), item.clone());
        }
        for (who, p) in item["p_up"].as_object().context("`p_up` yok")? {
            if let Some(model) = self.model_for(who, id) {
                ensure!(
                    item["models"][who] == model,
                    "{id}/{who}: kayıtlı model {model}"
                );
            }
            let p = p.as_f64().context("olasılık sayı değil")?;
            self.cells.insert(
                (id.to_owned(), who.clone()),
                CellState::Forecast { seq, p, p0 },
            );
        }
        Ok(())
    }

    /// Hafta kimlikleri metin sırasıyla zaman sırasındadır (`weekly-2027-W01-GC`).
    fn in_force(&self, slot: &str, forecast_id: &str) -> Option<&ModelChange> {
        self.models
            .iter()
            .rfind(|m| m.slot == slot && m.effective.as_str() <= forecast_id)
    }

    pub fn model_for(&self, slot: &str, forecast_id: &str) -> Option<&str> {
        self.in_force(slot, forecast_id).map(|m| m.model.as_str())
    }

    /// `model_change` ile gelen çalıştırma ayarı; değişiklik yoksa `None`.
    pub fn successor(&self, slot: &str, forecast_id: &str) -> Option<&Slot> {
        self.in_force(slot, forecast_id)?.run.as_ref()
    }

    fn change_model(&mut self, payload: &Value) -> Result<()> {
        let slot = str_of(payload, "forecaster")?;
        let effective = str_of(payload, "effective_from")?;
        let known = self.models.iter().any(|m| m.slot == slot);
        ensure!(known, "kayıtlı olmayan AI tahmincisi: {slot}");
        str_of(payload, "source")?;
        str_of(payload, "source_sha256")?;
        let late = self
            .cells
            .keys()
            .any(|(id, who)| who == slot && id.as_str() >= effective);
        ensure!(!late, "model değişikliği yayımlanmış haftaya uygulanamaz");
        let run: Slot = serde_json::from_value(payload["run"].clone()).context("`run`")?;
        self.models.push(ModelChange {
            slot: slot.to_owned(),
            model: run.model.clone(),
            effective: effective.to_owned(),
            run: Some(run),
        });
        Ok(())
    }

    fn settle(&mut self, seq: u64, id: &str, item: &Value) {
        let item = item.clone();
        self.settled.insert(id.to_owned(), Settled { seq, item });
    }

    fn correct(&mut self, ev: &Event) -> Result<()> {
        let payload = ev.payload();
        let seq = payload["corrects_seq"]
            .as_u64()
            .context("`corrects_seq` yok")?;
        str_of(payload, "reason")?;
        str_of(payload, "source_sha256")?;
        let created = time_of(&ev.body, "created_at")?;
        if payload.get("coding").is_some() {
            match self.experts.correct(ev.seq, seq, created, payload)? {
                Some(late) => self.errata.push(late),
                None => self.corrected += 1,
            }
        }
        for item in list_of(payload, "items")? {
            let id = str_of(item, "forecast_id")?;
            let old = self.settled.get(id);
            ensure!(
                old.is_some_and(|s| s.seq == seq),
                "{id}: düzeltilecek sonuç yok"
            );
            if self
                .data_lock(&self.targets[id].series)
                .is_some_and(|t| created >= t)
            {
                self.errata.push(format!(
                    "{id}: veri kilidinden sonra düzeltme, olay {}",
                    ev.seq
                ));
                continue;
            }
            self.settle(ev.seq, id, item);
            self.corrected += 1;
        }
        Ok(())
    }

    /// Serinin son hedefinin vadesinden 14 gün sonra düzeltme kabul edilmez.
    pub fn data_lock(&self, series: &str) -> Option<Timestamp> {
        let mine = self.targets.values().filter(|t| t.series == series);
        mine.map(|t| t.settle_due).max()
    }

    /// Damga anı kuralları; ekleme ve doğrulama aynı denetimi yapar.
    pub fn check_stamp(&self, ev: &Event, stamped: Timestamp) -> Result<()> {
        for (id, _) in ev.cells()? {
            let deadline = self.targets.get(&id).context("kayıtsız hedef")?.deadline;
            if ev.kind == "missed" {
                ensure!(stamped >= deadline, "{id}: son andan önce `missed`");
            } else {
                ensure!(
                    stamped < deadline,
                    "{id}: damga son andan sonra ({stamped} >= {deadline})"
                );
            }
        }
        let correction = ev.kind == "correction";
        if !correction && ev.kind != "settlement" {
            return Ok(());
        }
        for item in list_of(ev.payload(), "items")? {
            let id = str_of(item, "forecast_id")?;
            let target = self.targets.get(id).context("kayıtsız hedef")?;
            let end = match item["end"]["date"].as_str() {
                Some(day) => day.parse()?,
                None => target.end_session,
            };
            ensure!(
                prices::finalized(end, &target.asset, stamped)?,
                "{id}: sonuç kapanıştan önce damgalanmış"
            );
            if correction {
                // `created_at` geriye yazılarak veri kilidi aşılamaz.
                let lock = self.data_lock(&target.series).context("hedefsiz seri")?;
                ensure!(
                    time_of(&ev.body, "created_at")? >= lock || stamped < lock,
                    "{id}: düzeltme veri kilidinden sonra damgalanmış"
                );
            }
        }
        Ok(())
    }

    /// Bir tahmin olayının tabi olduğu en erken son an.
    pub fn deadline(&self, ev: &Event) -> Result<Option<Timestamp>> {
        let cells = ev.cells()?;
        Ok(cells
            .iter()
            .filter_map(|(id, _)| self.targets.get(id))
            .map(|t| t.deadline)
            .min())
    }
}

pub fn events_dir(root: &Path) -> PathBuf {
    root.join("ledger/events")
}

pub fn event_dirs(root: &Path) -> Result<Vec<PathBuf>> {
    let mut dirs = Vec::new();
    for entry in fs::read_dir(events_dir(root))? {
        let path = entry?.path();
        if path.is_dir() {
            dirs.push(path);
        } else {
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            ensure!(
                name == ".gitkeep",
                "ledger/events içinde beklenmeyen dosya: {name}"
            );
        }
    }
    dirs.sort();
    Ok(dirs)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    Signed,
    RekorStored,
    Renamed,
}

pub struct Ledger {
    pub root: PathBuf,
    pub key_path: PathBuf,
    pub tsa_urls: Vec<(&'static str, String)>,
    pub rekor_url: String,
    /// Aşamalar arasında çağrılır; kesinti testleri burada süreci durdurur.
    pub on_stage: Box<dyn Fn(Stage)>,
}

impl Ledger {
    pub fn open(root: impl Into<PathBuf>, key_path: Option<PathBuf>) -> Self {
        let root = root.into();
        Self {
            key_path: key_path.unwrap_or_else(|| root.join("private/keys/signing.pem")),
            root,
            tsa_urls: tsa::NAMES
                .map(|n| (n, tsa::default_url(n).to_owned()))
                .to_vec(),
            rekor_url: rekor::DEFAULT_URL.to_owned(),
            on_stage: Box::new(|_| {}),
        }
    }

    pub fn signing_key(&self) -> Result<SigningKey> {
        let mode = fs::metadata(&self.key_path)
            .with_context(|| format!("anahtar yok: {}", self.key_path.display()))?
            .permissions()
            .mode();
        ensure!(mode & 0o077 == 0, "anahtar dosyası izni 600 olmalı");
        let pem = fs::read_to_string(&self.key_path)?;
        Ok(SecretKey::from_sec1_pem(&pem)?.into())
    }

    pub fn state(&self) -> Result<State> {
        let mut state = State::default();
        for dir in event_dirs(&self.root)? {
            let ev = Event::load(&dir)?;
            state.apply(&ev).with_context(|| ev.dir_name())?;
        }
        Ok(state)
    }

    fn lock(&self) -> Result<File> {
        let private = self.root.join("private");
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&private)?;
        let file = File::create(private.join("ledger.lock"))?;
        file.lock()?;
        Ok(file)
    }

    /// Yarım kalan olayı aynı baytlar ve aynı imzayla tamamlar.
    pub fn resume(&self) -> Result<()> {
        let _lock = self.lock()?;
        self.resume_locked()
    }

    fn resume_locked(&self) -> Result<()> {
        let outbox = self.root.join("private/outbox");
        if outbox.is_dir() {
            for entry in fs::read_dir(&outbox)? {
                let path = entry?.path();
                if path.extension().is_some() {
                    // İmza öncesi kesinti: hiçbir yere gönderilmemiş taslak.
                    fs::remove_dir_all(&path)?;
                    continue;
                }
                let state = self.state()?;
                self.complete(&state, &path)?;
            }
        }
        self.publish()
    }

    /// Olayı imzalar, damgalatır, Rekor'a yazar, deftere taşır ve yayımlar.
    pub fn append(&self, kind: &str, payload: Value) -> Result<String> {
        let _lock = self.lock()?;
        self.resume_locked()?;
        self.ensure_code_committed()?;
        let state = self.state()?;
        let key = self.signing_key()?;
        let body = json!({
            "schema": SCHEMA,
            "seq": state.count + 1,
            "type": kind,
            "key_id": key_id(key.verifying_key())?,
            "created_at": Timestamp::now().round(Unit::Second)?.to_string(),
            "prev_sha256": state.prev.as_deref().unwrap_or(ZERO),
            "code_commit": self.git(&["rev-parse", "HEAD"])?.trim(),
            "payload": payload,
        });
        let bytes = canonical(&body);
        let sig: Signature = key.sign(&bytes);
        let name = format!("{:06}", state.count + 1);
        let outbox = self.root.join("private/outbox");
        fs::create_dir_all(&outbox)?;
        let draft = outbox.join(format!("{name}.tmp"));
        fs::create_dir(&draft)?;
        write_synced(&draft.join("event.json"), &bytes)?;
        write_synced(&draft.join("event.sig"), sig.to_der().as_bytes())?;
        File::open(&draft)?.sync_all()?;

        let check = || -> Result<Event> {
            let ev = Event::load(&draft)?;
            self.state()?.apply(&ev)?;
            if kind == "forecast" {
                let deadline = state.deadline(&ev)?.context("son an yok")?;
                ensure!(Timestamp::now() < deadline, "son an geçti: {deadline}");
            }
            Ok(ev)
        };
        let ev = match check() {
            Ok(ev) => ev,
            Err(e) => {
                fs::remove_dir_all(&draft)?;
                return Err(e);
            }
        };
        let ready = outbox.join(&name);
        fs::rename(&draft, &ready)?;
        File::open(&outbox)?.sync_all()?;
        (self.on_stage)(Stage::Signed);
        self.complete(&state, &ready)?;
        self.publish()?;
        Ok(ev.dir_name())
    }

    fn complete(&self, state: &State, dir: &Path) -> Result<()> {
        let ev = Event::load(dir)?;
        let trust = self.root.join("ledger/trust");
        let mut stamps = Vec::new();
        for (name, url) in &self.tsa_urls {
            let root = trust.join(format!("{name}.pem"));
            let stamped = if dir.join(format!("{name}.tsr")).is_file() {
                tsa::verify(dir, name, &root)
            } else {
                tsa::stamp(dir, name, url, &root)
            };
            match stamped {
                Ok(at) => stamps.push(at),
                Err(e) => {
                    eprintln!("UYARI {name}: {e:#}");
                    let _ = fs::remove_file(dir.join(format!("{name}.tsq")));
                    let _ = fs::remove_file(dir.join(format!("{name}.tsr")));
                }
            }
        }
        let first = *stamps
            .iter()
            .min()
            .context("hiçbir TSA damgası alınamadı; olay deftere girmedi")?;
        if let Err(e) = state.check_stamp(&ev, first) {
            let rejected = self.root.join("private/rejected");
            fs::create_dir_all(&rejected)?;
            let to = rejected.join(format!("{:06}-{}", ev.seq, first.as_second()));
            fs::rename(dir, &to)?;
            return Err(e.context("olay deftere girmedi"));
        }
        let mut key = state.keys.get(str_of(&ev.body, "key_id")?).cloned();
        if ev.seq == 1 {
            key = Some(VerifyingKey::from_public_key_pem(str_of(
                ev.payload(),
                "public_key_pem",
            )?)?);
        }
        let key = key.context("anahtar defterde yok")?;
        self.store_rekor(dir, &ev, &key);
        (self.on_stage)(Stage::RekorStored);
        evidence(dir, &ev, &key, &trust)?;
        File::open(dir)?.sync_all()?;
        let parent = events_dir(&self.root);
        fs::rename(dir, parent.join(ev.dir_name()))?;
        File::open(&parent)?.sync_all()?;
        (self.on_stage)(Stage::Renamed);
        Ok(())
    }

    fn store_rekor(&self, dir: &Path, ev: &Event, key: &VerifyingKey) -> bool {
        let path = dir.join("rekor.json");
        if path.is_file() {
            return true;
        }
        let attempt = || -> Result<()> {
            let entry = rekor::upload(&self.rekor_url, &ev.bytes, &ev.sig, key)?;
            let pem = fs::read_to_string(self.root.join("ledger/trust/rekor.pub"))?;
            rekor::verify(&entry, &ev.bytes, &ev.sig, key, &pem)?;
            // Yarım yazılmış dosya kalmaması için ada göre taşınır.
            let tmp = self.root.join("private/rekor.json.tmp");
            write_synced(&tmp, &canonical(&entry))?;
            Ok(fs::rename(&tmp, &path)?)
        };
        match attempt() {
            Ok(()) => true,
            Err(e) => {
                eprintln!("UYARI Rekor: {e:#}");
                false
            }
        }
    }

    /// Yalnız eksik `rekor.json` dosyalarını ekler; olayın kendisine dokunmaz.
    pub fn backfill_rekor(&self) -> Result<usize> {
        let _lock = self.lock()?;
        self.resume_locked()?;
        let state = self.state()?;
        let mut added = 0;
        for dir in event_dirs(&self.root)? {
            let ev = Event::load(&dir)?;
            let key = &state.keys[str_of(&ev.body, "key_id")?];
            if !dir.join("rekor.json").is_file() && self.store_rekor(&dir, &ev, key) {
                added += 1;
            }
        }
        self.publish()?;
        Ok(added)
    }

    fn git(&self, args: &[&str]) -> Result<String> {
        let out = Command::new("git")
            .arg("-C")
            .arg(&self.root)
            .args(args)
            .output()?;
        ensure!(
            out.status.success(),
            "git {}: {}",
            args[0],
            String::from_utf8_lossy(&out.stderr).trim()
        );
        Ok(String::from_utf8(out.stdout)?)
    }

    fn ensure_code_committed(&self) -> Result<()> {
        let mut args = vec!["status", "--porcelain", "--"];
        args.extend(FROZEN);
        let dirty = self.git(&args)?;
        ensure!(
            dirty.is_empty(),
            "commit edilmemiş değişiklik var:\n{dirty}"
        );
        Ok(())
    }

    /// Defteri commit edip gönderir. Git hatası olayı geçersiz kılmaz; sonraki çalışma dener.
    fn publish(&self) -> Result<()> {
        // Elektrik kesintisinden kalan git kilidi. Yeni kilit başka bir git sürecinindir.
        let stale = self.root.join(".git/index.lock");
        let old = |m: fs::Metadata| m.modified().ok()?.elapsed().ok();
        if fs::metadata(&stale)
            .ok()
            .and_then(old)
            .is_some_and(|age| age > Duration::from_secs(600))
        {
            fs::remove_file(&stale)?;
        }
        let pending = self.git(&["status", "--porcelain", "-uall", "--", "ledger/events"])?;
        let names: BTreeSet<&str> = pending
            .lines()
            .filter_map(|l| {
                l.get(3..)?
                    .strip_prefix("ledger/events/")?
                    .split('/')
                    .next()
            })
            .collect();
        if !names.is_empty() {
            let message = format!(
                "ledger: {}",
                names.iter().copied().collect::<Vec<_>>().join(", ")
            );
            let commit = ["commit", "-q", "-m", &message, "--", "ledger/events"];
            let done = self.git(&["add", "--", "ledger/events"]);
            if let Err(e) = done.and_then(|_| self.git(&commit)) {
                eprintln!("UYARI commit edilemedi, sonraki çalışmada denenecek: {e:#}");
                return Ok(());
            }
        }
        let Ok(remote) = self.git(&["remote", "get-url", "origin"]) else {
            return Ok(());
        };
        if let Err(e) = self.git(&["push", "-q", "origin", "HEAD:main"]) {
            eprintln!("UYARI GitHub'a gönderilemedi, sonraki çalışmada denenecek: {e:#}");
            return Ok(());
        }
        if let Some(repo) = remote
            .trim()
            .trim_end_matches(".git")
            .split_once("github.com")
        {
            let repo = repo.1.trim_start_matches([':', '/']);
            for name in names {
                archive(&format!(
                    "https://raw.githubusercontent.com/{repo}/main/ledger/events/{name}/event.json"
                ));
            }
        }
        Ok(())
    }
}

/// Olayın GitHub adresini web.archive.org'a kaydettirir; başarısızlık engellemez.
fn archive(url: &str) {
    let saved = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(90))
        .build()
        .and_then(|c| c.get(format!("https://web.archive.org/save/{url}")).send())
        .and_then(|r| r.error_for_status());
    match saved {
        Ok(_) => eprintln!("web.archive.org: kaydedildi {url}"),
        Err(e) => eprintln!("UYARI web.archive.org: {e}"),
    }
}

fn write_synced(path: &Path, data: &[u8]) -> Result<()> {
    let mut file = File::create(path)?;
    file.write_all(data)?;
    file.sync_all()?;
    Ok(())
}

/// Yeni ECDSA P-256 anahtarı üretir; var olanın üzerine yazmaz.
pub fn keygen(path: &Path) -> Result<String> {
    ensure!(!path.exists(), "anahtar zaten var: {}", path.display());
    if let Some(dir) = path.parent() {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
    }
    let out = Command::new("openssl")
        .args(["ecparam", "-name", "prime256v1", "-genkey", "-noout"])
        .output()?;
    ensure!(out.status.success(), "openssl ecparam başarısız");
    let key: SigningKey = SecretKey::from_sec1_pem(std::str::from_utf8(&out.stdout)?)?.into();
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(&out.stdout)?;
    file.sync_all()?;
    key_id(key.verifying_key())
}

pub fn public_pem(key: &VerifyingKey) -> Result<String> {
    Ok(key.to_public_key_pem(LineEnding::LF)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_form_rejects_duplicates_and_reordering() {
        let dir = tempfile::tempdir().unwrap();
        let load = |text: &str| {
            fs::write(dir.path().join("event.json"), text).unwrap();
            fs::write(dir.path().join("event.sig"), "").unwrap();
            Event::load(dir.path())
        };
        assert!(load("{\"seq\":1,\"type\":\"x\"}\n").is_ok());
        assert!(load("{\"type\":\"x\",\"seq\":1}\n").is_err());
        assert!(load("{\"seq\":1,\"seq\":1,\"type\":\"x\"}\n").is_err());
        assert!(load("{\"seq\":1,\"type\":\"x\"}").is_err());
        assert!(load("{\"seq\":1,\"type\":\"x\",\"v\":0.50}\n").is_err());
        assert!(load("{\"seq\":1,\"type\":\"x\",\"v\":NaN}\n").is_err());
    }
}
