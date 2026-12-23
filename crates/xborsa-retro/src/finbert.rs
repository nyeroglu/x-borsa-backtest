//! `candle` ile FinBERT: referans denetimi ve kaldığı yerden süren duygu çıkarımı.

use std::{
    collections::HashMap,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

use anyhow::{Context, Error, Result, ensure};
use candle_core::{DType, Device, IndexOp, Tensor};
use candle_nn::{Linear, Module, VarBuilder, linear};
use candle_transformers::models::bert::{self, BertModel};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokenizers::{EncodeOptions, Tokenizer};
use xborsa_core::ledger::sha256_hex;

use crate::{
    config::FinBert,
    fetch::{check, file_sha256, finbert_dir},
};

/// Referansla izin verilen en büyük fark (dahil değil).
const TOLERANCE: f64 = 1e-3;

#[derive(Clone, Copy, ValueEnum)]
pub enum DeviceKind {
    Cpu,
    Metal,
    Cuda,
}

impl DeviceKind {
    fn open(self) -> Result<Device> {
        Ok(match self {
            Self::Cpu => Device::Cpu,
            Self::Metal => Device::new_metal(0)?,
            Self::Cuda => Device::new_cuda(0)?,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Metal => "metal",
            Self::Cuda => "cuda",
        }
    }
}

/// Olumlu, olumsuz, nötr.
pub type Probs = [f64; 3];

pub struct Model {
    tokenizer: Tokenizer,
    bert: BertModel,
    pooler: Linear,
    classifier: Linear,
    device: Device,
}

impl Model {
    pub fn load(root: &Path, cfg: &FinBert, device: DeviceKind) -> Result<Self> {
        let dir = finbert_dir(root);
        for (name, expected) in &cfg.files {
            let found = file_sha256(&dir.join(name))
                .with_context(|| format!("{name} yok; önce `xborsa-retro fetch`"))?;
            check(name, expected, &found)?;
        }
        let device = device.open()?;
        let config: bert::Config = serde_json::from_slice(&fs::read(dir.join("config.json"))?)?;
        let weights = candle_core::safetensors::load(dir.join("model.safetensors"), &device)?;
        let vb = VarBuilder::from_tensors(weights, DType::F32, &device);
        let hidden = config.hidden_size;
        Ok(Self {
            tokenizer: tokenizer(&fs::read_to_string(dir.join("vocab.txt"))?, cfg.max_length)?,
            pooler: linear(hidden, hidden, vb.pp("bert.pooler.dense"))?,
            classifier: linear(hidden, 3, vb.pp("classifier"))?,
            bert: BertModel::load(vb, &config)?,
            device,
        })
    }

    fn encode(&self, texts: Vec<&str>) -> Result<Vec<Vec<u32>>> {
        let encodings = self
            .tokenizer
            .encode(texts, &EncodeOptions::default())
            .wait()
            .map_err(Error::from_boxed)?;
        Ok(encodings.iter().map(|e| e.ids().to_vec()).collect())
    }

    fn logits(&self, batch: &[&[u32]]) -> Result<Vec<[f64; 3]>> {
        let len = batch.iter().map(|ids| ids.len()).max().unwrap_or(0);
        let mut ids = Vec::with_capacity(batch.len() * len);
        let mut mask = Vec::with_capacity(batch.len() * len);
        for row in batch {
            // [PAD] kimliği 0'dır.
            ids.extend_from_slice(row);
            ids.resize(ids.len() + len - row.len(), 0);
            mask.resize(mask.len() + row.len(), 1u32);
            mask.resize(mask.len() + len - row.len(), 0);
        }
        let shape = (batch.len(), len);
        let ids = Tensor::from_vec(ids, shape, &self.device)?;
        let mask = Tensor::from_vec(mask, shape, &self.device)?;
        let hidden = self.bert.forward(&ids, &ids.zeros_like()?, Some(&mask))?;
        // Metal çarpımı bitişik bellek ister.
        let cls = hidden.i((.., 0))?.contiguous()?;
        let pooled = self.pooler.forward(&cls)?.tanh()?;
        let rows = self.classifier.forward(&pooled)?.to_vec2::<f32>()?;
        Ok(rows
            .iter()
            .map(|r| std::array::from_fn(|i| f64::from(r[i])))
            .collect())
    }
}

/// Bu sürümde `tokenizer.json` yok; aynı BERT zinciri `vocab.txt` dosyasından kurulur.
fn tokenizer(vocab: &str, max_length: usize) -> Result<Tokenizer> {
    let vocab: HashMap<&str, usize> = vocab.lines().zip(0..).collect();
    let id = |token: &str| {
        vocab
            .get(token)
            .copied()
            .context("vocab.txt: özel belirteç")
    };
    let special = ["[PAD]", "[UNK]", "[CLS]", "[SEP]", "[MASK]"]
        .iter()
        .map(|t| {
            Ok(json!({
                "id": id(t)?, "content": t, "single_word": false, "lstrip": false,
                "rstrip": false, "normalized": false, "special": true,
            }))
        })
        .collect::<Result<Vec<_>>>()?;
    let spec = json!({
        "version": "1.0",
        "truncation": {
            "direction": "Right", "max_length": max_length,
            "strategy": "LongestFirst", "stride": 0,
        },
        "padding": null,
        "added_tokens": special,
        "normalizer": {
            "type": "BertNormalizer", "clean_text": true, "handle_chinese_chars": true,
            "strip_accents": null, "lowercase": true,
        },
        "pre_tokenizer": { "type": "BertPreTokenizer" },
        "post_processor": {
            "type": "BertProcessing", "sep": ["[SEP]", id("[SEP]")?], "cls": ["[CLS]", id("[CLS]")?],
        },
        "decoder": null,
        "model": {
            "type": "WordPiece", "unk_token": "[UNK]", "continuing_subword_prefix": "##",
            "max_input_chars_per_word": 100, "vocab": vocab,
        },
    });
    tokenizers::from_str(&spec.to_string()).map_err(Error::from_boxed)
}

fn softmax(logits: [f64; 3]) -> Probs {
    let max = logits.into_iter().fold(f64::MIN, f64::max);
    let exp = logits.map(|l| (l - max).exp());
    let sum: f64 = exp.iter().sum();
    exp.map(|e| e / sum)
}

#[derive(Deserialize)]
struct Reference {
    revision: String,
    max_length: usize,
    items: Vec<ReferenceItem>,
}

#[derive(Deserialize)]
struct ReferenceItem {
    text: String,
    input_ids: Vec<u32>,
    logits: [f64; 3],
    probabilities: Probs,
}

/// 20 yapay cümlede resmî `transformers` çıktısıyla en büyük fark (logit ve olasılık).
pub fn parity(root: &Path, cfg: &FinBert, model: &Model) -> Result<f64> {
    let path = root.join("configs/retro-finbert-reference.json");
    let reference: Reference = serde_json::from_slice(&fs::read(path)?)?;
    ensure!(
        reference.revision == cfg.revision && reference.max_length == cfg.max_length,
        "referans dosyası başka bir model sürümüne ait"
    );
    ensure!(reference.items.len() == 20, "referansta 20 cümle olmalı");
    let ids = model.encode(reference.items.iter().map(|i| i.text.as_str()).collect())?;
    for (item, ids) in reference.items.iter().zip(&ids) {
        ensure!(item.input_ids == *ids, "belirteçler farklı: {}", item.text);
    }
    // Tek yığın: dolgu ve maske de denetlenmiş olur.
    let batch: Vec<&[u32]> = ids.iter().map(Vec::as_slice).collect();
    let mut worst = 0f64;
    for (item, logits) in reference.items.iter().zip(model.logits(&batch)?) {
        let probs = softmax(logits);
        for i in 0..3 {
            let diff = (logits[i] - item.logits[i])
                .abs()
                .max((probs[i] - item.probabilities[i]).abs());
            ensure!(
                diff < TOLERANCE,
                "referanstan fark {diff:e} (sınır {TOLERANCE:e}): {}",
                item.text
            );
            worst = worst.max(diff);
        }
    }
    Ok(worst)
}

/// Çıktı dosyasının ilk satırı; başka model veya aygıtla üretilmiş satırlar karışmaz.
#[derive(Serialize, Deserialize, Clone)]
pub struct Meta {
    pub model_sha256: String,
    pub max_length: usize,
    pub device: String,
    pub parity_max_diff: f64,
}

pub struct Sentiments {
    pub meta: Meta,
    /// Metnin SHA-256 değeri → olasılıklar.
    pub by_text: HashMap<String, Probs>,
}

fn path(root: &Path) -> PathBuf {
    root.join("artifacts/retro/sentiment.csv")
}

pub fn read(root: &Path) -> Result<Sentiments> {
    let path = path(root);
    let body = fs::read_to_string(&path)
        .with_context(|| format!("{}; önce `xborsa-retro sentiment`", path.display()))?;
    parse(&body)
}

fn parse(body: &str) -> Result<Sentiments> {
    let (head, rows) = body.split_once('\n').context("duygu dosyası: başlık yok")?;
    let meta = serde_json::from_str(head).context("duygu dosyası: başlık")?;
    let by_text = csv::ReaderBuilder::new()
        .has_headers(false)
        .from_reader(rows.as_bytes())
        .deserialize::<(String, f64, f64, f64)>()
        .map(|row| {
            let (sha, pos, neg, neu) = row?;
            Ok((sha, [pos, neg, neu]))
        })
        .collect::<Result<_>>()?;
    Ok(Sentiments { meta, by_text })
}

/// Eksik metinleri işler; her yığın dosyaya hemen eklenir.
pub fn sentiment(
    root: &Path,
    cfg: &FinBert,
    device: DeviceKind,
    batch: usize,
    texts: &[String],
) -> Result<()> {
    let model = Model::load(root, cfg, device)?;
    let parity_max_diff = parity(root, cfg, &model)?;
    println!("Referans denetimi geçti: en büyük fark {parity_max_diff:.2e}");

    let path = path(root);
    fs::create_dir_all(path.parent().context("yol")?)?;
    let mut body = if path.exists() {
        fs::read_to_string(&path)?
    } else {
        String::new()
    };
    // Kesintide yarım kalan son satır atılır.
    body.truncate(body.rfind('\n').map_or(0, |i| i + 1));
    if body.is_empty() {
        let meta = Meta {
            model_sha256: cfg.files["model.safetensors"].clone(),
            max_length: cfg.max_length,
            device: device.name().to_owned(),
            parity_max_diff,
        };
        body = serde_json::to_string(&meta)? + "\n";
    }
    let done = parse(&body)?;
    ensure!(
        done.meta.model_sha256 == cfg.files["model.safetensors"]
            && done.meta.max_length == cfg.max_length
            && done.meta.device == device.name(),
        "{} başka model veya aygıtla ({}) üretilmiş",
        path.display(),
        done.meta.device
    );
    let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
    let keep = body.len() as u64;
    if file.metadata()?.len() < keep {
        file.write_all(body.as_bytes())?;
    }
    file.set_len(keep)?;

    let todo: Vec<(String, &str)> = texts
        .iter()
        .map(|t| (sha256_hex(t.as_bytes()), t.as_str()))
        .filter(|(sha, _)| !done.by_text.contains_key(sha))
        .collect();
    let ids = model.encode(todo.iter().map(|(_, t)| *t).collect())?;
    // Benzer uzunluklar aynı yığında: daha az dolgu.
    let mut order: Vec<usize> = (0..todo.len()).collect();
    order.sort_by_key(|&i| ids[i].len());
    let mut finished = 0;
    for (n, chunk) in order.chunks(batch).enumerate() {
        let rows: Vec<&[u32]> = chunk.iter().map(|&i| ids[i].as_slice()).collect();
        let mut out = String::new();
        for (&i, logits) in chunk.iter().zip(model.logits(&rows)?) {
            let [pos, neg, neu] = softmax(logits);
            ensure!(
                (pos + neg + neu).is_finite(),
                "FinBERT sonlu olmayan değer verdi"
            );
            out += &format!("{},{pos},{neg},{neu}\n", todo[i].0);
        }
        file.write_all(out.as_bytes())?;
        finished += chunk.len();
        if n % 50 == 0 {
            println!("{finished}/{}", todo.len());
        }
    }
    file.sync_all()?;
    println!("Tamam: {} metin, {} yeni", texts.len(), todo.len());
    Ok(())
}
