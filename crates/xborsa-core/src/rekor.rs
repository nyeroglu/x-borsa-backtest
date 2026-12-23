//! Sigstore Rekor v1: yükleme, arama ve çevrimdışı doğrulama.

use std::{collections::BTreeSet, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use jiff::Timestamp;
use p256::{
    ecdsa::{Signature, VerifyingKey, signature::Verifier},
    pkcs8::{DecodePublicKey, EncodePublicKey, LineEnding},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::ledger::sha256_hex;

pub const DEFAULT_URL: &str = "https://rekor.sigstore.dev";

fn client() -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(60))
        .user_agent("x-borsa-backtest")
        .build()?)
}

fn pem_b64(key: &VerifyingKey) -> Result<String> {
    Ok(B64.encode(key.to_public_key_pem(LineEnding::LF)?))
}

/// Olayı yükler. Aynı kayıt zaten varsa mevcut olanı indirir.
pub fn upload(url: &str, event: &[u8], sig: &[u8], key: &VerifyingKey) -> Result<Value> {
    let entry = json!({
        "apiVersion": "0.0.1",
        "kind": "hashedrekord",
        "spec": {
            "data": {"hash": {"algorithm": "sha256", "value": sha256_hex(event)}},
            "signature": {
                "content": B64.encode(sig),
                "publicKey": {"content": pem_b64(key)?},
            },
        },
    });
    let http = client()?;
    let res = http
        .post(format!("{url}/api/v1/log/entries"))
        .json(&entry)
        .send()?;
    match res.status().as_u16() {
        201 => Ok(res.json()?),
        409 => {
            let location = res
                .headers()
                .get("Location")
                .context("Rekor 409 yanıtında Location yok")?
                .to_str()?;
            let uuid = location.rsplit('/').next().unwrap_or_default().to_owned();
            fetch(url, &uuid)
        }
        code => bail!("Rekor {code}: {}", res.text().unwrap_or_default()),
    }
}

pub fn fetch(url: &str, uuid: &str) -> Result<Value> {
    Ok(client()?
        .get(format!("{url}/api/v1/log/entries/{uuid}"))
        .send()?
        .error_for_status()?
        .json()?)
}

pub fn search_by_key(url: &str, key: &VerifyingKey) -> Result<BTreeSet<String>> {
    Ok(client()?
        .post(format!("{url}/api/v1/index/retrieve"))
        .json(&json!({"publicKey": {"format": "x509", "content": pem_b64(key)?}}))
        .send()?
        .error_for_status()?
        .json()?)
}

/// Ağaç kimliği öneki atılmış yaprak özeti; aynı kaydın iki yazımı eşit olur.
pub fn leaf_of(uuid: &str) -> &str {
    &uuid[uuid.len().saturating_sub(64)..]
}

pub struct Entry {
    pub uuid: String,
    pub integrated: Timestamp,
    pub data_sha256: String,
}

pub fn parse_entry(entry: &Value) -> Result<(Entry, &Value, Value)> {
    let map = entry.as_object().context("Rekor kaydı nesne değil")?;
    ensure!(map.len() == 1, "Rekor kaydında tek öğe beklenir");
    let (uuid, item) = map.iter().next().expect("tek öğe");
    let body = B64.decode(item["body"].as_str().context("Rekor: body")?)?;
    let body: Value = serde_json::from_slice(&body)?;
    let data_sha256 = body["spec"]["data"]["hash"]["value"]
        .as_str()
        .context("Rekor: hash")?
        .to_owned();
    let secs = item["integratedTime"].as_i64().context("Rekor: zaman")?;
    let parsed = Entry {
        uuid: uuid.clone(),
        integrated: Timestamp::from_second(secs)?,
        data_sha256,
    };
    Ok((parsed, item, body))
}

/// Kaydın olayla eşleştiğini, SET'i, dahil olma kanıtını ve checkpoint'i doğrular.
pub fn verify(
    entry: &Value,
    event: &[u8],
    sig: &[u8],
    key: &VerifyingKey,
    log_pem: &str,
) -> Result<Entry> {
    let (parsed, item, body) = parse_entry(entry)?;
    ensure!(
        body["kind"] == "hashedrekord" && body["apiVersion"] == "0.0.1",
        "Rekor: beklenmeyen kayıt türü"
    );
    ensure!(
        parsed.data_sha256 == sha256_hex(event),
        "Rekor: olay özeti farklı"
    );
    ensure!(
        body["spec"]["data"]["hash"]["algorithm"] == "sha256",
        "Rekor: özet türü"
    );
    let signature = &body["spec"]["signature"];
    ensure!(
        signature["content"].as_str() == Some(B64.encode(sig).as_str()),
        "Rekor: imza farklı"
    );
    let pem = B64.decode(
        signature["publicKey"]["content"]
            .as_str()
            .context("Rekor: anahtar")?,
    )?;
    let logged = VerifyingKey::from_public_key_pem(std::str::from_utf8(&pem)?)?;
    ensure!(&logged == key, "Rekor: açık anahtar farklı");

    let log_key = VerifyingKey::from_public_key_pem(log_pem)?;
    let log_id = Sha256::digest(log_key.to_public_key_der()?.as_bytes());
    ensure!(
        item["logID"].as_str() == Some(hex::encode(log_id).as_str()),
        "Rekor: logID güvenilen anahtara ait değil"
    );
    let set = B64.decode(
        item["verification"]["signedEntryTimestamp"]
            .as_str()
            .context("Rekor: SET yok")?,
    )?;
    let signed = json!({
        "body": item["body"],
        "integratedTime": item["integratedTime"],
        "logID": item["logID"],
        "logIndex": item["logIndex"],
    });
    log_key
        .verify(&serde_json::to_vec(&signed)?, &Signature::from_der(&set)?)
        .context("Rekor: SET imzası geçersiz")?;

    let proof = &item["verification"]["inclusionProof"];
    let raw_body = B64.decode(item["body"].as_str().unwrap_or_default())?;
    let leaf = leaf_hash(&raw_body);
    ensure!(
        leaf_of(&parsed.uuid) == hex::encode(leaf),
        "Rekor: UUID yaprakla eşleşmiyor"
    );
    let hashes = proof["hashes"]
        .as_array()
        .context("Rekor: kanıt yok")?
        .iter()
        .map(|h| {
            Ok(hex::decode(h.as_str().context("Rekor: kanıt")?)?
                .as_slice()
                .try_into()?)
        })
        .collect::<Result<Vec<[u8; 32]>>>()?;
    let index = proof["logIndex"].as_u64().context("Rekor: indeks")?;
    let size = proof["treeSize"].as_u64().context("Rekor: ağaç boyu")?;
    let root = root_from_proof(leaf, index, size, &hashes)?;
    ensure!(
        proof["rootHash"].as_str() == Some(hex::encode(root).as_str()),
        "Rekor: dahil olma kanıtı geçersiz"
    );
    let note = proof["checkpoint"]
        .as_str()
        .context("Rekor: checkpoint yok")?;
    verify_checkpoint(note, size, &root, &log_key, &log_id)?;
    Ok(parsed)
}

fn verify_checkpoint(
    note: &str,
    size: u64,
    root: &[u8; 32],
    key: &VerifyingKey,
    log_id: &[u8],
) -> Result<()> {
    let (text, sigs) = note.split_once("\n\n").context("checkpoint biçimi")?;
    let text = format!("{text}\n");
    let mut lines = text.lines().skip(1);
    ensure!(
        lines.next().and_then(|l| l.parse().ok()) == Some(size)
            && lines.next() == Some(B64.encode(root).as_str()),
        "Rekor: checkpoint kanıtla uyuşmuyor"
    );
    let valid = sigs.lines().any(|line| {
        let Some(sig) = line.rsplit(' ').next().and_then(|s| B64.decode(s).ok()) else {
            return false;
        };
        sig.len() > 4
            && sig[..4] == log_id[..4]
            && Signature::from_der(&sig[4..]).is_ok_and(|s| key.verify(text.as_bytes(), &s).is_ok())
    });
    ensure!(valid, "Rekor: checkpoint imzası geçersiz");
    Ok(())
}

fn leaf_hash(data: &[u8]) -> [u8; 32] {
    Sha256::new()
        .chain_update([0])
        .chain_update(data)
        .finalize()
        .into()
}

/// RFC 9162 §2.1.3.2.
fn root_from_proof(leaf: [u8; 32], index: u64, size: u64, path: &[[u8; 32]]) -> Result<[u8; 32]> {
    ensure!(index < size, "Rekor: indeks ağaç dışında");
    let node = |l: &[u8; 32], r: &[u8; 32]| -> [u8; 32] {
        Sha256::new()
            .chain_update([1])
            .chain_update(l)
            .chain_update(r)
            .finalize()
            .into()
    };
    let (mut f, mut s, mut hash) = (index, size - 1, leaf);
    for sibling in path {
        ensure!(s != 0, "Rekor: kanıt fazla uzun");
        if f & 1 == 1 || f == s {
            hash = node(sibling, &hash);
            while f & 1 == 0 && f != 0 {
                f >>= 1;
                s >>= 1;
            }
        } else {
            hash = node(&hash, sibling);
        }
        f >>= 1;
        s >>= 1;
    }
    ensure!(s == 0, "Rekor: kanıt eksik");
    Ok(hash)
}
