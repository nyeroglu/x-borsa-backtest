# x-borsa-backtest

Sonuç belli olmadan imzalanan piyasa tahminleri ve bunların sonradan denetimi.

Her tahmin bir olay dosyasıdır. Dosya imzalanır, bir önceki olaya özetle bağlanır, iki bağımsız kurumdan zaman damgası alır ve Sigstore Rekor'un herkese açık günlüğüne yazılır. Yanlış veya kaçırılmış tahmin de defterde kalır.

**Yatırım tavsiyesi değildir.** Puanlar yalnız tahminin isabetini ölçer; para yatırılmaz, ödül verilmez.

## İmza anahtarı

Anahtar parmak izi (açık anahtarın SubjectPublicKeyInfo DER biçiminin SHA-256 özeti), ilk kayıttan önce burada ilan edildi:

```
3abc45315623cc3b4bd1a039e02aff54257481de7312cf6973fd108448c2da33
```

Haftalık seriyi sunucunun kendi anahtarı imzalar. Yetki, ilk anahtarla imzalanan `key_add` olayıyla devredilir. Sunucu anahtarının parmak izi:

```
a428056202c5908926d73bd8bb1934330ca1c01a6f04c8df5f17022985be4f3a
```

## Kurulum ve doğrulama

Gerekenler: Rust 1.99.1, `openssl` 3 veya üstü, `git`.

```sh
git clone https://github.com/nyeroglu/x-borsa-backtest
cd x-borsa-backtest
cargo run --release -- verify --online --source
```

`--source` kapanış fiyatlarını kaynaklarından yeniden indirip sonuçları baştan hesaplar. Rust kurmadan, Docker ile:

```sh
docker build -t xborsa .
docker run --rm -v "$PWD:/repo:ro" xborsa verify --online --source
```

`demo-tamper` komutu defterin kopyasını üç şekilde bozar ve denetimin her birini yakaladığını gösterir. Tanık olarak kayıt yapmak için: [docs/tanik-rehberi.md](docs/tanik-rehberi.md).

Çıkış kodu: `0` geçti, `1` hata var, `2` denetlenemedi (Rekor araması yanıt vermedi veya eksik yanıt verdi). `2` geçti sayılmaz.

Çıktıdaki `ANAHTAR` satırları yukarıdaki parmak izleriyle aynı olmalıdır.

Komut şunları denetler: olay sırası ve zincir, imzalar, zaman damgalarının özeti, nonce değeri ve sertifika zinciri, Rekor kaydının imzası ve dahil olma kanıtı, tahminin son andan önce damgalanması, planlanan her hücrede tek kayıt bulunması ve Rekor'da defter dışı kayıt olmaması.

## Seriler

| Seri | Plan | Son an |
|---|---|---|
| Noel Baba rallisi 2026 | [docs/analysis-plan-santa.md](docs/analysis-plan-santa.md) | 24 Aralık 2026 17:00 TSİ |
| 2027 haftalık serisi | [docs/analysis-plan-weekly.md](docs/analysis-plan-weekly.md), ek analizler: [docs/ek-analiz-plani.md](docs/ek-analiz-plani.md) | Her hafta pazartesi 00:00 TSİ |

Haftalık seride 2 endeks ve 15 emtia için 52 hafta boyunca basit fiyat modelleri, X gönderi sayımı ekli model ve üç yapay zekâ modeli karşılaştırılır.

## Geriye dönük test

StockNet verisinde (2014–2015, 87 hisse) X metinleri yön tahminini iyileştirmedi: Brier 0,24991 yerine 0,24993, p = 0,56. İşlem maliyeti eklenince bütün modeller zarar etti. Sonuç `results/stocknet.json` dosyasındadır. Önceden imzalanmış tahmin değildir.

## Dosyalar

- `ledger/events/NNNNNN-<tür>/`: `event.json` (olay), `event.sig` (ECDSA P-256 imzası), `*.tsq` ve `*.tsr` (RFC 3161 damga isteği ve yanıtı), `rekor.json` (Rekor kaydı).
- `ledger/trust/`: DigiCert ve freeTSA kök sertifikaları, Rekor günlüğünün açık anahtarı. Özetleri kayıt olayındadır.
- `crates/xborsa-core`, `crates/xborsa-cli`: tahmin, kayıt, denetim. `crates/xborsa-retro`: StockNet testi. `web/`: site. `deploy/`: sunucu.
- `configs/`, `docs/`: kayıttan önce sabitlenen yapılandırma ve analiz planları.

## Sınırlar

- Rekor tahminin metnini değil özetini tutar. Metin, GitHub'a gönderildiği anda ilan edilmiş olur.
- Rekor'un arama dizini tamlığın kriptografik kanıtı değildir.
- Açıklanmamış başka bir anahtarla paralel bir zincir tutulduğu bu yöntemle dışlanamaz. Parmak izi bu riski azaltmak için ilk kayıttan önce ilan edildi.
- İmza, 5070 sayılı Kanun'daki nitelikli elektronik imza değildir.
- Zaman damgası sertifikaları 2037 ve 2040'ta dolar. Denetim, sertifikayı damganın atıldığı ana göre değerlendirir.

## Kaynaklar

Yahoo Finance, İş Yatırım (`XU100`), FRED (`SP500`), CNBC (yalnız denetim), X gönderi sayımları. Ham yanıtlar depoda yayımlanmaz, özetleri kayıt olayındadır.

Kod MIT lisanslıdır.
