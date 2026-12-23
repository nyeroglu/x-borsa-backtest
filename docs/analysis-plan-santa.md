# Noel Baba rallisi 2026: analiz planı

Bu dosya ilk tahminden önce imzalanır ve sonra değiştirilmez.

## Soru

Aralık ayının son 5 seansı ile Ocak ayının ilk 2 seansından oluşan 7 seanslık pencerede endeks yükselecek mi?

| Kimlik | Endeks | Baz kapanışı | Bitiş kapanışı |
|---|---|---|---|
| `santa-2026-US` | S&P 500 | 23 Aralık 2026 | 5 Ocak 2027 |
| `santa-2026-TR` | BIST 100 | 24 Aralık 2026 | 5 Ocak 2027 |

25 Aralık 2026'da Borsa İstanbul açık, NYSE kapalıdır; baz günleri bu yüzden farklıdır. 1 Ocak 2027'de iki borsa da kapalıdır.

## Tahmin yöntemi

- Tahmin yalnız tarihsel orandır: `p = (yükselen + 1) / (yıl + 2)`.
- S&P 500 örneklemi 1947/48–2025/26 (79 sezon). 1957 öncesi değerler öncül endekstir.
- BIST 100 örneklemi 1997/98–2025/26 (29 sezon).
- S&P 500 geçmişi Yahoo Finance `^GSPC`. BIST 100'de 2016/17 sezonuna kadar (dahil) Yahoo `XU100.IS`, sonrası İş Yatırım. Bir sezonun iki ucu her zaman aynı kaynaktandır.
- BIST kaynağı 2017/18'de değişir, çünkü Yahoo 2017'den itibaren borsanın açık olduğu 25 Aralık seanslarını boş verir ve baz günü bir seans kayar. İki kaynak 29 sezonun tamamında ayrı ayrı hesaplandı; tarihler bazı sezonlarda farklı, yön hepsinde aynıdır. Seçim olasılığı değiştirmez.
- Başlangıç yılları sabittir. Yahoo'nun S&P 500 verisi 1928'den başlar ve bütün geçmiş 98 sezonda 75 yükseliş verir; sonuç farklı olduğu için burada açıkça yazılır.
- Sezon bazında sonuçlar `configs/santa-2026-history.csv` dosyasındadır.
- X verisi, haber, uzman görüşü veya yapay zekâ kullanılmadı.

## Son an

İki tahmin için de `2026-12-24T14:00:00Z` (17:00 TSİ). Değişmez. Kaçırılırsa `missed` yazılır.

Hesap 2026 yılına ait hiçbir fiyatı kullanmaz. S&P 500 bazı tahmin kaydından önce oluşmuş olabilir; bu, tahmine bilgi taşımaz, çünkü tahmin yalnız geçmiş sezonların sayımına bağlıdır.

## Sonuç ve skor

- Sonuç `bitiş > baz` ise 1, değilse 0. Eşitlik 0'dır.
- `Brier = (p - y)²`.
- Yön: `p >= 0,5` yükseliş.
- Sanal bahis eşiği `p0 = 0,5`, 1 birim: doğru `+1`, yanlış `-1`, kaçırılan `-1`.
- Sonuç 7 Ocak 2027 12:00 TSİ'den itibaren yazılır.
- S&P 500 için Yahoo ve FRED, BIST 100 için İş Yatırım ve Yahoo karşılaştırılır. Kaynakların yönü aynıysa birincil kaynak (Yahoo; BIST'te İş Yatırım) kullanılır. Yön farklıysa S&P 500'de FRED, BIST 100'de İş Yatırım geçerlidir. İkinci kaynak yoksa 7 gün beklenir, sonra sonuç `single_source` olarak yazılır.

## Yorum sınırı

Tek olay model başarısını kanıtlamaz. İki tahminin tutması da tutmaması da yöntemin iyi veya kötü olduğunu göstermez. Bu seri, kayıt sisteminin çalıştığını gösteren bir vitrindir.
