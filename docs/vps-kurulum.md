# VPS kurulumu

Haftalık seri bu sunucuda gözetimsiz çalışır. Proje port açmaz. Sunucuda başka servisler de çalışıyorsa bütün işler ayrı `xborsa` kullanıcısıyla yürür; o sunucuda root yetkisi olan herkes imza anahtarını okuyabilir.

## 1. Sunucu

1. Hostinger KVM 2, Ubuntu 24.04. Kurulumda **SSH açık anahtarınızı** ekleyin.
2. `ssh root@SUNUCU` ile girin. Anahtarla giriş çalışmıyorsa devam etmeyin; kurulum parola girişini kapatır.
3. Betiği indirin, okuyun, çalıştırın:

   ```sh
   curl -fsSLO https://raw.githubusercontent.com/nyeroglu/x-borsa-backtest/main/deploy/install.sh
   less install.sh
   bash install.sh
   ```

   Sunucuda başka servisler çalışıyorsa `bash install.sh --shared` kullanın. Bu seçenek saat dilimine, SSH'ye, güvenlik duvarına ve otomatik güncelleme ayarlarına dokunmaz.
4. Bu pencereyi kapatmadan ikinci bir pencereden yeniden SSH ile girin.

Betik tekrar çalıştırılabilir. `deploy/` içindeki bir dosya değiştiğinde yeniden çalıştırın; diğer kod değişiklikleri kendiliğinden alınır.

| Yer | İçerik |
|---|---|
| `/opt/xborsa` | Depo. `private/` git dışındadır. |
| `/var/lib/xborsa` | `xborsa` kullanıcısının evi: omp girişi, deploy key, derlenen program |
| `/etc/xborsa/credentials/` | `x-bearer`, `gemini`, `orcarouter`, `youtube` (root, 600). Boş dosya "anahtar yok" demektir. |
| `/etc/xborsa/backup.env` | Yedek ayarı (root, 600) |

Bütün komutlar `xborsa-run` ile çalıştırılır. Depoyu günceller, kod değiştiyse derler, sırları programa verir ve işlerin çakışmasını önler. Yeni kod derlenmezse eski sürümle devam eder.

## 2. Elle yapılacaklar

Sırları sohbete, e-postaya veya depoya yazmayın.

1. **Deploy key.** Betiğin sonunda yazdığı açık anahtarı GitHub'da depo > Settings > Deploy keys bölümüne ekleyin, **Allow write access** kutusunu işaretleyin. Bu anahtar yalnız bu depoya erişir. Deneme: `sudo -iu xborsa git -C /opt/xborsa push --dry-run origin HEAD:main`
2. **X.** `console.x.com` hesabında $10 kredi, $10 harcama sınırı, otomatik yükleme kapalı. Sonra `nano /etc/xborsa/credentials/x-bearer`. Dosya boş kalırsa yalnız X kullanan hücreler eksik kalır, iş durmaz.
3. **Gemini ve OrcaRouter.** API anahtarlarını `nano /etc/xborsa/credentials/gemini` ve `nano /etc/xborsa/credentials/orcarouter` ile yazın. OrcaRouter DeepSeek modeli içindir; bu sunucuya ayrı anahtar açın ve harcama sınırı koyun.
4. **omp girişi.**

   ```sh
   sudo -iu xborsa omp login openai-codex
   ```

   Üyelik koşullarının zamanlanmış kullanıma izin verdiğini önce doğrulayın. Verilen adresi kendi bilgisayarınızın tarayıcısında açın. Yönlendirme `localhost` adresinde hata verirse omp'nin istediği yere tarayıcıdaki tam adresi yapıştırın.

   Deneme: `sudo -iu xborsa omp -p --no-tools --no-session --model openai-codex/gpt-6.3-astra "Yalnız tamam yaz"`.

   omp sürümü sabittir ve elle güncellenmez; değişecekse `deploy/install.sh` içindeki sürüm ve özet birlikte değişir.
5. **GitHub Pages.** Depo > Settings > Pages > Source: **GitHub Actions**.
6. **Uyarı e-postası.** GitHub > Settings > Notifications > Actions için e-posta açık olmalıdır. GitHub zamanlanmış işin uyarısını zamanlamayı en son değiştiren hesaba gönderir. Actions sayfasından `weekly-alert` bir kez elle çalıştırılıp denenebilir.

## 3. İmza anahtarı devri

Ralli tahminini Mac'in anahtarı imzaladı. Özel anahtar taşınmaz: VPS kendi anahtarını üretir, Mac son imzasıyla yetkiyi devreder. Bu adım haftalık seri kaydından önce yapılır.

1. VPS'te anahtar üretin; çıkan 64 karakter parmak izidir:

   ```sh
   xborsa-run keygen
   sudo -iu xborsa openssl ec -in /opt/xborsa/private/keys/signing.pem -pubout
   ```

   İkinci komut yalnız **açık** anahtarı yazar.
2. Açık anahtarı (`-----BEGIN PUBLIC KEY-----` satırından itibaren) Mac'te `vps.pub` dosyasına koyun ve parmak izini karşılaştırın:

   ```sh
   openssl pkey -pubin -in vps.pub -outform DER | shasum -a 256
   ```

3. Yeni parmak izini README'ye ekleyip gönderin, tanığa e-postayla bildirin.
4. Mac'te, depo klasöründe:

   ```sh
   git pull --ff-only
   cargo run --release -p xborsa-cli -- key-add vps.pub
   ```

5. VPS'te `xborsa-run verify --online`. İki `ANAHTAR` satırı görünmelidir.

**Devirden sonra deftere yalnız VPS yazar.** Mac'in anahtarıyla yazılan olay reddedilir. Mac'te `register`, `forecast`, `settle` gibi komutlar çalıştırılmaz.

## 4. Haftalık seriyi hazırlama

Son an: ilk tahmin pazarı 3 Ocak 2027, 21:00 UTC. Eğitim verisi 25 Aralık 2026'da bittiğinden geçmiş 26 Aralık 03:00 TSİ'den sonra indirilir.

$10 sınırı `private/x_cost.jsonl` dosyasından, indirilen sayfalar `private/x_cache/` klasöründen izlenir. Bu ikisi tek makinede tutulur; yoksa harcama sıfırdan sayılır ve geçmiş yeniden satın alınır.

### A. X verisi Mac'te indirildiyse

`x probe`, `x history` ve `weekly train` VPS'te **yeniden çalıştırılmaz**. Veri, VPS'te ilk X isteğinden ve zamanlayıcılardan önce taşınır. Mac'te, depo klasöründe:

```sh
COPYFILE_DISABLE=1 tar -C private -cz x_cache x_cost.jsonl raw | ssh root@SUNUCU '
  set -e; cd /opt/xborsa/private
  if [ -e x_cost.jsonl ] || [ -e x_cache ]; then echo "VPS üzerinde X verisi var; durun" >&2; exit 1; fi
  tar -xz --no-same-owner
  chown -R xborsa:xborsa x_cache x_cost.jsonl raw'
```

İki makinede sonuçlar aynı olmalıdır:

```sh
ozet='find x_cache x_cost.jsonl raw -type f -exec sha256sum {} + | LC_ALL=C sort | sha256sum'
(cd private && sh -c "$ozet"); ssh root@SUNUCU "cd /opt/xborsa/private && $ozet"
```

Aynıysa Mac'in artık X isteği göndermemesi için token'ı silin: `rm private/credentials/x-bearer`. `private/keys/` taşınmaz; VPS'in kendi anahtarı vardır (3. bölüm).

Model dosyası Mac'te üretildiyse aşağıdaki `git add`, `commit` ve `push` adımları da Mac'te yapılır; VPS'te yalnız `xborsa-run weekly register` çalıştırılır.

### B. Mac'te hiç X isteği gönderilmediyse

```sh
xborsa-run x probe      # $0.06; hata veya sıfır toplam varsa durun
xborsa-run x history    # yaklaşık $5.64
xborsa-run weekly train # configs/weekly-2027-models.json yazar
```

### Kayıt

Model dosyasını inceleyin, sonra gönderin ve seriyi kaydedin. Kayıt geri alınamaz; önce takvim, kontratlar ve analiz planı son hâlini almış olmalıdır.

```sh
sudo -iu xborsa git -C /opt/xborsa add configs/weekly-2027-models.json
sudo -iu xborsa git -C /opt/xborsa commit -m "Haftalık seri modelleri"
sudo -iu xborsa git -C /opt/xborsa push origin HEAD:main
xborsa-run weekly register
```

Zamanlayıcıları açın:

```sh
systemctl enable --now xborsa-{live-run,close-week,settle,backup}.timer
systemctl list-timers 'xborsa-*'
```

Uzman taraması ayrı tutulur. Haftalık seri kaydedildikten, `private/experts/people.json` ve YouTube anahtarı yerleştirildikten sonra: `systemctl enable --now xborsa-experts.timer`.

## 5. Zamanlama

| İş | UTC | TSİ |
|---|---|---|
| `live-run` (tahmin, sonuç) | pazar 09:00, 15:00, 19:30 | 12:00, 18:00, 22:30 |
| `close-week` (boş hücreye `missed`) | pazar 21:05 ve her açılış | pazartesi 00:05 |
| `settle` (sonuç) | her gün 12:00 | 15:00 |
| `private/` yedeği | her gün 02:30 | 05:30 |
| GitHub'daki eksik hücre uyarısı | pazar 16:30, 20:15 | 19:30, 23:15 |

Sunucu kapalıyken kaçan iş açılışta çalışır. İşler birbirini bekler. Güvenlik güncellemesi gerektirirse sunucu 04:30 UTC'de kendini yeniden başlatır (`--shared` kurulumunda başlatmaz). GitHub zamanlanmış işleri gecikebilir; uyarı kesin saatinde gelmeyebilir.

Eksik hücre uyarısı gelirse son an pazartesi 00:00 TSİ'dir:

```sh
journalctl -u xborsa@live-run --since today
systemctl start xborsa@live-run
```

İkinci çalıştırma aynı hücreyi yeniden yazmaz. `settle` işinin "ikinci kaynak bekleniyor" diyerek başarısız görünmesi beklenir; ertesi gün yeniden denenir.

**"Depo güncellenemedi" veya "GitHub'a gönderilmemiş kayıt var".** Mac'ten ve VPS'ten aynı anda gönderim olmuştur. Zorla gönderme veya `rebase` yapmayın; ikisini birleştirin:

```sh
sudo -iu xborsa git -C /opt/xborsa pull --no-rebase --no-edit origin main
sudo -iu xborsa git -C /opt/xborsa push origin HEAD:main
```

Bunu önlemek için pazar günleri Mac'ten kod göndermeyin.

## 6. Elle kayıt

Dosyayı önce `private/` altına koyun; `xborsa` kullanıcısı başka klasörleri okuyamaz.

```sh
install -d -o xborsa -g xborsa -m 700 /opt/xborsa/private/belge
install -o xborsa -g xborsa -m 600 /root/dosya.pdf /opt/xborsa/private/belge/

# Tanık videosu veya beyanı
xborsa-run evidence private/belge/dosya.pdf --witness --subject "W1 beyanı"
# Midas: seri ve araç, ilk işlemden önce
xborsa-run evidence private/belge/dosya.pdf --subject "Midas: seri ve araç"
# Resmî uzlaşma fiyatı (Yahoo eksikse veya fark %1'i aşıyorsa)
xborsa-run official weekly-2027-W01-GC --base 0 --end 0 --document private/belge/dosya.pdf
```

`--subject` herkese açık yazılır; ad, hesap veya tutar yazmayın. Örnekteki sıfırların yerine belgedeki fiyatlar gelir.

## 7. Yedek

`private/` klasörünün tamamı, imza anahtarı dahil, `age` ile şifrelenir. Anahtar yedeğe girer, çünkü VPS kaybolursa yeni anahtara devri ancak eski anahtar imzalayabilir. Arşivi yalnız Mac'teki age anahtarı açar.

1. Mac'te `brew install age` ve `age-keygen -pq=false -o ~/xborsa-yedek.key`. Ubuntu 24.04'teki `age`, yeni sürümlerin varsayılan `age1pq1...` anahtarını tanımaz. Bu dosyayı parola yöneticinize de koyun; kaybolursa yedekler açılmaz.
2. Cloudflare R2'de yalnız ilgili bucket'a **Object Read & Write** yetkili bir token üretin.
3. `nano /etc/xborsa/backup.env`:
   - `AGE_RECIPIENT`: `age-keygen` çıktısındaki `age1...` açık anahtar
   - `R2_BUCKET`, `R2_PREFIX`: bucket ve klasör adı
   - `RCLONE_CONFIG_R2_ENDPOINT`: `https://HESAP_KİMLİĞİ.r2.cloudflarestorage.com`
   - `RCLONE_CONFIG_R2_ACCESS_KEY_ID`, `RCLONE_CONFIG_R2_SECRET_ACCESS_KEY`
4. Deneme: `systemctl start xborsa-backup && journalctl -u xborsa-backup -n 20`

omp girişi, deploy key ve `/etc/xborsa` yedeklenmez; yeniden üretilir. Eski yedekler silinmez; istenirse bucket'a yaşam döngüsü kuralı eklenir.

### Geri yükleme denemesi

İlk yedekten sonra ve üç ayda bir yapılır. R2'den son `private-....tar.gz.age` dosyasını Mac'e indirin, sonra:

```sh
deneme=$(mktemp -d)
git clone https://github.com/nyeroglu/x-borsa-backtest "$deneme/depo"
age -d -i ~/xborsa-yedek.key private-*.tar.gz.age | tar -xz -C "$deneme/depo"
cd "$deneme/depo"
openssl pkey -in private/keys/signing.pem -pubout -outform DER | shasum -a 256
cargo run --release -p xborsa-cli -- verify --online --source
cd ~ && rm -rf "$deneme"
```

Başarılı sayılması için: parmak izi VPS anahtarıyla aynı, `verify` çıkış kodu 0 ve haftalık tahminler başladıysa `KAYNAK` bölümünde "`private/` verilmedi" notu yok. Klasör imza anahtarını içerir; son satırı atlamayın.

### VPS kaybolursa

1. Eski sunucunun çalışmadığından emin olun. Aynı anda iki sunucu yazmamalıdır.
2. Yeni sunucuda 1. ve 2. bölümü uygulayın, zamanlayıcıları açmayın.
3. Yedekteki `private/` içeriğini `/opt/xborsa/private/` altına koyun: `chown -R xborsa:xborsa /opt/xborsa/private`.
4. `xborsa-run verify --online --source`, sonra zamanlayıcılar.

## 8. Kontrol

```sh
systemctl list-timers 'xborsa-*'
systemctl list-units --failed
journalctl -u 'xborsa@*' --since -7d
xborsa-run verify --online
```

VPS'i yeniden başlatın; iki dakika sonra `journalctl -u xborsa@close-week -b` yeni bir çalışma göstermelidir.
