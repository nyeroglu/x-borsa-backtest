# 2027 haftalık serisi: analiz planı

Bu dosya ilk haftalık tahminden önce imzalanır ve sonra değiştirilmez.

## Tahmin edilen

52 hafta boyunca her hafta 17 varlık için aynı soru sorulur: haftanın son kapanışı, önceki haftanın son kapanışından yüksek mi? Eşitlik "yükselmedi" sayılır.

- **Varlıklar:** S&P 500, BIST 100 ve 15 emtia vadeli kontratı.
- **Son an:** haftadan önceki pazar 21:00 UTC (pazartesi 00:00 TSİ). Tahmin pazarları 27 Aralık 2026 – 19 Aralık 2027. Tarihlerin tamamı `configs/weekly-2027.csv` dosyasındadır.
- **Baz ve bitiş:** borsanın kendi takvimindeki haftanın son seansı. Cuma tatilse önceki seans.
- Tahmin piyasa kapalıyken yapılır. Baz fiyatından işlem yapılamayabilir; sonuç kazanç olarak sunulmaz.

Takvimde olmayan olağanüstü kapanma, resmî kaynağıyla `configs/holidays-extra.csv` dosyasına eklenir. Bitiş son açık seansa çekilir. Hedef haftada hiç seans yoksa sonuç `void` olur.

## Tahminciler

| Ad | Endeks | Emtia | Nedir |
|---|---|---|---|
| `base` | evet | evet | Endekste geçmiş yükseliş oranı, emtiada 0,50 |
| `price` | evet | evet | Fiyat özelliklerinden L2 lojistik model |
| `price_x` | evet | hayır | `price` ile aynı özellikler ve X gönderi sayımları |
| `llm_deepseek`, `llm_gpt`, `llm_gemini` | evet | evet | `configs/llm-panel.json` içindeki modeller |

Haftada 87, yılda 4.524 tahmin hücresi vardır. `llm_median`, zamanında kanıtlı en az iki AI modelinin ortancasıdır; iki modelde aritmetik ortalamadır. Türetilmiş ölçüdür ve hücre sayısına eklenmez.

**Resmî sanal bahis:** endekste `price_x`, emtiada `price`.

### Modeller

- Getiri `ln(P_t / P_{t-h})`. `vol20`, son 20 günlük log getirinin örneklem standart sapmasıdır.
- Endeks `price`: 5, 20 ve 60 seanslık getiri ve `vol20`. S&P 500 ve BIST 100 ayrı modellerdir.
- Emtia `price`: 15 kontratta ortak tek model. Getiriler `vol20 · √h` değerine bölünür; dördüncü özellik `ln(vol20)`.
- X özellikleri cumartesi–cuma UTC haftasındandır. `T`, `P` ve `N` toplam, olumlu ve olumsuz gönderi sayılarıdır:
  - `att`: `ln(1 + T)` eksi önceki 26 haftanın ortalaması
  - `bull = ln((P + 1) / (N + 1))`; `bull_dev`: `bull` eksi 26 haftalık ortalaması; `bull_chg`: `bull` eksi önceki hafta
- X sayımları gönderi metnini okumaz. Sorgular `configs/x-queries.json` dosyasındadır; kelime eşleşmesi alaycı veya olumsuzlanmış ifadeyi ayırt etmez. Geçmiş sayımlarda sonradan silinen gönderiler bulunmaz, canlı sayımlarda bulunur.
- Ceza ağırlığı `alpha ∈ {100, 10, 1}`, genişleyen pencereli ileri doğrulamada en düşük ortalama Brier'e göre seçilir: endekste son 104, emtiada son 26 hafta. Eşitlikte büyük olan seçilir.
- Modeller 18 Aralık 2026'ya kadarki veriyle eğitilir ve 52 hafta değiştirilmez. Katsayılar, `p0` değerleri ve 2023–2026 ileri doğrulama sonucu `configs/weekly-2027-models.json` dosyasındadır. Sonuç kötü olsa da kayıt yapılır.
- Emtia modeli iki yıldan kısa bir geçmişle eğitilir ve o dönemde kontratların vadesi daha uzaktı.

- Kayıttan önce, 24 Aralık 2026'da, geçmiş testin sonucu görüldü: hiçbir endeks modeli sabit oranı geçmedi. Emtia modelinin son 26 haftada yön isabeti %44, ortalama Brier'i 0,2518 oldu (sabit 0,50: 0,2500). Zayıf ceza (10, 1, 0), katsayıları 3, 5 ve 10 ile çarpma ve 2010'dan başlayan sürekli kontrat verisi de denendi; hiçbiri 0,50'yi geçmedi ve model değiştirilmedi. Aynı gün başlangıç bir hafta öne alındı ve eğitim sonu 25 Aralık'tan 18 Aralık'a çekildi.

### AI modelleri

- Haftada model başına en fazla üç deneme yapılır; ilk geçerli yanıt bağlayıcıdır. Model hiç yanıt vermezse kalan denemeler aynı pazarın sonraki çalışmasına bırakılır. Günün son çalışmasında denemeler birer dakika arayla art arda yapılır.
- Girdi bütün modellerde aynıdır: varlık adları, tarihler, son 61 kapanış, `p0`. Modellerin araç veya internet erişimi yoktur. Genel dünya bilgilerini kullanabilirler.
- Çağrıyı yapan `omp` programı isteme günün tarihini, işletim sistemini, geçici klasör yolunu ve kısa bir genel notu ekler.
- DeepSeek modeli OrcaRouter aracılığıyla, sürümü sabit adla çağrılır; yedek model tanımlanmaz. İsteği hangi altyapının yanıtladığını aracı belirler ve bu ayrıca denetlenemez.
- Kaldırılan modelin yerine, modeli geliştiren firmanın resmî belgesindeki halefi, `model_change` olayından sonraki ilk haftada geçer. Halefin adı ve komutu bu olayda yazılıdır; komutta yalnız model değişir.

## Kontratlar

- Kontrat ve tarih listesi `configs/contracts.csv` dosyasındadır. Son işlem ve ilk bildirim gününün erken olanı, hedef cumadan en az 10 takvim günü sonra olan en yakın kontrat seçilir. Bu kontrat Yahoo'da hiç yoksa (HTTP 404) listedeki sonraki vade kullanılır; geçici hatada vade değişmez. Baz ve bitiş aynı kontrattandır.
- Yalnız şu vadeler kullanılır; diğerleri işlem hacmi düşük olduğu için dışarıdadır: GC G J M Q Z, SI H K N U Z, HG H K N U Z, PL F J N V, PA H M U Z, ZC H K N U Z, ZW H K N U Z, ZS F H K N Q U X, KC H K N U Z, SB H K N V, CC H K N U Z, CT H K N V Z. CL, BZ ve NG'de bütün aylar kullanılır.

## Fiyat ve sonuç

- **S&P 500:** Yahoo birincil, FRED ikincil. **BIST 100:** İş Yatırım birincil, Yahoo ikincil. Yönler aynıysa birincil kaynak kullanılır. Farklıysa FRED veya İş Yatırım geçerlidir. İkinci kaynak yoksa 7 gün beklenir, sonra `single_source` yazılır.
- **Emtia:** Yahoo birincil. CNBC yalnız denetimdir. Yahoo eksikse veya iki uçtan birinde fark %1'i aşarsa iki uç birden resmî CME/ICE uzlaşma fiyatıyla girilir ve belgenin özeti kaydedilir. CNBC yoksa `single_source`.
- Karar kuralı sonucun yönüne bakmaz.
- 13 gün içinde geçerli fiyat bulunamazsa sonuç `unresolved` yazılır. Her hedefin sonuç son anı bitişten 15 gün sonradır; bu tarihe kadar sonuç kaydı yoksa `verify` hata verir.
- Tahmin anında fiyat sıfır veya negatifse, 61 kapanış yoksa ya da `vol20 < 1e-8` ise hücre `missed` olur. Bitişteki sıfır veya negatif fiyat geçerli sonuçtur.
- Yanlış sonuç silinmez; `correction` ile resmî belgeye dayanarak düzeltilir. Analiz verisi son hedefin sonuç son anında kilitlenir. Daha sonraki düzeltmeler ayrıca gösterilir, H1 ve H2 değişmez.

## Skor

- `Brier = (p - y)²`, küçük olan iyidir.
- Yön: `p >= 0,50` yükseliş.
- Sanal bahis: 1 birim, `p >= p0` ise yükselişe, değilse tersine. Kazanç yükselişte `(1 - p0) / p0`, terste `p0 / (1 - p0)`, yanlışta `-1`. Yön ve bahis farklı sonuç verebilir.
- Kaçırılan bahis `-1`. `void` ve `unresolved` 0, ayrı sayılır.
- **Zamanında** demek: geçerli TSA damgası ve Rekor kaydı son andan önce. Rekor kaydı geç kalan tahmin gösterilir, bahsi gerçek sonucuyla sayılır, ama ana teste girmez.

## Hipotezler

- **H1:** `Brier(price) - Brier(price_x)`, iki endeksin haftalık ortalaması. X sayımlarının bu dondurulmuş modele katkısını ölçer.
- **H2:** `Brier(price) - Brier(llm_median)`, 17 varlığın haftalık ortalaması. İki sistemin göreli başarısıdır, ek katkı değildir. Ağırlığının %88'i emtiadadır.

Bir hipotez, ortalama fark pozitifse **ve** iki testli Holm düzeltmesinden sonra iki yönlü `p < 0,05` ise desteklenmiş sayılır. Fark negatif ve anlamlıysa rakip sistemin daha kötü olduğu yazılır.

### Ana test

1. Haftalık fark `d_t`, iki tahmini de zamanında olan ve sonucu belli varlıkların eşit ağırlıklı ortalamasıdır. Hiç çift yoksa hafta ortalamaya girmez, takvimdeki yeri korunur.
2. `M` geçerli hafta, `D` ortalama. Geçerli haftada `e_t = d_t - D`, boş haftada `e_t = 0`. Varyans `[Σe_t² + 2 Σ_{k=1..4} (1 - k/5) Σe_t·e_{t-k}] / M²`. İstatistik `t = D / √varyans`.
3. `p`, aynı istatistiğin sıfır etkideki dağılımından okunur: aynı boş hafta düzeniyle 100.000 bağımsız normal seri, sabit tohum 42, `p = (1 + en az bu kadar uç) / 100.001`. `M < 2` veya varyans ≤ 0 ise `p = 1`.

**Neden t tablosu değil:** 52 haftada t tablosu, etki yokken tek testte %7,3–8,0 oranında yanlış ret verdi (10.000 benzetim). Blok bootstrap da aynı düzeydedir (%7,0–8,0). Benzetilmiş dağılım bu oranı %4,7–5,5'e getirir. Seçim, hiçbir haftalık tahmin üretilmeden yapıldı.

p-değerleri yalnız bütün haftalık hedefler sonuçlandığında hesaplanır. Ara raporda yalnız ortalamalar verilir.

### Birlikte verilecek sonuçlar

- Gecikme 2 ve 8 ile aynı test.
- t tablosuna göre HAC(4) ve Holm düzeltmesi.
- Dairesel dört haftalık blok bootstrap: sıfır altında merkezlenmiş haftalık vektörlerden 13 blok, 10.000 tekrar.
- Kapsama oranı ve eksik haftalar; eksik tahmin yerine `p0` konan sonuç; Rekor kaydı geciken tahminlerle sonuç; eksiklerin en iyi ve en kötü değerleriyle sınırlar (`void` hariç).
- `price_x` için, yalnız baz seansından önce tamamlanan UTC günlerini kullanan ve aynı kısa pencereyle ayrı eğitilen model. Tahmini aynı son andan önce kaydedilir.
- AI modeli değişirse sürüme göre sonuç.

Tek varlık veya tek AI modeli için p-değeri ve "başarılı" hükmü verilmez.

## Güç

Kusursuz bir modelin bile beklenen Brier kazancı `δ²` kadardır; `δ`, gerçek olasılığın `p0` değerinden uzaklığıdır. Tablo, `price` hiç sinyal yakalamazken rakibin sinyalin tamamını veya yarısını yakaladığı durumda desteklenme olasılığıdır (10.000 benzetim, Holm dahil):

| Gerçek sapma `δ` | H1, tam yakalama | H2, tam yakalama | H1, yarım yakalama | H2, yarım yakalama |
|---|---|---|---|---|
| 2 puan | %2 | %5 | %3 | %8 |
| 4 puan | %4 | %12 | %6 | %27 |
| 6 puan | %6 | %27 | %12 | %57 |
| 8 puan | %10 | %47 | %20 | %83 |
| 10 puan | %15 | %67 | %30 | %96 |

Yarım yakalamada güç daha yüksektir, çünkü tahminler daha az oynar ve haftalık farkın gürültüsü azalır. Test küçük etkileri büyük olasılıkla kaçırır. **Desteklenmeyen bir hipotez, etkinin olmadığını göstermez.** Bütün satırlar `results/power.json` dosyasındadır.

## Uzman karşılaştırması

Yalnız betimseldir; p-değeri ve "AI uzmanı yendi" hükmü verilmez. Bu bölüm için etik kurul onayı alınmamıştır. Toplama 4 Ocak 2027 haftasında başlar. Her haftanın örneklemi ayrı bir `expert_sample` olayıyla kaydedilir. Yalnız herkese açık yayınlar kullanılır; iddiaları çıkarmak için yayın bağlantısı ve kişinin adı Google Gemini'ye gönderilir.

- Altı uzman vardır; liste ilk `expert_sample` kaydından sonra değişmez. Uzman başına haftada en fazla bir video. Videodaki ölçülebilir iddialar yayından sonra 48 saat içinde kilitlenir ve aynı sorular AI modellerine sorulur.
- İki tarafın ortak bazı, kilidin TSA anından sonraki ilk kapanıştır.
- Koşullu, vadesiz veya başkasından aktarılan iddialar puanlanmaz, sayıları verilir.
- Puanlananların yanında puanlanmayanların nedenleri, eşleşen soru sayısı ve tekil varlık × vade günü sayısı yazılır.
- Kodlama kuralları `docs/uzman-kodlama-rehberi.md` dosyasındadır.

## Sınırlar

- 52 hafta tek bir piyasa dönemidir; sonuç başka yıllara genellenemez.
- Varlıklar birbirine bağlıdır; 884 hedef 884 bağımsız gözlem değildir.
- Yahoo, CNBC ve İş Yatırım resmî API değildir ve sonradan veri değiştirebilir. Her indirmenin özeti saklanır.
- İmza ve zaman damgası, tahminin ne zaman var olduğunu ve değişmediğini kanıtlar. Yöntemin iyi olduğunu kanıtlamaz.
- Bu çalışma yatırım tavsiyesi değildir.
