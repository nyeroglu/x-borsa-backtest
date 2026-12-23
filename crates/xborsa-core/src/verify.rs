//! `xborsa verify`: defterin bağımsız denetimi.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

use anyhow::{Context, Result, ensure};
use jiff::Timestamp;
use p256::ecdsa::VerifyingKey;
use serde_json::Value;

use crate::{
    experts,
    ledger::{CellState, Event, State, event_dirs, list_of, sha256_hex, str_of, time_of},
    prices, rekor, santa, settle, source, tsa, weekly,
};

pub struct Evidence {
    /// Geçerli damgaların en erkeni.
    pub stamped: Timestamp,
    pub rekor: Option<rekor::Entry>,
}

impl Evidence {
    pub fn timely(&self, deadline: Timestamp) -> bool {
        self.stamped < deadline && self.rekor.as_ref().is_some_and(|r| r.integrated < deadline)
    }
}

/// Klasördeki bütün kanıtlar geçerli olmalı; en az bir TSA damgası şarttır.
pub fn evidence(dir: &Path, ev: &Event, key: &VerifyingKey, trust: &Path) -> Result<Evidence> {
    let mut stamps = Vec::new();
    for name in tsa::NAMES {
        if dir.join(format!("{name}.tsr")).exists() {
            let root = trust.join(format!("{name}.pem"));
            stamps.push(tsa::verify(dir, name, &root).with_context(|| format!("{name} damgası"))?);
        }
    }
    let stamped = stamps.into_iter().min().context("TSA damgası yok")?;
    let path = dir.join("rekor.json");
    let rekor = if path.exists() {
        let entry: Value = serde_json::from_slice(&fs::read(path)?)?;
        let pem = fs::read_to_string(trust.join("rekor.pub"))?;
        Some(rekor::verify(&entry, &ev.bytes, &ev.sig, key, &pem)?)
    } else {
        None
    };
    Ok(Evidence { stamped, rekor })
}

#[derive(Default)]
pub struct Report {
    pub errors: Vec<String>,
    pub unauditable: Vec<String>,
    pub notes: Vec<String>,
    pub events: u64,
    pub head: String,
    pub key_ids: Vec<String>,
    pub planned: usize,
    pub published: usize,
    pub unproven: usize,
    pub missed: usize,
    pub pending: usize,
    pub invalid: usize,
    pub right: usize,
    pub wrong: usize,
    pub corrected: usize,
    pub bet_net: f64,
    /// HESAP: özelliklerden ve fiyatlardan yeniden üretilemeyen kayıtlar.
    pub math: Vec<String>,
    /// Özel ayrıntı olmadan yeniden hesaplanamayan uzman olayları.
    pub needs_private: Vec<String>,
    /// KAYNAK: istenmediyse `None`.
    pub source: Option<source::Checks>,
    pub online: bool,
}

impl Report {
    pub fn exit_code(&self) -> u8 {
        let source = self.source.as_ref();
        let ok = self.errors.is_empty()
            && self.math.is_empty()
            && source.is_none_or(|s| s.errors.is_empty());
        let complete = self.unauditable.is_empty() && source.is_none_or(|s| s.failed.is_empty());
        match (ok, complete) {
            (false, _) => 1,
            (true, false) => 2,
            (true, true) => 0,
        }
    }

    pub fn print(&self) {
        for note in &self.notes {
            println!("  {note}");
        }
        for e in &self.errors {
            println!("  HATA: {e}");
        }
        for e in &self.unauditable {
            println!("  DENETLENEMEDİ: {e}");
        }
        let verdict = verdict(&self.errors, &self.unauditable);
        let online = if self.online {
            ""
        } else {
            " (Rekor araması yapılmadı; --online kullanın)"
        };
        println!("KAYIT: {verdict}{online}");
        for e in &self.math {
            println!("  HATA: {e}");
        }
        println!("HESAP: {}", verdict_of(&self.math));
        if !self.needs_private.is_empty() {
            println!(
                "UZMAN HESABI: DENETLENMEDİ ({} olay özel ayrıntı ister)",
                self.needs_private.len()
            );
        }
        match &self.source {
            None => println!("KAYNAK: DENETLENMEDİ (--source kullanın)"),
            Some(s) => s.print(),
        }
        for id in &self.key_ids {
            println!("ANAHTAR: {id}");
        }
        println!("ZİNCİR UCU: {} ({} olay)", self.head, self.events);
        println!(
            "PLANLANAN {} | YAYIMLANAN {} | KANITSIZ {} | KAÇIRILAN {} | GEÇERSİZ {} | BEKLEYEN {} | YÖN DOĞRU {} | YÖN YANLIŞ {} | DÜZELTİLEN {} | BAHİS NET {:+.2}",
            self.planned,
            self.published,
            self.unproven,
            self.missed,
            self.invalid,
            self.pending,
            self.right,
            self.wrong,
            self.corrected,
            self.bet_net
        );
    }
}

fn verdict(errors: &[String], unauditable: &[String]) -> &'static str {
    match (errors.is_empty(), unauditable.is_empty()) {
        (false, _) => "BAŞARISIZ",
        (true, false) => "DENETLENEMEDİ",
        (true, true) => "GEÇTİ",
    }
}

fn verdict_of(errors: &[String]) -> &'static str {
    verdict(errors, &[])
}

/// Denetlenmiş defter: rapor, durum, olaylar ve kanıtları.
pub struct Audit {
    pub report: Report,
    pub state: State,
    pub events: Vec<Event>,
    pub proofs: BTreeMap<u64, Evidence>,
}

pub fn run(root: &Path, online: Option<&str>, source: bool, now: Timestamp) -> Audit {
    let mut report = Report {
        online: online.is_some(),
        ..Report::default()
    };
    let mut state = State::default();
    let mut events = Vec::new();
    let mut proofs = BTreeMap::new();
    if let Err(e) = replay(root, &mut state, &mut events, &mut proofs, &mut report) {
        report.errors.push(format!("{e:#}"));
    }
    if events.is_empty() {
        report.errors.push("defterde geçerli olay yok".into());
    }
    report.events = state.count;
    report.head = state.prev.clone().unwrap_or_else(|| "yok".into());
    report.key_ids = state.keys.keys().cloned().collect();
    audit_cells(&state, &proofs, now, &mut report);
    report.math.extend(santa::audit(root, &events));
    report.corrected = state.corrected;
    report.notes.extend(state.errata.iter().cloned());
    if let Some(url) = online {
        audit_online(url, &state, &events, &proofs, &mut report);
    }
    if source {
        report.source = Some(source::audit(root, &state, &events));
    }
    Audit {
        report,
        state,
        events,
        proofs,
    }
}

fn replay(
    root: &Path,
    state: &mut State,
    events: &mut Vec<Event>,
    proofs: &mut BTreeMap<u64, Evidence>,
    report: &mut Report,
) -> Result<()> {
    let trust = root.join("ledger/trust");
    for dir in event_dirs(root)? {
        let name = dir
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let ev = Event::load(&dir).with_context(|| name.clone())?;
        ensure!(ev.dir_name() == name, "{name}: klasör adı olayla uyuşmuyor");
        state.apply(&ev).with_context(|| name.clone())?;
        let key = &state.keys[str_of(&ev.body, "key_id")?];
        let proof = evidence(&dir, &ev, key, &trust).with_context(|| name.clone())?;
        for check in [weekly::audit(root, state, &ev), settle::audit(state, &ev)] {
            if let Err(e) = check {
                report.math.push(format!("{name}: {e:#}"));
            }
        }
        if let Err(e) = experts::audit(root, state, &ev) {
            if e.is::<experts::NeedsPrivate>() {
                report.needs_private.push(name.clone());
            } else {
                report.math.push(format!("{name}: {e:#}"));
            }
        }
        check_stamp(state, &ev, &proof).with_context(|| name.clone())?;
        if ev.kind == "registration" {
            check_files(root, ev.payload()).with_context(|| name.clone())?;
        }
        let rekor_at = proof
            .rekor
            .as_ref()
            .map_or("yok".into(), |r| r.integrated.to_string());
        report.notes.push(format!(
            "{name}: damga {} | Rekor {rekor_at}",
            proof.stamped
        ));
        for (id, who) in ev.cells()? {
            let deadline = state.targets[&id].deadline;
            if ev.kind == "missed" {
                ensure!(
                    proof.stamped >= deadline,
                    "{name}: {id} son andan önce `missed`"
                );
                continue;
            }
            ensure!(
                proof.stamped < deadline,
                "{name}: {id} son andan sonra damgalanmış"
            );
            if !proof.timely(deadline) {
                report.unproven += 1;
                report
                    .notes
                    .push(format!("{id}/{who}: ZAMANINDA TAAHHÜT KANITI YOK"));
            }
        }
        proofs.insert(ev.seq, proof);
        events.push(ev);
    }
    Ok(())
}

/// Sonuç, bitiş kapanışından önce damgalanmış olamaz; düzeltme veri kilidini
/// `created_at` alanını geriye yazarak aşamaz.
fn check_stamp(state: &State, ev: &Event, proof: &Evidence) -> Result<()> {
    let correction = ev.kind == "correction";
    if !correction && ev.kind != "settlement" {
        return Ok(());
    }
    for item in list_of(ev.payload(), "items")? {
        let id = str_of(item, "forecast_id")?;
        let target = &state.targets[id];
        let end = match item["end"]["date"].as_str() {
            Some(day) => day.parse()?,
            None => target.end_session,
        };
        ensure!(
            prices::finalized(end, &target.asset, proof.stamped)?,
            "{id}: sonuç kapanıştan önce damgalanmış"
        );
        if correction {
            let lock = state.data_lock(&target.series).context("hedefsiz seri")?;
            ensure!(
                time_of(&ev.body, "created_at")? >= lock || proof.stamped < lock,
                "{id}: düzeltme veri kilidinden sonra damgalanmış"
            );
        }
    }
    Ok(())
}

/// Kayıt olayında özeti verilen her dosya depoda aynı baytlarla durmalıdır.
fn check_files(root: &Path, payload: &Value) -> Result<()> {
    for file in list_of(payload, "files")? {
        let path = str_of(file, "path")?;
        ensure!(
            !path.starts_with('/') && !path.split('/').any(|p| p == ".."),
            "geçersiz yol: {path}"
        );
        let data = fs::read(root.join(path)).with_context(|| path.to_owned())?;
        ensure!(
            sha256_hex(&data) == str_of(file, "sha256")?,
            "{path} kayıttan sonra değişmiş"
        );
    }
    Ok(())
}

fn audit_cells(
    state: &State,
    proofs: &BTreeMap<u64, Evidence>,
    now: Timestamp,
    report: &mut Report,
) {
    report.planned = state.matrix.len();
    for cell in &state.matrix {
        let target = &state.targets[&cell.0];
        match state.cells.get(cell) {
            Some(CellState::Forecast { seq, .. }) if proofs.contains_key(seq) => {
                report.published += 1;
                let item = state.settled.get(&cell.0).map(|s| &s.item);
                match item.map(|i| i["scores"][&cell.1]["direction_ok"].as_bool()) {
                    None => report.pending += 1,
                    Some(None) => report.invalid += 1,
                    Some(Some(true)) => report.right += 1,
                    Some(Some(false)) => report.wrong += 1,
                }
            }
            Some(CellState::Missed { .. }) => report.missed += 1,
            _ if now >= target.deadline => report.errors.push(format!(
                "{}/{}: son an geçti, `forecast` veya `missed` yok",
                cell.0, cell.1
            )),
            _ => report.pending += 1,
        }
    }
    for (id, target) in &state.targets {
        if let Some(s) = state.settled.get(id) {
            report.bet_net += s.item["bet"]["pnl"].as_f64().unwrap_or_default();
        } else if now > target.settle_due {
            report
                .errors
                .push(format!("{id}: vadesi 14 gün geçti, sonuç yok"));
        }
    }
}

/// Rekor'daki kayıt kümesi ile defterdeki küme iki yönde de aynı olmalıdır.
fn audit_online(
    url: &str,
    state: &State,
    events: &[Event],
    proofs: &BTreeMap<u64, Evidence>,
    report: &mut Report,
) {
    let hashes: BTreeSet<String> = events.iter().map(|e| sha256_hex(&e.bytes)).collect();
    for (id, key) in &state.keys {
        let found = match rekor::search_by_key(url, key) {
            Ok(found) => found,
            Err(e) => {
                report
                    .unauditable
                    .push(format!("Rekor araması ({id}): {e:#}"));
                continue;
            }
        };
        let found: BTreeMap<&str, &str> = found
            .iter()
            .map(|u| (rekor::leaf_of(u), u.as_str()))
            .collect();
        let mut known = BTreeSet::new();
        for ev in events.iter().filter(|e| e.body["key_id"] == id.as_str()) {
            let Some(entry) = proofs.get(&ev.seq).and_then(|p| p.rekor.as_ref()) else {
                continue;
            };
            let leaf = rekor::leaf_of(&entry.uuid);
            known.insert(leaf);
            if !found.contains_key(leaf) {
                report.unauditable.push(format!(
                    "{}: Rekor araması bilinen kaydı döndürmedi",
                    ev.dir_name()
                ));
            }
        }
        report.notes.push(format!(
            "Rekor araması: {} kayıt, defterde {}",
            found.len(),
            known.len()
        ));
        for (leaf, uuid) in found {
            if known.contains(leaf) {
                continue;
            }
            let logged = rekor::fetch(url, uuid).and_then(|e| Ok(rekor::parse_entry(&e)?.0));
            match logged {
                Ok(entry) if hashes.contains(&entry.data_sha256) => report
                    .notes
                    .push(format!("Rekor {uuid}: defterdeki olayın ek kaydı")),
                Ok(entry) => report.errors.push(format!(
                    "DEFTER DIŞI KAYIT: Rekor {uuid}, zaman {}, özet {}",
                    entry.integrated, entry.data_sha256
                )),
                Err(e) => report.unauditable.push(format!("Rekor {uuid}: {e:#}")),
            }
        }
    }
}
