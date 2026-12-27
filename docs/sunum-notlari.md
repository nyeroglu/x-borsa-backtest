# Sunum notları

Bire bir sunum, yaklaşık 10 dakika. Bir yanda `/sunum` sayfası, öbür yanda terminal.

## Hazırlık

Bir gün önce:

```sh
git pull --ff-only
docker build -t xborsa .
docker save xborsa | gzip > ~/xborsa-imaj.tar.gz
cargo run --release -p xborsa-cli -- export --online
(cd web && npm ci && BASE_PATH= npm run build)
docker run --rm -v "$PWD:/repo:ro" xborsa verify --online --source
docker run --rm -v "$PWD:/repo:ro" xborsa demo-tamper
```

- Tanık videolarını ve son iki komutun ekran kaydını bilgisayara indirin.
- Tahmin, sonuç ve yanlış sayılarını o günkü `verify` çıktısından alın; bu dosyadaki sayılara güvenmeyin.
- Bildirimleri kapatın, terminal yazısını büyütün.
- İnterneti kapatıp yedek akışı bir kez deneyin.

## Akış

| Süre | Ekran | Söylenecek |
|---|---|---|
| 0:00–1:00 | Soru | X gönderileri ve yapay zekâ, basit bir fiyat modelinden daha iyi tahmin üretiyor mu? Tahminler sonuç belli olmadan imzalandı. |
| 1:00–2:00 | Ralli tahmini | S&P 500 %74,1, BIST 100 %71,0. İkisi de yalnız geçmiş sezonların oranı. X veya yapay zekâ kullanılmadı. |
| 2:00–3:15 | Damga ve Rekor zamanı | İki bağımsız kurumun damgası ve herkese açık günlük. Son an 24 Aralık 2026 17:00 TSİ idi, kayıtlar 23 Aralık tarihli. |
| 3:15–4:00 | Sonuç | Ralli sonucu ne ise o. İki olay modelin başarısını kanıtlamaz. |
| 4:00–5:30 | Bütün yanlışlar | Yanlış, kaçırılan ve kanıtsız tahminler ayrı ayrı sayılıyor. Süzgeç toplamı değiştirmiyor. |
| 5:30–7:00 | Uzman ve AI | Aynı sorular, aynı başlangıç fiyatı. Betimsel: p-değeri ve "kazanan" yok. Az veri varsa `YETERSİZ VERİ` yazar. |
| 7:00–8:15 | Terminal: `verify` | Üç sonuç ayrı: KAYIT, HESAP, KAYNAK. Anahtar parmak izi README ile aynı. |
| 8:15–9:30 | Terminal: `demo-tamper` | Yön değiştirme, olay silme, sondan kesme. Üçü de yakalanıyor, asıl defter geçiyor. |
| 9:30–10:00 | Sınırlar | Aşağıdaki liste. |

```sh
docker run --rm -v "$PWD:/repo:ro" xborsa verify --online --source
docker run --rm -v "$PWD:/repo:ro" xborsa demo-tamper
```

## Söylenmesi gereken sınırlar

- Açıklanmamış başka bir anahtarla ikinci bir defter tutulmadığı bu yöntemle kanıtlanamaz. Parmak izinin önceden ilan edilmesi ve tanık bu riski azaltır.
- Rekor'un arama dizini tamlığın kriptografik kanıtı değildir.
- 52 hafta küçük etkileri büyük olasılıkla yakalayamaz. Anlamlı sonuç çıkmaması etkinin olmadığını göstermez.
- Yıl bitmeden p-değeri gösterilmez.
- Yatırım tavsiyesi değildir; puanlar yalnız tahminin isabetini ölçer.

## Olası sorular

**Bütün tahminleri sonradan yazmış olamaz mısınız?** Damgalar bağımsız iki kurumdan, kayıt zamanı Sigstore'dan geliyor. Geçmiş tarihli bir kayıt üretmek için bu kurumların anahtarları gerekir.

**İki zıt tahmin hazırlayıp tutanı göstermiş olabilir misiniz?** Aynı anahtarla yapılsaydı Rekor'da defter dışı kayıt görünür, denetim hata verirdi. Başka bir gizli anahtar olasılığı yukarıdaki sınırdır.

**Yanlış tahminler silinebilir mi?** Olaylar birbirine özetle bağlı. Silme denemesini `demo-tamper` gösteriyor.

**Denetim aracı da sizin; ona neden güvenelim?** Kodu açık. Damgalar `openssl` ile, Rekor kaydı kendi sitesinden, fiyatlar bağımsız sayfalardan ayrıca kontrol edilebilir.

## Midas'ta gerçek işlem gösterilecekse

1. Seriyi ve aracı **ilk işlemden önce** bir metin dosyasına yazın ve özetini deftere kaydedin (`docs/vps-kurulum.md`, "Elle kayıt").
2. O serideki bütün işlemleri, zararları ve masrafları gösterin; seçme yapmayın.
3. Gerçek getiri, endeks yönü ve tahmin puanını ayrı söyleyin; toplamayın.
4. Dekontlardaki hesap ve kimlik bilgilerini göstermeyin. Dekont özel kalır, yalnız özeti defterdedir.

## İnternet yoksa

1. İmaj yoksa: `docker load < ~/xborsa-imaj.tar.gz`
2. Site: `cd web && BASE_PATH= npm run preview`, sonra <http://localhost:4173/sunum>
3. Denetim, Rekor araması olmadan:

   ```sh
   docker run --rm --network none -v "$PWD:/repo:ro" xborsa verify
   ```

   Çıktı "Rekor araması yapılmadı" der; bunu gizlemeyin. İmza, zincir, damga ve Rekor kaydının kanıtı yine denetlenir. Eksik kalan, defter dışı kayıt aramasıdır.
4. `demo-tamper` internet ister. Yerine bir kopyayı elle bozun:

   ```sh
   kopya=$(mktemp -d) && cp -R ledger configs docs "$kopya"
   perl -pi -e 's/"p_up":\{/"p_up":{"sahte":0.5,/' "$kopya/ledger/events/000002-forecast/event.json"
   docker run --rm --network none -v "$kopya:/repo:ro" xborsa verify
   ```

   Sonuç `KAYIT: BAŞARISIZ` olmalıdır.
5. Çevrimiçi denetim ve sondan kesme için önceden alınan ekran kaydını ve tanık videosunu gösterin.
