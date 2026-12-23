<script lang="ts">
	import { page } from '$app/state';
	import { resolve } from '$app/paths';
	import Counters from '#lib/Counters.svelte';
	import Hash from '#lib/Hash.svelte';
	import Hypotheses from '#lib/Hypotheses.svelte';
	import Rally from '#lib/Rally.svelte';
	import { time } from '#lib/format.ts';

	let { data } = $props();
	const site = $derived(page.data.site);

	const QUESTIONS = [
		['X gönderileri, yalnız fiyat kullanan modele ek tahmin başarısı sağlıyor mu?', '52 hafta; S&P 500 ve BIST 100', 'Ana (H1)', '/tahminler'],
		['AI modelleri basit fiyat modelinden iyi tahmin ediyor mu?', '52 hafta; 2 endeks ve 15 emtia', 'Ana (H2)', '/emtia'],
		['Uzmanlar mı, AI mı daha isabetli?', 'Aynı sorularda karşılaştırma', 'Betimsel', '/uzmanlar'],
		['Noel Baba rallisi 2026’da görülecek mi?', 'İki imzalı tahmin', 'Vitrin', '/tahminler'],
		['X metinleri 2014–2015’te hisse getirisini öngörüyor muydu?', 'StockNet, 87 hisse', 'Destekleyici', '/geriye-donuk']
	] as const;
</script>

<svelte:head>
	<title>Önceden imzalanan piyasa tahminleri</title>
	<meta name="description" content="Sonuç belli olmadan imzalanan piyasa tahminleri ve sonradan denetimi." />
</svelte:head>

<h1>Sonuç belli olmadan imzalanan piyasa tahminleri</h1>
<p class="lede">
	Her tahmin, piyasa sonucu oluşmadan imzalanır, zaman damgası alır ve herkese açık bir günlüğe yazılır.
	Sonra gerçekleşen fiyatla karşılaştırılır. Yanlış ve kaçırılmış tahminler de defterde kalır.
</p>

<section>
	<h2>Defterin sayımı</h2>
	<Counters counts={site.counts} />
	<p class="note">
		Birim, bir hedef için bir tahmincinin tahminidir. Planlanan = Kaçırılan + Geçersiz + Bekleyen + Yön doğru
		+ Yön yanlış. Kanıtsız olanlar yayımlananların içindedir.
		<a href="{resolve('/yontem')}#sayaclar">Sayaçların anlamı</a>
	</p>
</section>

<section>
	<h2>Noel Baba rallisi 2026</h2>
	<p>
		Aralık’ın son 5 ve Ocak’ın ilk 2 seansında endeks yükselecek mi? Olasılık yalnız geçmiş yılların
		sayımından gelir; X, haber veya yapay zekâ kullanılmadı. İki tahminin tutması ya da tutmaması yöntemin
		başarısını göstermez.
	</p>
	<div class="pair">
		{#each data.rallies as rally (rally.target.id)}<Rally {...rally} />{/each}
	</div>
</section>

{#if data.hypotheses}
	<section>
		<h2>Ana sonuçlar: haftalık seri 2027</h2>
		<Hypotheses data={data.hypotheses} />
	</section>
{/if}

<section>
	<h2>Araştırma soruları</h2>
	<div class="scroll">
		<table>
			<thead><tr><th scope="col">Soru</th><th scope="col">Test</th><th scope="col">Makaledeki yeri</th></tr></thead>
			<tbody>
				{#each QUESTIONS as [question, test, role, href] (question)}
					<tr><th scope="row"><a href={resolve(href)}>{question}</a></th><td>{test}</td><td>{role}</td></tr>
				{/each}
			</tbody>
		</table>
	</div>
</section>

<section>
	<h2>Son denetim</h2>
	<dl class="facts">
		<dt>Sonuç</dt>
		<dd>
			{site.exit_code === 0 ? 'Geçti' : 'Denetlenemeyen bölüm var'} ({time(site.generated_at)})
		</dd>
		<dt>Son olayın özeti</dt>
		<dd><Hash value={site.head} name="Son olay özeti" /></dd>
		<dt>Olay sayısı</dt>
		<dd>{site.last.seq}</dd>
	</dl>
	<p>Bu site yalnız gösterir. Denetimi <a href="{resolve('/yontem')}#dogrulama">kendi bilgisayarınızda çalıştırabilirsiniz</a>.</p>
</section>

<style>
	.pair { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 26rem), 1fr)); gap: 1.25rem; margin-top: 1.5rem; }
	tbody th { font-weight: 400; }
</style>
