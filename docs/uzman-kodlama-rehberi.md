# Uzman yayınlarını kodlama rehberi

Kodlayıcı videoyu izler ve kişinin piyasa iddialarını sabit kurallarla kaydeder. İddianın doğru çıkıp çıkmadığına bakmaz.

## Başlamadan önce

- AI yanıtlarına, sonuç tablolarına ve diğer kodlayıcının dosyasına bakmayın.
- Videoyu `link` alanındaki adresten baştan sona izleyin.
- Dosyalar `private/experts/coding/<lock_id>-<kodlayıcı>.json` yolundadır. Kişi, video ve alıntı içerdikleri için paylaşılmaz, depoya eklenmez.

## Süre

Kodlama iki sınırdan erken olanına kadar deftere girmelidir: yayından sonraki 14 gün ve iddianın vade günü. Vade gününde yapılan kodlama geç sayılır. Geç kodlanan iddia ayrı tabloda gösterilir, AI karşılaştırmasına girmez.

## Birinci kodlayıcı

Dosyada otomatik bulunan adaylar vardır. Her aday için:

- Doğruysa olduğu gibi bırakın.
- Alanı yanlışsa düzeltin. Varlığı, türü, yönü, seviyesi veya vadesi değişen iddia ayrı tabloda gösterilir.
- Kişi böyle bir şey söylemediyse `claim` alanını `null` yapın. Satırı silmeyin; `claim_id` değerine dokunmayın.
- Listede olmayan bir iddia bulursanız sona `{"claim_id": null, "claim": {...}}` biçiminde ekleyin.

## İkinci kodlayıcı

Videoların yaklaşık beşte biri rastgele seçilir; hiç iddia bulunmamış görünen videolar da seçilebilir. Liste boş gelir. Bütün iddiaları kendiniz bulup ekleyin. İddia yoksa listeyi boş gönderin.

## Alanlar

| Alan | Değer |
|---|---|
| `asset` | `BIST100`, `SP500`, `USDTRY`, `XAU_OZ`, `XAU_GRAM`, `XAG_OZ`, `XAG_GRAM`, `BRENT`, `WTI`, `BTC`; listede yoksa `null` |
| `kind` | `direction`: yükselir veya düşer. `level_end`: vade günündeki seviye. `level_within`: vadeye kadar herhangi bir gün görülecek seviye |
| `direction` | `direction` türünde `up` veya `down`; diğerlerinde `null` |
| `level` | Seviye türlerinde söylenen sayı; `direction` türünde `null` |
| `maturity` | Vadenin son takvim günü, `YYYY-AA-GG`; söylenmediyse `null` |
| `conditional` | "Faiz inerse yükselir" gibi koşula bağlıysa `true` |
| `quoted` | Başkasının görüşünü aktarıyorsa `true` |
| `by_expert` | Sözü örneklemdeki kişi kendi görüşü olarak söylüyorsa `true` |
| `at_seconds` | Sözün videoda başladığı saniye |
| `explained` | Kişi önceki ters görüşünden neden döndüğünü açıklıyorsa `true` |
| `quote` | Kısa alıntı |
| `note` | Kararınızın kısa gerekçesi |

## Karar kuralları

- Her varlık ve her vade için ayrı satır açın.
- Söylenmeyeni tahmin etmeyin. "Yakında" veya "orta vadede" bir vade değildir.
- Vade, söylenen dönemin son takvim günüdür: "yıl sonu" 31 Aralık, "ay sonu" ayın son günü, "bu hafta" o haftanın pazar günü. O gün seans yoksa program önceki kapanışı kullanır.
- Koşullu, vadesiz veya başkasından aktarılan sözleri silmeyin; ilgili alanla işaretleyin. Bunlar puanlanmaz ama nedeniyle birlikte sayılır.
- Altın ve gümüşte ons ile gramı karıştırmayın. Birim anlaşılmıyorsa `asset` alanını `null` yapıp nota yazın.
- "39 olur" gibi seviyelerde yön yazmayın. Yön, yayından önceki son kapanışa göre hesaplanır.

## Gönderme ve düzeltme

Dosyayı kaydedip proje yürütücüsüne haber verin. Yürütücü dosyayı deftere işler; defterde yalnız rastgele kimlikler ve dosyanın özeti görünür.

Gönderilen kodlama silinmez. Hata varsa aynı dosyayı düzeltin, gerekçeyi en üst düzeydeki `note` alanına yazın ve dayanak belgesini verin. Eski kayıt defterde kalır, yeni kayıt ona bağlanır. Veri kilidinden sonra gelen düzeltme sonucu değiştirmez; yalnız ek hata listesinde yer alır.
