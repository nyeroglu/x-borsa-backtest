<script lang="ts">
	import { page } from '$app/state';
	import Command from '#lib/Command.svelte';
	import Copy from '#lib/Copy.svelte';
	import Status from '#lib/Status.svelte';
	import { REPO } from '#lib/ledger.ts';
	import { CLONE, DOCKER, LIMITS, VERIFY } from '#lib/rules.ts';

	const SECTIONS = [
		['imza', 'Bir tahmin nasıl kilitlenir?'],
		['zaman', 'Ne zaman “zamanında” sayılır?'],
		['skor', 'Skor ve tahmin puanı'],
		['tahminciler', 'Tahminciler'],
		['hipotez', 'H1 ve H2 nasıl sınanır?'],
		['sayaclar', 'Sayaçların anlamı'],
		['sinirlar', 'Sınırlar'],
		['dogrulama', 'Kendiniz doğrulayın'],
		['belgeler', 'Analiz planları']
	];
	const FORECASTERS = [
		['Tarihsel oran', 'Yalnız Noel Baba rallisi', '(yükselen + 1) / (yıl + 2)'],
		['Sabit oran', 'Endeks ve emtia', 'Endekste geçmiş yükseliş oranı, emtiada %50. Aynı zamanda puan eşiğidir (p0).'],
		['Fiyat modeli', 'Endeks ve emtia', 'Son 5, 20 ve 60 seansın getirisi ve oynaklık. Katsayılar yıl boyunca dondurulur.'],
		['Fiyat + X modeli', 'Yalnız endeks', 'Fiyat modeline X’teki gönderi sayısı, olumlu/olumsuz denge ve değişimi eklenir.'],
		['DeepSeek, GPT, Gemini', 'Endeks ve emtia', 'Üçü de aynı metni alır: ad, tarih, son 61 kapanış, p0 ve soru. İlk geçerli yanıt bağlayıcıdır.'],
		['AI medyanı', 'Endeks ve emtia', 'Zamanında kanıtlı en az iki AI yanıtının medyanı. Türetilmiş ölçüdür, hücre sayılmaz.']
	];
</script>

<svelte:head><title>Yöntem | x-borsa-backtest</title></svelte:head>

<h1>Yöntem ve doğrulama</h1>
<p class="lede">Amaç, tahminin sonuçtan önce yapıldığını ve kötü sonuçların silinmediğini herkesin denetleyebilmesidir.</p>

<nav aria-label="Bu sayfada">
	<ul>{#each SECTIONS as [id, title] (id)}<li><a href="#{id}">{title}</a></li>{/each}</ul>
</nav>

<section id="imza">
	<h2>Bir tahmin nasıl kilitlenir?</h2>
	<ol>
		<li><strong>Kayıt.</strong> Hedefler, son anlar ve kurallar tahminden önce deftere yazılır. Hangi tahmincinin hangi hedefi yanıtlayacağı da bellidir.</li>
		<li><strong>Zincir.</strong> Her olay dosyası bir önceki dosyanın SHA-256 özetini taşır. Aradan bir olay silinirse zincir kopar.</li>
		<li><strong>İmza.</strong> Dosya ECDSA P-256 anahtarıyla imzalanır. Tek bayt değişse imza geçersiz olur.</li>
		<li><strong>Zaman damgası.</strong> DigiCert ve freeTSA, imzanın o anda var olduğunu RFC 3161 damgasıyla belgeler. En az biri şarttır.</li>
		<li><strong>Rekor.</strong> Özet ve imza, Sigstore’un yalnız eklenebilen herkese açık günlüğüne yazılır.</li>
		<li><strong>GitHub.</strong> Dosyanın tamamı herkese açık depoya gönderilir.</li>
	</ol>
	<h3>Zaman damgası neden yetmez?</h3>
	<p>
		Damga yalnız “bu dosya o anda vardı” der. Biri yükseliş, biri düşüş diyen iki tahmin hazırlayıp sonradan
		tutanı yayımlamayı engellemez. Rekor kayıtları ise açık anahtarla aranabilir: defterde karşılığı olmayan
		bir kayıt varsa denetim <code>DEFTER DIŞI KAYIT</code> hatası verir.
	</p>
	<h3>İmza anahtarı</h3>
	<p>Parmak izi ilk kayıttan önce depoda ilan edildi. <code>verify</code> çıktısındaki <code>ANAHTAR</code> satırı bununla aynı olmalıdır.</p>
	{#each page.data.site.key_ids as id (id)}
		<p class="key"><code>{id}</code> <Copy text={id} label="Parmak izini kopyala" /></p>
	{/each}
</section>

<section id="zaman">
	<h2>Ne zaman “zamanında” sayılır?</h2>
	<p>Hem zaman damgası hem Rekor kaydı son andan önce olmalıdır.</p>
	<ul>
		<li>Damga zamanında ama Rekor kaydı geç veya eksikse tahmin <strong>zamanında taahhüt kanıtı yok</strong> etiketini alır. Ana testlere girmez, ama olasılığı görünür ve duyarlılık sonucunda sayılır.</li>
		<li>Son ana kadar tahmin yoksa <strong>kaçırıldı</strong> yazılır. Sonradan doldurulamaz.</li>
		<li>Yanlış girilmiş bir sonuç, gerekçesi ve belgesiyle düzeltilebilir; eski kayıt görünür kalır. Tahmin hiçbir zaman düzeltilemez.</li>
	</ul>
</section>

<section id="skor">
	<h2>Skor ve tahmin puanı</h2>
	<p>Bitiş kapanışı bazdan yüksekse sonuç 1, değilse 0’dır. Eşitlik “yükselmedi” sayılır.</p>
	<dl class="facts">
		<dt>Brier skoru</dt><dd>(olasılık − sonuç)². 0 kusursuzdur; her soruya %50 demek 0,25 verir.</dd>
		<dt>Yön</dt><dd>Olasılık %50 veya üstündeyse “yükselir”, altındaysa “yükselmez”.</dd>
		<dt>Tahmin puanı</dt><dd>Her hedefte resmî tahmine verilir. Olasılık eşiğe (p0) eşit veya üstündeyse “yükselir”, altındaysa “yükselmez” diye puanlanır. Yalnız isabet ölçüsüdür; para yatırılmaz, ödül verilmez.</dd>
		<dt>Doğru yükseliş</dt><dd>(1 − p0) / p0 puan alır.</dd>
		<dt>Doğru yükselmedi</dt><dd>p0 / (1 − p0) puan alır.</dd>
		<dt>Yanlış veya kaçırılmış</dt><dd>−1 puan.</dd>
	</dl>
	<h3>Eşik neden %50 değil?</h3>
	<p>
		Piyasa haftaların çoğunda yükseliyorsa “yükselir” demek kolaydır. Eşik bu kolaylığı hesaba katar; geçmiş oranı
		aşmayan bir tahmin fazladan puan getirmez.
	</p>
	<p>
		Örnek: tahmin %60, eşik %75 ve piyasa yükselmedi. %60 yükseliş dediği için <Status value="wrong" label="yön yanlıştır" />.
		Ama %75’in altında kaldığı için “yükselmez” diye puanlanır ve 0,75 / 0,25 = <strong>+3 puan</strong> alır. Yön ve
		puan bu yüzden ayrı sayılır.
	</p>
</section>

<section id="tahminciler">
	<h2>Tahminciler</h2>
	<div class="scroll">
		<table>
			<thead><tr><th scope="col">Tahminci</th><th scope="col">Nerede</th><th scope="col">Nasıl</th></tr></thead>
			<tbody>
				{#each FORECASTERS as [name, where, how] (name)}<tr><th scope="row">{name}</th><td>{where}</td><td>{how}</td></tr>{/each}
			</tbody>
		</table>
	</div>
	<p>Resmî tahmin, tahmin puanının hesaplandığı tahmindir: endekste fiyat + X modeli, emtiada fiyat modeli, rallide tarihsel oran.</p>
</section>

<section id="hipotez">
	<h2>H1 ve H2 nasıl sınanır?</h2>
	<dl class="facts">
		<dt>H1</dt><dd>X verisi eklenen model, yalnız fiyat kullanan modelden daha az mı yanılıyor? İki endeks, 52 hafta.</dd>
		<dt>H2</dt><dd>AI medyanı, fiyat modelinden daha az mı yanılıyor? 2 endeks ve 15 emtia, 52 hafta.</dd>
	</dl>
	<ul>
		<li>Her hafta varlıkların Brier farkının ortalaması alınır; bir hafta bir gözlemdir.</li>
		<li>Haftalar arası bağımlılık HAC(4) ile hesaba katılır, iki test Holm yöntemiyle düzeltilir.</li>
		<li>“Desteklendi” için ortalama fark pozitif ve düzeltilmiş iki yönlü p değeri 0,05’in altında olmalıdır.</li>
		<li>p değeri yalnız bütün hedefler sonuçlanınca hesaplanır; arada yayımlanmaz.</li>
		<li>Test küçük etkileri büyük olasılıkla kaçırır. “Desteklenmedi”, etkinin olmadığının kanıtı değildir.</li>
	</ul>
	<p>Kurallar ilk haftadan önce imzalanır ve sonra değişmez.</p>
</section>

<section id="sayaclar">
	<h2>Sayaçların anlamı</h2>
	<dl class="facts">
		<dt>PLANLANAN</dt><dd>Kayıtta sözü verilen bütün hedef × tahminci hücreleri.</dd>
		<dt>YAYIMLANAN</dt><dd>İmzalanıp deftere giren tahminler; kanıtsızlar dahil.</dd>
		<dt>KANITSIZ</dt><dd>Yayımlanan, ama Rekor kaydı geç veya eksik olanlar.</dd>
		<dt>KAÇIRILAN</dt><dd>Son ana kadar yapılmayan tahminler.</dd>
		<dt>GEÇERSİZ</dt><dd>Tahmin var, ama sonuç yok: haftada seans yapılmadı veya fiyat bulunamadı.</dd>
		<dt>BEKLEYEN</dt><dd>Son anı gelmemiş veya sonucu henüz yazılmamış hücreler.</dd>
		<dt>YÖN DOĞRU, YÖN YANLIŞ</dt><dd>Sonucu yazılmış tahminler.</dd>
		<dt>DÜZELTİLEN</dt><dd>Sonucu belgeyle düzeltilen hedefler.</dd>
		<dt>NET PUAN</dt><dd>Bütün tahmin puanlarının toplamı.</dd>
	</dl>
</section>

<section id="sinirlar">
	<h2>Sınırlar</h2>
	<ul>{#each LIMITS as l (l)}<li>{l}</li>{/each}</ul>
</section>

<section id="dogrulama">
	<h2>Kendiniz doğrulayın</h2>
	<p>Bu siteye güvenmeniz gerekmez. Rust 1.99.1, <code>openssl</code> 3 ve <code>git</code> yeterlidir.</p>
	<Command code={`${CLONE}\n${VERIFY}`} />
	<h3>Docker ile</h3>
	<p>Rust kurmadan aynı denetim. Defter konteynere salt okunur bağlanır.</p>
	<Command code={DOCKER} />
	<h3>Çıktı nasıl okunur?</h3>
	<dl class="facts">
		<dt>KAYIT</dt><dd>Zincir, imzalar, damgalar, Rekor kanıtları, son anlar ve planlanan her hücrenin karşılığı. <code>--online</code>, Rekor’da defter dışı kayıt arar.</dd>
		<dt>HESAP</dt><dd>Model olasılıkları, getiri, skor ve tahmin puanı yeniden hesaplanır.</dd>
		<dt>KAYNAK</dt><dd><code>--source</code>, kapanış fiyatlarını kaynaktan yeniden indirir.</dd>
		<dt>Çıkış kodu</dt><dd>0 geçti, 1 hata var, 2 denetlenemedi. 2 geçti sayılmaz.</dd>
	</dl>
	<p>Ayrıntılar ve lisanslar <a href={REPO}>depodadır</a>.</p>
</section>

<section id="belgeler">
	<h2>Analiz planları</h2>
	<p>Önceden sabitlenen analiz planları ve kodlama kuralları doğrudan depodan okunabilir:</p>
	<ul>
		<li><a href="{REPO}/blob/main/docs/analysis-plan-santa.md">Noel Baba rallisi 2026 analiz planı</a></li>
		<li><a href="{REPO}/blob/main/docs/analysis-plan-weekly.md">2027 haftalık serisi analiz planı</a></li>
		<li><a href="{REPO}/blob/main/docs/ek-analiz-plani.md">2027 haftalık serisi ek (ikincil) analiz planı</a></li>
		<li><a href="{REPO}/blob/main/docs/uzman-kodlama-rehberi.md">Uzman yayınlarını kodlama rehberi</a></li>
	</ul>
</section>

<style>
	nav ul { columns: 2; column-gap: 2.5rem; font-family: var(--sans); font-size: 0.9375rem; list-style: none; padding: 0; }
	nav li { break-inside: avoid; }
	section > h3 { margin-top: 1.75rem; }
	.key { display: flex; flex-wrap: wrap; align-items: center; gap: 0.5rem; max-width: none; }
	.facts { max-width: 52rem; }
	@media (max-width: 40rem) { nav ul { columns: 1; } }
</style>
