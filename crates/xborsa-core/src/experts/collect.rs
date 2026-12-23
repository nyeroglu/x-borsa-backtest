//! Yayın örneklemi ve dış istemciler. Etik onay ve seri başlangıcı denetlenmeden çalışmaz.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use jiff::{Span, SpanRelativeTo, Timestamp, ToSpan, Unit, civil::Date};
use reqwest::{Url, redirect};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    DIR, config, load, random_hex,
    rules::{CODES, Claim, Config, days},
    save,
};
use crate::ledger::{list_of, sha256_hex, str_of};

pub const YOUTUBE_URL: &str = "https://www.googleapis.com/youtube/v3";
pub const GEMINI_URL: &str = "https://generativelanguage.googleapis.com/v1beta";
const APPROVAL: &str = "ethics-approval.json";

/// Yalnız [`approval`] üretir; istemciler bunu ister.
#[derive(Debug, Serialize)]
pub struct Approval {
    approved_on: Date,
    document_sha256: String,
    #[serde(skip)]
    pub(super) start: Date,
}

/// Seri, onaydan sonraki ilk ISO haftasında başlar.
pub(super) fn first_week(approved_on: Date, cfg: &Config) -> Result<Date> {
    let ahead = 7 - i64::from(approved_on.weekday().to_monday_zero_offset());
    Ok(approved_on.checked_add(days(ahead))?.max(cfg.first_monday))
}

pub fn approval(root: &Path, now: Timestamp) -> Result<Approval> {
    #[derive(Deserialize)]
    struct File {
        approved_on: Date,
        document_sha256: String,
    }
    let cfg = config(root)?;
    let file: File =
        load(&root.join(DIR).join(APPROVAL)).context("etik onay kaydı yok; video toplanmaz")?;
    let hash = &file.document_sha256;
    ensure!(
        hash.len() == 64 && hex::decode(hash).is_ok(),
        "etik onay belgesinin özeti geçersiz"
    );
    let start = first_week(file.approved_on, &cfg)?;
    ensure!(
        cfg.day(now)? >= start,
        "uzman serisi {start} haftasında başlar"
    );
    Ok(Approval {
        approved_on: file.approved_on,
        document_sha256: file.document_sha256,
        start,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Person {
    pub code: String,
    pub name: String,
    /// İzin verilen kanallar; `query` yoksa ilki kişinin kendi kanalıdır.
    pub channels: Vec<String>,
    /// Kendi kanalı olmayan kişi için arama metni.
    pub query: Option<String>,
}

/// Kişiler ve dosyanın özeti. Dosyadaki tuz, özetten adın denenerek bulunmasını önler.
pub(super) fn people(root: &Path) -> Result<(Vec<Person>, String)> {
    #[derive(Deserialize)]
    struct File {
        salt: String,
        experts: Vec<Person>,
    }
    let path = root.join(DIR).join("people.json");
    let file: File = load(&path)?;
    ensure!(
        file.experts.iter().map(|p| p.code.as_str()).eq(CODES) && file.salt.len() == 64,
        "people.json: U1–U4 ve 32 baytlık tuz gerekir"
    );
    Ok((file.experts, sha256_hex(&fs::read(path)?)))
}

/// `to_lowercase`, `İ` harfini iki karaktere böldüğü için önce bütün i'ler birleştirilir.
fn fold(text: &str) -> String {
    let plain = text.replace(['İ', 'I', 'ı'], "i").to_lowercase();
    plain.replace('\u{307}', "")
}

pub fn title_matches(title: &str, roots: &[String]) -> bool {
    let title = fold(title);
    roots.iter().any(|root| title.contains(&fold(root)))
}

/// ISO haftası veya 2026 geçmişi için ay; `to` dahil değildir.
pub(super) struct Period {
    pub id: String,
    pub from: Date,
    pub to: Date,
}

/// Taranacak dönemler: 2026 ayları ve başlamış seri haftaları.
pub(super) fn periods(cfg: &Config, start: Date, today: Date) -> Result<Vec<Period>> {
    let mut out = Vec::new();
    for month in 1..=12 {
        let from = Date::new(cfg.history_year, month, 1)?;
        out.push(Period {
            id: from.strftime("%Y-%m").to_string(),
            from,
            to: from.checked_add(1.month())?,
        });
    }
    let mut from = start;
    while from <= today.min(cfg.last_published) {
        let to = from.checked_add(days(7))?;
        let id = from.strftime("%G-W%V").to_string();
        out.push(Period { id, from, to });
        from = to;
    }
    Ok(out)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Video {
    pub video_id: String,
    pub channel_id: String,
    pub title: String,
    pub published_at: Timestamp,
    /// Canlı yayın bitene kadar 0 gelir ve yayın uygun sayılmaz.
    pub seconds: i64,
}

impl Video {
    pub(super) fn link(&self) -> String {
        format!("https://www.youtube.com/watch?v={}", self.video_id)
    }

    fn eligible(&self, channels: &[String], cfg: &Config) -> bool {
        channels.contains(&self.channel_id)
            && title_matches(&self.title, &cfg.title_roots)
            && self.seconds > cfg.longer_than_seconds
    }
}

/// Dönemin ilk uygun yayını; eşitlikte video kimliği.
pub fn pick_video<'a>(
    videos: impl Iterator<Item = &'a Video>,
    channels: &[String],
    cfg: &Config,
) -> Option<&'a Video> {
    videos
        .filter(|v| v.eligible(channels, cfg))
        .min_by_key(|v| (v.published_at, &v.video_id))
}

/// Seçilen yayının özel kaydı.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Chosen {
    pub lock_id: String,
    pub code: String,
    pub period: String,
    pub picked_at: Timestamp,
    pub video: Video,
}

impl Chosen {
    /// 2026 geçmişi: AI'a sorulmaz, yalnız betimlenir.
    pub fn history(&self) -> bool {
        !self.period.contains('W')
    }
}

/// Bir dönemin bütün adayları (dışlananlar dahil) ve kilitlenen seçimleri.
#[derive(Serialize, Deserialize)]
pub(super) struct Sample {
    pub salt: String,
    pub period: String,
    /// Kişi kodu → video kimliği → ilk görülme anı ve son bilgi.
    pub candidates: BTreeMap<String, BTreeMap<String, (Timestamp, Video)>>,
    pub picked: Vec<Chosen>,
}

/// Dönemi tarar ve kaydeder. İlk seçim sonradan değişmez.
pub(super) fn scan(
    root: &Path,
    cfg: &Config,
    period: &Period,
    now: Timestamp,
    youtube: &YouTube,
) -> Result<Sample> {
    let path = root.join(DIR).join(format!("sample/{}.json", period.id));
    let mut sample = if path.exists() {
        load(&path)?
    } else {
        Sample {
            salt: random_hex::<32>(),
            period: period.id.clone(),
            candidates: BTreeMap::new(),
            picked: Vec::new(),
        }
    };
    let (from, to) = (cfg.midnight(period.from)?, cfg.midnight(period.to)?);
    for person in people(root)?.0 {
        let list = sample.candidates.entry(person.code.clone()).or_default();
        for video in youtube.videos(&person, from, to)? {
            let seen = list.get(&video.video_id).map_or(now, |(at, _)| *at);
            list.insert(video.video_id.clone(), (seen, video));
        }
        let videos = list.values().map(|(_, v)| v);
        if !sample.picked.iter().any(|c| c.code == person.code)
            && let Some(video) = pick_video(videos, &person.channels, cfg)
        {
            sample.picked.push(Chosen {
                lock_id: random_hex::<16>(),
                code: person.code,
                period: period.id.clone(),
                picked_at: now,
                video: video.clone(),
            });
        }
        save(&path, &sample)?;
    }
    Ok(sample)
}

/// Seçimden önce görülmüş adaylar arasında kural yeniden uygulanır.
pub(super) fn audit_sample(sample: &Sample, people: &[Person], cfg: &Config) -> Result<()> {
    for person in people {
        let list = sample
            .candidates
            .get(&person.code)
            .context("kişi taranmamış")?;
        let chosen = sample.picked.iter().find(|c| c.code == person.code);
        let until = chosen.map_or(Timestamp::MAX, |c| c.picked_at);
        let seen = list.values().filter(|(at, _)| *at <= until).map(|(_, v)| v);
        ensure!(
            // Seçilen yayının başlığı sonradan değişmiş olabilir.
            pick_video(seen, &person.channels, cfg).is_none_or(|v| {
                chosen.is_some_and(|c| {
                    (c.video.published_at, &c.video.video_id) <= (v.published_at, &v.video_id)
                })
            }),
            "{}: seçim ilk uygun yayın değil",
            person.code
        );
    }
    Ok(())
}

fn client(timeout: u64) -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(timeout))
        .redirect(redirect::Policy::none())
        .build()?)
}

/// Anahtar başlıkta gider; hata iletilerindeki adreste görünmez.
fn send(request: reqwest::blocking::RequestBuilder, key: &str) -> Result<String> {
    let response = request.header("x-goog-api-key", key).send()?;
    let status = response.status();
    let body = response.text()?;
    if status != 200 {
        bail!(
            "HTTP {status}: {}",
            body.chars().take(500).collect::<String>()
        );
    }
    Ok(body)
}

pub struct YouTube {
    base_url: String,
    key: String,
    http: reqwest::blocking::Client,
}

impl YouTube {
    pub fn new(_: &Approval, base_url: String, key: String) -> Result<Self> {
        let http = client(60)?;
        Ok(Self {
            base_url,
            key,
            http,
        })
    }

    /// Sonuç sayfalarını sırayla verir; `more` yanlış dönerse durur.
    fn pages(
        &self,
        path: &str,
        params: &[(&str, &str)],
        mut more: impl FnMut(&[Value]) -> Result<bool>,
    ) -> Result<()> {
        let mut url = Url::parse_with_params(&format!("{}/{path}", self.base_url), params)?;
        let first = url.clone();
        loop {
            let body: Value = serde_json::from_str(&send(self.http.get(url), &self.key)?)?;
            let more = more(list_of(&body, "items")?)?;
            let Some(next) = body["nextPageToken"].as_str().filter(|_| more) else {
                return Ok(());
            };
            url = first.clone();
            url.query_pairs_mut().append_pair("pageToken", next);
        }
    }

    /// Kişinin `[from, to)` aralığındaki bütün yayınları.
    fn videos(&self, who: &Person, from: Timestamp, to: Timestamp) -> Result<Vec<Video>> {
        let mut ids = BTreeSet::new();
        if let Some(query) = &who.query {
            let (after, before) = (from.to_string(), to.to_string());
            let params = [
                ("part", "snippet"),
                ("type", "video"),
                ("order", "date"),
                ("maxResults", "50"),
                ("q", query),
                ("publishedAfter", &after),
                ("publishedBefore", &before),
            ];
            self.pages("search", &params, |items| {
                for item in items {
                    ids.insert(str_of(&item["id"], "videoId")?.to_owned());
                }
                Ok(true)
            })?;
        } else {
            let mut uploads = String::new();
            let params = [("part", "contentDetails"), ("id", &who.channels[0])];
            self.pages("channels", &params, |items| {
                let channel = items.first().context("kanal bulunamadı")?;
                let lists = &channel["contentDetails"]["relatedPlaylists"];
                str_of(lists, "uploads")?.clone_into(&mut uploads);
                Ok(false)
            })?;
            let params = [
                ("part", "contentDetails"),
                ("maxResults", "50"),
                ("playlistId", &uploads),
            ];
            self.pages("playlistItems", &params, |items| {
                let mut recent = false;
                for item in items.iter().map(|i| &i["contentDetails"]) {
                    // Gizli yayında tarih gelmez.
                    if let Some(at) = item["videoPublishedAt"].as_str()
                        && at.parse::<Timestamp>()? >= from
                    {
                        recent = true;
                        ids.insert(str_of(item, "videoId")?.to_owned());
                    }
                }
                // Liste yeniden eskiye gider; tamamı eski olan sayfada durulur.
                Ok(recent)
            })?;
        }
        let ids: Vec<String> = ids.into_iter().collect();
        let mut out = Vec::new();
        for chunk in ids.chunks(50) {
            let params = [("part", "snippet,contentDetails"), ("id", &chunk.join(","))];
            self.pages("videos", &params, |items| {
                for item in items {
                    let snippet = &item["snippet"];
                    let length = item["contentDetails"]["duration"].as_str();
                    out.push(Video {
                        video_id: str_of(item, "id")?.to_owned(),
                        channel_id: str_of(snippet, "channelId")?.to_owned(),
                        title: str_of(snippet, "title")?.to_owned(),
                        published_at: str_of(snippet, "publishedAt")?.parse()?,
                        seconds: length.map_or(Ok(0), seconds)?,
                    });
                }
                Ok(true)
            })?;
        }
        out.retain(|v| v.published_at >= from && v.published_at < to);
        Ok(out)
    }
}

/// ISO 8601 süresi (`PT1H2M3S`, canlı yayında `P0D`).
#[allow(clippy::cast_possible_truncation)]
fn seconds(text: &str) -> Result<i64> {
    let day = SpanRelativeTo::days_are_24_hours();
    Ok(text.parse::<Span>()?.total((Unit::Second, day))? as i64)
}

pub struct Gemini {
    base_url: String,
    key: String,
    http: reqwest::blocking::Client,
}

impl Gemini {
    pub fn new(_: &Approval, base_url: String, key: String) -> Result<Self> {
        let http = client(900)?;
        Ok(Self {
            base_url,
            key,
            http,
        })
    }

    /// Videodaki iddia adayları için ham yanıt.
    pub(super) fn extract(&self, cfg: &Config, name: &str, video: &Video) -> Result<String> {
        let prompt = cfg
            .extract
            .prompt
            .replace("{person}", name)
            .replace("{published}", &video.published_at.to_string())
            .replace("{assets}", &serde_json::to_string(&cfg.names)?);
        let body = json!({
            "contents": [{"role": "user", "parts": [
                {"fileData": {"fileUri": video.link()}},
                {"text": prompt},
            ]}],
            "generationConfig": {
                "temperature": 0,
                "mediaResolution": "MEDIA_RESOLUTION_LOW",
                "responseMimeType": "application/json",
                "responseSchema": cfg.extract.schema,
            },
        });
        let model = &cfg.extract.model;
        let url = format!("{}/models/{model}:generateContent", self.base_url);
        send(self.http.post(url).json(&body), &self.key).context("Gemini")
    }
}

pub(super) fn parse_claims(raw: &str) -> Result<Vec<Claim>> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Reply {
        claims: Vec<Claim>,
    }
    let body: Value = serde_json::from_str(raw)?;
    let answer = &body["candidates"][0];
    ensure!(answer["finishReason"] == "STOP", "yanıt tamamlanmadı");
    let text: String = list_of(&answer["content"], "parts")?
        .iter()
        .filter(|p| p["thought"] != true)
        .filter_map(|p| p["text"].as_str())
        .collect();
    let reply: Reply = serde_json::from_str(&text).context("iddia listesi geçersiz")?;
    Ok(reply.claims)
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::{super::tests::*, *};

    #[test]
    fn turkish_titles_match() {
        let roots = config(root().path()).unwrap().title_roots;
        for title in [
            "PİYASA NE DİYOR",
            "PIYASALAR",
            "BIST yorumu",
            "BİST 100",
            "ALTIN",
            "DÖVİZ",
        ] {
            assert!(title_matches(title, &roots), "{title}");
        }
        assert!(!title_matches("Üniversite tercihleri", &roots));
    }

    #[test]
    fn first_eligible_video_is_picked() {
        let cfg = config(root().path()).unwrap();
        let video = |id: &str, channel: &str, hour: u8, title: &str, seconds| Video {
            video_id: id.into(),
            channel_id: channel.into(),
            title: title.into(),
            published_at: ts(&format!("2027-02-01T{hour:02}:00:00Z")),
            seconds,
        };
        let videos = [
            video("a1", "kesit", 8, "Borsa", 900),
            video("a2", "kanal", 9, "Gezi", 900),
            video("a3", "kanal", 10, "Borsa", 180),
            video("b9", "kanal", 11, "Borsa", 181),
            video("b1", "kanal", 11, "Altın", 181),
        ];
        let pick = pick_video(videos.iter(), &["kanal".into()], &cfg);
        assert_eq!(pick.unwrap().video_id, "b1");
    }

    #[test]
    fn no_collection_without_ethics_approval() {
        let dir = root();
        let at = |text: &str| approval(dir.path(), ts(text));
        assert!(at("2027-06-01T00:00:00Z").is_err());
        approve(dir.path());
        // Seri 25 Ocak pazartesi, Türkiye saatiyle başlar.
        assert!(at("2027-01-24T20:59:59Z").is_err());
        assert!(at("2027-01-24T21:00:00Z").is_ok());
        let cfg = config(dir.path()).unwrap();
        assert_eq!(
            first_week(date(2026, 12, 1), &cfg).unwrap(),
            date(2027, 1, 4)
        );
        let monday = date(2027, 1, 25);
        assert_eq!(first_week(monday, &cfg).unwrap(), date(2027, 2, 1));
        let all = periods(&cfg, monday, date(2028, 1, 1)).unwrap();
        assert_eq!(
            (&*all[12].id, &*all.last().unwrap().id),
            ("2027-W04", "2027-W49")
        );
    }

    #[test]
    fn youtube_reads_every_page() {
        let dir = root();
        let mock = Mock::start(youtube_reply);
        let youtube = YouTube::new(&approve(dir.path()), mock.url.clone(), KEY.into()).unwrap();
        let mut who = Person {
            code: "U1".into(),
            name: String::new(),
            channels: vec!["kanal".into()],
            query: None,
        };
        let (from, to) = (ts("2027-01-31T21:00:00Z"), ts("2027-02-07T21:00:00Z"));
        let videos = youtube.videos(&who, from, to).unwrap();
        assert_eq!((videos.len(), videos[0].seconds), (2, 3723));
        who.query = Some("ad".into());
        assert_eq!(youtube.videos(&who, from, to).unwrap().len(), 2);
        assert_eq!(seconds("P0D").unwrap(), 0);
    }
}
