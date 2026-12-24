# 2027 haftalık serisi: ek analiz planı

Bu dosya ilk haftalık tahminden (27 Aralık 2026 12:00 TSİ) önce deftere `evidence` olayıyla kaydedilir ve kayıttan sonra değiştirilmez.

## Kapsam ve ana planla ilişki

- [docs/analysis-plan-weekly.md](analysis-plan-weekly.md) içindeki **H1**, **H2**, karar kuralları, duyarlılık hesapları ve kilitli yapılandırma dosyaları olduğu gibi kalır.
- Buradaki bütün ölçüler **ikincil ve betimseldir**; yeni bir hipotez testi, "desteklendi" hükmü veya ek p-değeri üretmez.
- 1–5. bölümlerdeki ölçüler yalnız bütün haftalık hedefler sonuçlandığında (`complete = true`), ana planın veri kilidi ve düzeltme kuralıyla yayımlanır. 6. bölümün zamanı orada yazılıdır.
- Tek bir varlık, tek bir emtia kümesi veya tek bir AI modeli için güven aralığı ve p-değeri verilmez.

## 1. Ana farklar için uyumlu %95 güven aralığı

H1 ve H2'deki haftalık ortalama Brier farkı `D` için ana testle birebir uyumlu, düzeltmesiz %95 güven aralığı verilir:

1. Geçerli hafta sayısı `M`, haftalık farkların ortalaması `D` ve Bartlett ağırlıklı HAC(4) varyansı `V`, [docs/analysis-plan-weekly.md](analysis-plan-weekly.md) içindeki ana testle aynı formülle hesaplanır; standart hata `SE = √V` olur. `M < 2` veya `V ≤ 0` ise aralık tanımsızdır (`null`).
2. Kritik değer `q95`, ana testin aynı boş hafta düzeniyle ürettiği `R = 100.000` bağımsız standart normal serideki (`SEED = 42`) `|t|` değerleri küçükten büyüğe sıralandığında 0 tabanlı `idx = R + 1 - ⌈0,05 · (R + 1)⌉ = 95.000` konumundaki (1 tabanlı 95.001'inci) sıra istatistiğidir.
3. Aralık `[D - q95 · SE, D + q95 · SE]` olarak yazılır.

Bu sıra seçimiyle, tek testte `0`'ın aralık dışında kalması (`|D| > q95 · SE`) ile düzeltmesiz `p < 0,05` koşulu matematiksel olarak özdeştir. Aralık **iki testli Holm düzeltmesi içermez**; sınır durumlarda tekil %95 aralığın `0`'ı dışlaması, Holm düzeltmeli ana testin "desteklendi" hükmü vermesi için tek başına yeterli değildir. Bu fark raporda açıkça belirtilir.

## 2. Sabit oran (`base` / `p0`) kıyası

Emtiada dondurulmuş `price` modelinin tahminleri `0,50` çevresinde toplandığından, modellerin sabit taban orana (`base`, yani `configs/weekly-2027-models.json` içindeki kilitli `p0`: S&P 500'de `219 / 390`, BIST 100'de `234 / 390 = 0,60`, emtiada `0,50`) göre konumu ayrıca raporlanır.

- Kıyas, ilgili ana testle **aynı zamanında eşleşmiş hücre kümesinde** yapılır:
  - **Endeks (H1 hücreleri, 2 endeks):** hem `price` hem `price_x` tahmini zamanında olan ve ikili sonucu (`y ∈ {0, 1}`) belli hücrelerde `Brier(base) - Brier(price)` ve `Brier(base) - Brier(price_x)` haftalık ortalamaları. Böylece `(Brier(base) - Brier(price_x)) - (Brier(base) - Brier(price)) = Brier(price) - Brier(price_x)` eşitliği hafta hafta ve genel ortalamada tam sağlanır.
  - **Bütün varlıklar (H2 hücreleri, 2 endeks ve 15 emtia):** hem `price` hem `llm_median` tahmini zamanında olan ve ikili sonucu belli hücrelerde `Brier(base) - Brier(price)` ve `Brier(base) - Brier(llm_median)` haftalık ortalamaları. Böylece iki farkın farkı H2 ortalamasına tam eşittir.
  - **Yalnız emtia (H2'nin 15 emtia alt kümesi):** aynı eşleşmiş emtia hücrelerinde `Brier(0,50) - Brier(price)` ve `Brier(0,50) - Brier(llm_median)` haftalık ortalamalarının genel ortalaması. Alt küme olduğu için yalnız ortalama verilir; güven aralığı verilmez.
- Endeks ve 17 varlık düzeyindeki dört toplam satır için 1. bölümdeki yöntemle düzeltmesiz %95 güven aralığı (hükümsüz ve p-değersiz) birlikte yazılır. `base` için kilitli `p0` kullanılır; `base` hücresinin zamanında olması ayrıca aranmaz. Bu aralıkların `0`'ı dışlaması "anlamlı" veya "desteklendi" diye yazılmaz.

## 3. Log Loss (logaritmik skor)

Aşırı güvenli yanlış tahminleri Brier skorundan daha sert cezalandıran logaritmik skor ikincil ölçü olarak hesaplanır:

- Tüm tahminciler için olasılık önce `llm_panel` sınırıyla aynı aralığa kırpılır: `p_k = min(0,99; max(0,01; p))`.
- Hücre skoru `LL(p, y) = -[y · ln(p_k) + (1 - y) · ln(1 - p_k)]` biçimindedir; küçük olan iyidir (`p = 0,50` için `ln(2) ≈ 0,6931`).
- **Eşleşmiş haftalık farklar:** H1 hücrelerinde `LL(price) - LL(price_x)` ve H2 hücrelerinde `LL(price) - LL(llm_median)` haftalık ortalama farkları ile 1. bölümdeki düzeltmesiz %95 güven aralıkları (p-değersiz ve hükümsüz) verilir.
- **Tahminci özeti:** Endeks ve emtia havuzları ayrı olmak üzere `base`, `price`, `price_x` (yalnız endeks), `llm_deepseek`, `llm_gpt`, `llm_gemini` ve `llm_median` için zamanında ve ikili sonucu belli hücrelerde ortalama `LL` ve kırpılan (`p < 0,01` veya `p > 0,99`) hücre sayısı raporlanır. Tahmincilerin hücre kümeleri farklı olabilir. Her satırda `N` yazılır; bu tablolardan sıralama yapılmaz.

## 4. Kalibrasyon ve CORP Brier ayrıştırması

Kutu sınırlarına bağlı ayrıştırmalarda kutu içi tahminler eşit olmadığında üç terimin toplamı Brier skoruna tam eşit olmaz ve `0,50` çevresinde kümelenen tahminler tek kutuya yığılır. Bu nedenle Brier ayrıştırması kutusuz **CORP** (Dimitriadis, Gneiting ve Jordan, 2021; izotonik regresyon / PAV) yöntemiyle yapılır:

1. Her tahminci için zamanında ve ikili sonucu (`y ∈ {0, 1}`) belli hücreler **endeks** (en çok 104 hücre) ve **emtia** (en çok 780 hücre) olarak iki ayrı havuzda toplanır. Tahmincilerin hücre kümeleri farklı olabilir. Her satırda `N` yazılır; bu tablolardan sıralama yapılmaz. Bu hesap haftalık ortalamaların değil, havuzdaki hücrelerin ortalamasıdır; eksik hücre varsa haftalık ağırlıklı ortalamadan küçük fark gösterebilir.
2. Havuzdaki `N` hücre önce eşit `p` değerleri tek noktada ağırlıklı olarak birleştirilip `p` değerine göre artan sıraya dizilir (böylece eşit olasılıklarda sıra belirsizliği kalmaz). Ardından *Pool Adjacent Violators* (PAV) algoritmasıyla azalmayan yeniden kalibre edilmiş olasılıklar `π̂_1 ≤ … ≤ π̂_N` elde edilir. Her hücreye, kendi `p` değerinin birleştirilmiş noktasındaki `π̂` atanır.
3. Havuzdaki gerçekleşen yükseliş oranı `ȳ = (1 / N) Σ y_i` ve yeniden kalibre edilmiş tahminlerin Brier skoru `S_rc = (1 / N) Σ (π̂_i - y_i)²` olmak üzere (Dimitriadis, Gneiting ve Jordan, 2021):
   - `Brier = (1 / N) Σ (p_i - y_i)²`
   - **Kalibrasyon hatası:** `MCB = Brier - S_rc ≥ 0` (`p` sıralı dizisi azalmayan bir vektör olduğundan PAV en küçüklemesi gereği her zaman negatif değildir ve yalnız `p_i = π̂_i` iken `0` olur; küçük olan iyidir)
   - **Ayrıştırma gücü:** `DSC = UNC - S_rc = (1 / N) Σ (π̂_i - ȳ)² ≥ 0` (büyük olan iyidir)
   - **Belirsizlik:** `UNC = ȳ · (1 - ȳ)`
   Tanım gereği **`Brier = MCB - DSC + UNC`** eşitliği her veri kümesinde tam sağlanır.
4. `N = 0` ise değerler `null` olur. Havuzda tek sınıf gerçekleşmişse (`ȳ ∈ {0, 1}`) `UNC = 0`, `DSC = 0`, `MCB = Brier` olur. Sabit tahmincide (`p_i = c`) `DSC = 0` ve `MCB = (c - ȳ)²` olur.
5. **Sonlu örneklem notu:** PAV aynı örnekleme uydurulduğundan `MCB` ve `DSC`, özellikle küçük havuzda yukarı yanlı olabilir. `MCB - DSC = Brier - UNC` farkı PAV uyumuna bağlı değildir.
6. **Gösterim tablosu:** Görsel okuma için `[0,0; 0,1), [0,1; 0,2), …, [0,8; 0,9), [0,9; 1,0]` aralığında 10 sabit kutu ayrıca listelenir. Hücre sayısı `n < 10` olan kutularda ortalama tahmin ve gerçekleşen oran verilmez (`null`), yalnız `n` yazılır. Neredeyse sabit tahminlerde kararsız veya tanımsız olduğu için lojistik kalibrasyon eğimi/kesişimi hesaplanmaz.

## 5. Emtia kümelerine göre betimsel özet

15 emtia, ekonomik yakınlığına göre önceden sabitlenen dört kümeye ayrılır:

| Küme | Kodlar | Varlık sayısı |
|---|---|---|
| Metaller | `GC`, `SI`, `HG`, `PL`, `PA` | 5 |
| Enerji | `CL`, `BZ`, `NG` | 3 |
| Tahıl ve yağlı tohumlar | `ZC`, `ZW`, `ZS` | 3 |
| Yumuşak emtialar | `KC`, `SB`, `CC`, `CT` | 4 |

Her küme için, H2'de kullanılan zamanında eşleşmiş hücreler üzerinden haftalık ortalama `Brier(price) - Brier(llm_median)` ve `Brier(0,50) - Brier(llm_median)` farklarının 52 haftalık ortalaması ile geçerli hafta ve hücre sayısı verilir. Kümeler için p-değeri, güven aralığı veya "başarılı" hükmü verilmez.

## 6. Uzman karşılaştırmasında varlık kırılımı

Uzman serisindeki bütün iddialar sonuçlandıktan sonra, asıl ve kilitli karşılaştırmanın eşleşen soruları için varlık bazlı betimsel kırılım bir kez hesaplanır. Kırılım özel ayrıntı dosyalarından üretilir; `expert_settlement` olayına, `comparison` ve `locked_comparison` alanlarına eklenmez. Bu yüzden yalnız açık depoyla yeniden hesaplanamaz; bu sınırlılık sonuçla birlikte yazılır.

- Kayıtlı 10 uzman varlığının (`BIST100`, `SP500`, `USDTRY`, `XAU_OZ`, `XAU_GRAM`, `XAG_OZ`, `XAG_GRAM`, `BRENT`, `WTI`, `BTC`) her biri için eşleşen soru sayısı `n` ve farklı `varlık × vade günü` sayısı (`unique_asset_days`) yazılır.
- `n ≥ 20` (`min_scored`) olan varlıklarda AI medyanının isabeti (`ai_rate`), uzmanların isabeti (`expert_rate`), fark (`ai_rate - expert_rate`) ve **aynı sorularda gerçekleşen yükseliş oranı** (`always_up_rate`, yani hep "yükselir" diyen birinin o sorulardaki isabeti; önceden bilinen taban oran değildir) gösterilir.
- `n < 20` olan varlıklarda oranlar ve fark `null` bırakılır ve durum `YETERSİZ VERİ` olarak işaretlenir.

## 7. Makalede ve yöntem sayfasında kayda geçirilecek ek sınırlılıklar

Ana plandaki sınırlılıklara ek olarak aşağıdaki tasarım kısıtları tartışma ve yöntem bölümlerinde açıkça yazılır:

- **AI paneli istem ve çalışma ayarları:** `configs/llm-panel.json` içinde `llm_gemini` orta (`medium`), `llm_deepseek` ve `llm_gpt` yüksek (`high`) düşünme bütçesiyle çağrılır; örnekleme sıcaklığı (`temperature` / `top_p`) komutta ayrıca sabitlenmemiştir. Her çalışmada 17 varlık sabit sırayla tek istemde sorulur, istemde `p0` referans olasılığı yer alır ve çağrıyı yapan `omp` programı isteme günün tarihini, işletim sistemini, geçici klasör yolunu ve kısa bir genel notu ekler. Bunlar modelleri `p0` çevresine veya birbirine çıpalayabilir.
- **X sorgularındaki kelime belirsizliği:** Kilitli `configs/x-queries.json` içindeki kelime eşleşmeleri alay ve olumsuzlamaya ek olarak bağlama göre yön değiştiren kelimeleri de (`hedef`, `alım`, İngilizcede `calls`, `buy`, `sell` gibi) yakalar. Sorgular yeniden gönderileri dışlar; alıntı gönderileri ve bot paylaşımları için filtre içermez.
- **Sıfır dağılım benzetimi:** `NullDist`, HAC(4) istatistiğinin sonlu örneklem sapmasını bağımsız standart normal serilerle kalibre eder; haftalık Brier farklarındaki ağır kuyruk veya oynaklık kümelenmesini ayrıca benzetmez. Blok bootstrap duyarlılık olarak verilir; ana planın benzetiminde o da %7,0–8,0 yanlış ret verdiği için bu sorunu tam çözmez.
- **Kodlayıcı uyumu ve veri akışı:** Uzman yayınlarında ikinci kodlayıcı uyumu (F1 ve Cohen kappa) iki insanın birbirine uyumunu ölçer; ikisinin de aynı iddiayı kaçırması durumunda gerçek yakalama oranını (recall) tek başına kanıtlamaz. Yalnız herkese açık yayınlar kullanılır; aday iddiaları çıkarmak için yayın bağlantısı ve konuşmacı adı Google Gemini API'sine gönderilir; gerçek adlar, bağlantılar ve alıntılar açık depoda, defterde ve sitede yer almaz.
