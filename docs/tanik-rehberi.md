# Tanık rehberi

Tanık, tahminlerin sonradan değiştirilmediğini kendi bilgisayarında denetler ve bunu kesintisiz bir ekran kaydına alır. Teknik bilgi gerekmez; komutlar sırayla kopyalanıp yapıştırılır.

Tanık makalenin yazarı olmamalıdır. Tanıklık, tahminlerin doğru çıktığını veya çıkacağını söylemek değildir. Yalnız ekranda görüleni anlatır.

## Ne zaman

| Oturum | Tarih | Ne denetlenir |
|---|---|---|
| W0 | 24 Aralık 2026 17:00 TSİ'den önce | Yalnız kayıt ve parmak izi. Henüz sonuç yoktur. |
| W1 | 7 Ocak 2027 12:00 TSİ'den sonra | Noel Baba rallisi sonucu |
| W2 | 4 Temmuz 2027 | Haftalık serinin ilk yarısı |
| W3 | 15 Ocak 2028'den sonra | Bütün seri; veri kilitlenmiştir |

W1'de sonuç otomatik yazılır ve 7 Ocak'ta 15.00'ten sonra görünebilir. İki ralli sonucu deftere girmeden kayda başlamayın. W2 bir pazar günüdür; 12.00, 18.00 ve 22.30 TSİ'de yeni tahminler yazılır. Bu saatlerin dışında bir saat seçin, örneğin 16.00.

## Kayıttan önce

1. [Docker Desktop](https://www.docker.com/products/docker-desktop/) ve [Git](https://git-scm.com/downloads) kurun. Docker Desktop'ı açın, çalışır durumda bırakın.
2. Yaklaşık 5 GB boş disk ve internet bağlantısı olsun.
3. Size önceden e-postayla gönderilen **anahtar parmak izini** hazırlayın. 64 karakterlik bir metindir. E-posta gelmediyse başlamayın, isteyin.
4. Bildirimleri kapatın; şifre, e-posta ve özel yazışma ekranda görünmesin.
5. Ekran kaydını deneyin. Mac'te `Cmd+Shift+5`, tüm ekran. Windows'ta Ekran Alıntısı Aracı'nın kayıt özelliği. Yazılar okunabilmeli.
6. Bir terminal açın: Mac'te **Terminal**, Windows'ta **PowerShell**. Aşağıdaki komutlar ikisinde de aynıdır.

## Kayıt

Kaydı başlatın ve **sonuna kadar durdurmayın, kesmeyin, hızlandırmayın**. Bir komut hata verirse de durdurmayın; hata kaydın parçasıdır.

### 1. Saat ve boş klasör

Tarayıcıda <https://time.is> sayfasını açıp tarih ve saati gösterin. Sonra terminalde:

```sh
mkdir tanik
cd tanik
ls
mkdir beyan
```

`ls` hiçbir şey yazmamalıdır; klasör boştur. "Klasör zaten var" hatası gelirse `tanik` yerine başka bir ad kullanın.

### 2. Depoyu indirme

```sh
git clone -c core.autocrlf=false https://github.com/nyeroglu/x-borsa-backtest depo
git -C depo rev-parse HEAD
```

İkinci komutun yazdığı 40 karakter, denetlenen sürümün kimliğidir. Tarayıcıda <https://github.com/nyeroglu/x-borsa-backtest/commits/main> sayfasını açın ve en üstteki kaydın aynı karakterlerle başladığını gösterin.

### 3. Doğrulayıcıyı derleme

```sh
docker build -t xborsa depo
docker image inspect -f "{{.Id}}" xborsa
```

Derleme birkaç dakika sürebilir; bekleyin, kaydı durdurmayın. İkinci komutun yazdığı `sha256:...` değeri doğrulayıcının özetidir.

### 4. Denetim

```sh
docker run --rm -v "${PWD}/depo:/repo:ro" xborsa verify --online --source
```

`:ro`, programın depoyu değiştiremeyeceği anlamına gelir. Ekranda şunları gösterin:

- `KAYIT: GEÇTİ`, `HESAP: GEÇTİ`, `KAYNAK: GEÇTİ`. "Ham emtia fiyatı, X ve AI yanıtları: DENETLENMEDİ" notu normaldir; bu dosyalar herkese açık değildir.
- `ANAHTAR` satırı veya satırları. Size e-postayla gelen parmak iziyle **bütün karakterleri** karşılaştırın. İlk anahtarı ayrıca GitHub sayfasındaki README'de gösterin. İmza işi sunucuya devredildikten sonra iki anahtar görünür; ikisi de size bildirilmiş olmalıdır.
- Son satırdaki sayılar: planlanan, yayımlanan, kanıtsız, kaçırılan, geçersiz, bekleyen, yön doğru, yön yanlış, düzeltilen, net puan (çıktıda `BAHİS NET`).

Fazladan veya farklı bir anahtar varsa denetim sizin için geçmemiştir. Bunu kayıtta söyleyin.

### 5. Elle kontrol

**W0'da bu adımı atlayın**; henüz sonuç yoktur. `YÖN DOĞRU 0 | YÖN YANLIŞ 0` satırını göstermeniz yeterlidir.

Diğer oturumlarda <https://nyeroglu.github.io/x-borsa-backtest/tahminler> sayfasını açın. Aşağıdaki her sınıftan **sizin seçtiğiniz** bir tahmine bakın:

| Sınıf | Ne yapılır |
|---|---|
| Yön doğru | Baz ve bitiş günlerinin kapanışını bağımsız bir sayfada bulun; bitişin bazdan yüksek olup olmadığına bakın |
| Yön yanlış | Aynısı. Yanlış tahminin gizlenmediğini gösterir |
| Kaçırılan | Tahmin yerine "kaçırıldı" yazdığını gösterin |
| Kanıtsız | Kanıtının geciktiğinin açıkça yazıldığını gösterin |
| Geçersiz, düzeltilen, bekleyen | Sayfada nedeniyle birlikte göründüğünü gösterin |

Bir sınıftan örnek yoksa 4. adımdaki sayacının sıfır olduğunu gösterin.

Bağımsız sayfalar: S&P 500 için <https://fred.stlouisfed.org/series/SP500>, BIST 100 için kullandığınız herhangi bir finans sitesinin geçmiş veriler sayfası, emtia için borsanın (CME veya ICE) uzlaşma fiyatları. Emtiada kontrat ayı da aynı olmalıdır. Kuruş düzeyinde küçük fark olabilir; önemli olan yönün aynı olmasıdır.

### 6. Herkese açık günlükte bir kayıt

```sh
docker run --rm -v "${PWD}/depo:/repo:ro" --entrypoint sha256sum xborsa ledger/events/000002-forecast/event.json
```

Çıkan 64 karakteri kopyalayın. <https://search.sigstore.dev> sayfasında arama türünü **Hash** yapıp yapıştırın. Kayıt bulunmalı ve zamanı 23 Aralık 2026 olmalıdır (sayfa saati UTC gösterebilir; TSİ üç saat ileridedir). Bu günlüğü projeyle ilgisi olmayan Sigstore işletir.

### 7. Bozma denemesi

```sh
docker run --rm -v "${PWD}/depo:/repo:ro" xborsa demo-tamper
```

Program defterin geçici kopyalarında bir tahminin yönünü çevirir, bir olayı siler ve son olayı siler. Asıl defter geçmeli, üç denemenin de altında `YAKALANDI` yazmalıdır. Denemelerdeki hata satırları beklenir.

### 8. Beyan

Tırnak içine kendi adınızı yazın:

```sh
docker run --rm -v "${PWD}/depo:/repo:ro" -v "${PWD}/beyan:/out" xborsa witness-statement --name "Ad Soyad" --out /out/beyan.txt
```

`beyan` klasöründeki `beyan.txt` dosyasını açıp okuyun. Doğru değilse imzalamayın. Boş kutuları işaretleyin. Metindeki depo commit'inin 2. adımdaki sürüm kimliğiyle aynı olduğunu kontrol edin ve altına 3. adımdaki doğrulayıcı özetini ekleyin.

Linux'ta "izin yok" hatası gelirse önce `chmod 777 beyan` komutunu çalıştırın.

### 9. Bitiş

<https://time.is> sayfasını yeniden gösterin ve kaydı durdurun.

## Kayıttan sonra

1. Videoyu kırpmadan, dönüştürmeden saklayın.
2. Beyanı imzalayın; tarayıp veya fotoğraflayıp saklayın.
3. İki dosyanın özetini alın. Mac'te `shasum -a 256 dosya`, Windows'ta `Get-FileHash dosya`.
4. Dosyaları ve özetleri çalışma sahibine gönderin, birer kopyasını kendinizde tutun. Özetler deftere yazılır; adınız deftere yazılmaz.

## Sorun çıkarsa

**`KAYIT: DENETLENEMEDİ`.** Rekor araması yanıt vermemiş veya eksik yanıt vermiştir. Bu hile bulunduğu anlamına gelmez, ama **geçti sayılmaz**; beyan da yazılmaz.

1. Kaydı durdurmayın. 10 dakika bekleyip 4. adımı yineleyin; en çok üç kez deneyin.
2. Düzelmezse çıktıyı ve <https://status.sigstore.dev> sayfasını gösterip kaydı bitirin.
3. Başka bir gün, boş klasörden başlayarak yeni kayıt yapın. İlk kaydı silmeyin, ikisini de gönderin.
4. W0'da 24 Aralık 17.00'ye kadar düzelmezse eldeki kaydı gönderin. Durum "denetlenemedi" diye yazılır.

**`KAYNAK: DENETLENEMEDİ`.** Fiyat sitesi yanıt vermemiştir. Aynı yol izlenir.

**`BAŞARISIZ` veya `HATA`.** Kaydı durdurmayın. Hata satırlarını okunacak biçimde gösterin, 1. adımdaki gibi saati gösterip bitirin ve kaydı gönderin. Düzeltmeye çalışmayın, beyan imzalamayın.

**`Cannot connect to the Docker daemon`.** Docker Desktop kapalıdır. Açın ve komutu yineleyin; kayıt sürebilir.
