<script lang="ts">
	import Forest from '#lib/Forest.svelte';
	import { day, num, pValue, pct, signed, signedPct } from '#lib/format.ts';
	import { REPO } from '#lib/ledger.ts';

	let { data } = $props();
	const s = $derived(data.retro.stocknet);
	const power = $derived(data.retro.power);
	const qwen = $derived(data.retro.qwen);
	const ASSETS: Record<string, string> = { SP500: 'S&P 500', BIST100: 'BIST 100' };
	const INDEX = [
		['base', 'Sabit oran'],
		['price', 'Yalnız fiyat'],
		['price_x', 'Fiyat + X'],
		['price_x_pre', 'Fiyat + X, kısa pencere']
	] as const;

	const MODELS = [
		['price', 'Yalnız fiyat'],
		['attention', 'Fiyat + gönderi sayısı'],
		['full', 'Fiyat + gönderi sayısı + duygu'],
		['placebo', 'Plasebo: duygu hisseler arasında karıştırılmış']
	] as const;
	const DIFFS = [
		['price_minus_full', 'Yalnız fiyat − bütün özellikler'],
		['price_minus_attention', 'Yalnız fiyat − gönderi sayılı'],
		['price_minus_placebo', 'Yalnız fiyat − plasebo'],
		['placebo_minus_full', 'Plasebo − bütün özellikler']
	] as const;
	const gain = $derived(s ? s.brier_difference.price_minus_full : null);
	const costly = $derived(s?.sharpe_difference.find((d) => d.cost_bp > 0));
</script>

<svelte:head><title>Geriye dönük testler | x-borsa-backtest</title></svelte:head>

<h1>Geriye dönük testler</h1>
<p class="lede">
	Bu sonuçlar destekleyicidir. Önceden imzalanmış tahmin değildir ve canlı serideki H1’in kanıtı sayılmaz.
</p>

{#if s && gain}
	<section>
		<h2>StockNet 2014–2015: X metinleri hisse getirisini öngörüyor muydu?</h2>
		<p class="answer">
			<strong>
				{gain.p >= 0.05 ? 'Bu testte katkı bulunmadı.' : gain.mean > 0 ? 'Bu testte katkı bulundu.' : 'Bu testte X özellikleri tahmini kötüleştirdi.'}
			</strong>
			X özellikleri eklenince ortalama Brier skoru {num(s.models.price.brier, 5)} değerinden {num(s.models.full.brier, 5)}
			değerine {s.models.full.brier > s.models.price.brier ? 'yükseldi, yani tahmin çok az kötüleşti' : 'düştü'}
			(p = {pValue(gain.p)}).
		</p>
		<p>
			Bütün modeller, her soruya %50 demenin skoruna ({num(s.brier_of_constant_half, 2)}) neredeyse eşittir. Yön isabeti
			{pct(Math.min(...MODELS.map(([k]) => s.models[k].direction_accuracy)))} ile {pct(Math.max(...MODELS.map(([k]) => s.models[k].direction_accuracy)))}
			arasındadır. Duygu puanlarını hisseler arasında rastgele karıştıran plasebo da gerçek duygu puanlarından
			{s.models.placebo.brier < s.models.full.brier ? 'daha kötü çıkmadı' : 'daha kötü çıktı'}.
		</p>

		<h3>Skorlar</h3>
		<div class="scroll">
			<table>
				<caption>
					Test: {day(s.test_period.first_day)} – {day(s.test_period.last_day)}, {num(s.counts.test_days)} gün,
					{num(s.counts.test_rows)} hisse-gün. Brier küçükse daha iyidir.
				</caption>
				<thead><tr><th scope="col">Model</th><th scope="col" class="n">Brier</th><th scope="col" class="n">Yön isabeti</th></tr></thead>
				<tbody>
					{#each MODELS as [key, label] (key)}
						<tr>
							<th scope="row">{label}</th>
							<td class="n">{num(s.models[key].brier, 5)}</td>
							<td class="n">{pct(s.models[key].direction_accuracy)}</td>
						</tr>
					{/each}
					<tr><th scope="row">Her soruya %50</th><td class="n">{num(s.brier_of_constant_half, 5)}</td><td class="n">—</td></tr>
				</tbody>
			</table>
		</div>

		<h3>Modeller arasındaki fark</h3>
		<Forest rows={DIFFS.map(([key, label]) => ({ label, ...s.brier_difference[key] }))} />
		<div class="scroll">
			<table>
				<caption>Günlük ortalama Brier farkı, yüz binde. Pozitifse ikinci model daha iyidir. Çizgiler ±1,96 standart hatadır; p, HAC({gain.lag}).</caption>
				<thead><tr><th scope="col">Karşılaştırma</th><th scope="col" class="n">Fark (×10⁻⁵)</th><th scope="col" class="n">p</th></tr></thead>
				<tbody>
					{#each DIFFS as [key, label] (key)}
						<tr>
							<th scope="row">{label}</th>
							<td class="n">{signed(s.brier_difference[key].mean * 1e5)}</td>
							<td class="n">{pValue(s.brier_difference[key].p)}</td>
						</tr>
					{/each}
				</tbody>
			</table>
		</div>

		<h3>Varsayımsal portföy</h3>
		<p>
			Her gün en yüksek olasılıklı hisseler alınmış, en düşükler açığa satılmış gibi hesaplandı.
			{#if s.models.full.portfolio.by_cost.every((c) => c.cost_bp === 0 || c.cumulative_return < 0) && s.models.price.portfolio.by_cost.every((c) => c.cost_bp === 0 || c.cumulative_return < 0)}
				İşlem maliyeti eklenince bütün getiri kaybolur ve her model zarar eder.
			{/if}
		</p>
		<div class="scroll">
			<table>
				<thead>
					<tr>
						<th scope="col">Model</th><th scope="col" class="n">Günlük devir</th>
						{#each s.models.price.portfolio.by_cost as c (c.cost_bp)}
							<th scope="col" class="n">Getiri, {c.cost_bp ? `${num(c.cost_bp)} baz puan maliyet` : 'maliyetsiz'}</th>
							<th scope="col" class="n">Sharpe</th>
						{/each}
					</tr>
				</thead>
				<tbody>
					{#each MODELS as [key, label] (key)}
						<tr>
							<th scope="row">{label}</th>
							<td class="n">{num(s.models[key].portfolio.mean_daily_turnover, 2)}</td>
							{#each s.models[key].portfolio.by_cost as c (c.cost_bp)}
								<td class="n">{signedPct(c.cumulative_return)}</td>
								<td class="n">{signed(c.sharpe_annualized)}</td>
							{/each}
						</tr>
					{/each}
				</tbody>
			</table>
		</div>
		{#if costly}
			<p>
				{num(costly.cost_bp)} baz puan maliyette X özellikli modelin Sharpe oranı, yalnız fiyat modelinden
				{num(Math.abs(costly.full_minus_price.difference), 2)} puan {costly.full_minus_price.difference < 0 ? 'düşüktür' : 'yüksektir'}
				(%95 aralık: {signed(costly.full_minus_price.ci95[0])} ile {signed(costly.full_minus_price.ci95[1])}).
			</p>
		{/if}

		<h3>Kullanılan veri</h3>
		<dl class="facts">
			<dt>Tekil gönderi</dt><dd>{num(s.counts.tweets.unique)}</dd>
			<dt>Panele giren gönderi</dt><dd>{num(s.counts.tweets.used)}</dd>
			<dt>Zaman aralığı dışında kalan</dt><dd>{num(s.counts.tweets.outside_panel_windows)}</dd>
			<dt>Atılan yinelenen satır</dt><dd>{num(s.counts.tweets.duplicates)}</dd>
			<dt>Hisse</dt><dd>{num(s.counts.rows.tickers_used)}</dd>
			<dt>Gönderisi olmayan hisse-gün</dt><dd>{num(s.counts.rows.used_without_post)} / {num(s.counts.rows.used)}</dd>
		</dl>

		<h3>Sınırlılıklar</h3>
		<ul>{#each s.limitations as l (l)}<li>{l}</li>{/each}</ul>

		<details>
			<summary>Yeniden üretim için sürümler ve özetler</summary>
			<dl class="facts">
				<dt>StockNet commit</dt><dd><code>{s.hashes.stocknet_commit}</code></dd>
				<dt>FinBERT revision</dt><dd><code>{s.hashes.finbert_revision}</code></dd>
				<dt>Duygu puanları (SHA-256)</dt><dd><code>{s.hashes.sentiment_sha256}</code></dd>
				<dt>Yapılandırma (SHA-256)</dt><dd><code>{s.hashes.config_sha256}</code></dd>
				<dt>Sonuç dosyası</dt><dd><a href="{REPO}/blob/main/results/stocknet.json"><code>results/stocknet.json</code></a></dd>
			</dl>
		</details>
	</section>
{/if}

{#if data.retro.index}
	<section>
		<h2>Endeks modelleri geçmişte ne yapardı?</h2>
		<p>Son katsayılarla değil, her hafta yalnız geçmişi kullanan ileri doğrulamayla üretildi (<a href="{REPO}/blob/main/configs/weekly-2027-models.json"><code>configs/weekly-2027-models.json</code></a>).</p>
		<div class="scroll">
			<table>
				<caption>Ortalama Brier skoru; küçükse daha iyidir.</caption>
				<thead>
					<tr><th scope="col">Endeks</th><th scope="col">Başlangıç</th><th scope="col" class="n">Hafta</th>{#each INDEX as [, label] (label)}<th scope="col" class="n">{label}</th>{/each}</tr>
				</thead>
				<tbody>
					{#each Object.entries(data.retro.index) as [asset, m] (asset)}
						<tr>
							<th scope="row">{ASSETS[asset] ?? asset}</th><td>{day(m.retro.from)}</td><td class="n">{num(m.retro.weeks)}</td>
							{#each INDEX as [key] (key)}<td class="n">{key in m.retro.brier ? num(m.retro.brier[key], 4) : '—'}</td>{/each}
						</tr>
					{/each}
				</tbody>
			</table>
		</div>
	</section>
{/if}

{#if power}
	<section id="guc">
		<h2>Haftalık test bir etkiyi yakalayabilir mi?</h2>
		<p>
			Gerçek veri değil, kayıttan önce yapılan benzetimdir; her satır {num(power.sims)} yapay yıldır. H1 ve H2 sütunları,
			gerçekte var olan bir etkinin bu yılların yüzde kaçında “desteklendi” sonucu verdiğini gösterir. Düşük oran, testin o etkiyi çoğunlukla kaçıracağı anlamına gelir.
		</p>
		<div class="scroll">
			<table>
				<thead>
					<tr>
						<th scope="col">Yakalanan sinyal: fiyat modeli, rakip</th><th scope="col" class="n">Etki (puan)</th>
						<th scope="col" class="n">Brier farkı</th><th scope="col" class="n">H1</th><th scope="col" class="n">H2</th>
					</tr>
				</thead>
				<tbody>
					{#each power.signal as c, i (i)}
						<tr>
							<th scope="row">{pct(c.price, 0)}, {pct(c.rival, 0)}</th><td class="n">{num(c.delta * 100)}</td>
							<td class="n">{num(c.brier_gain, 4)}</td><td class="n">{pct(c.main.support[0])}</td><td class="n">{pct(c.main.support[1])}</td>
						</tr>
					{/each}
				</tbody>
			</table>
		</div>
		<p class="note">
			Etki, gerçek olasılığın sabit orandan kaç puan ayrıldığıdır. İki model eşit başarılıyken yanlışlıkla “desteklendi”
			çıkma oranı en fazla {pct(Math.max(...power.null.flatMap((c) => c.main.support)))}. Bütün satırlar
			<a href="{REPO}/blob/main/results/power.json"><code>results/power.json</code></a> dosyasındadır.
		</p>
	</section>
{/if}

<section>
	<h2>Qwen3-32B: sabit açık model geçmişte ne yapardı?</h2>
	{#if qwen}
		<p>Eski yakın vadeli kontratlar bulunamadığından bu sonuç canlı seriyle karşılaştırılmaz; H1 ve H2’ye girmez.</p>
		<div class="scroll">
			<table>
				<caption>{num(qwen.weeks)} hafta; geçersiz yanıt {num(qwen.invalid_weeks)} hafta, verisi eksik {num(qwen.missing_cells)} hücre. Fark pozitifse Qwen daha iyidir.</caption>
				<thead>
					<tr><th scope="col">Grup ve kıyas</th><th scope="col" class="n">Tahmin</th><th scope="col" class="n">Yön doğru</th><th scope="col" class="n">Qwen Brier</th><th scope="col" class="n">Kıyas Brier</th><th scope="col" class="n">Haftalık fark</th><th scope="col" class="n">p</th></tr>
				</thead>
				<tbody>
					{#each [['Endeks, fiyat modeliyle', qwen.index], ['Emtia, hep %50 ile', qwen.commodity]] as const as [label, g] (label)}
						<tr>
							<th scope="row">{label}</th><td class="n">{num(g.n)}</td><td class="n">{num(g.direction_ok)}</td>
							<td class="n">{g.brier === null ? '—' : num(g.brier, 4)}</td><td class="n">{g.brier_reference === null ? '—' : num(g.brier_reference, 4)}</td>
							<td class="n">{g.difference.mean === null ? '—' : signed(g.difference.mean, 4)}</td><td class="n">{g.difference.p === null ? '—' : pValue(g.difference.p)}</td>
						</tr>
					{/each}
				</tbody>
			</table>
		</div>
	{:else}
		<div class="empty">
			<p><strong>Henüz çalıştırılmadı.</strong></p>
			<p>Haziran 2025 – Aralık 2026 haftaları, ayarları önceden imzalanmış sabit bir açık modele sorulacak.</p>
		</div>
	{/if}
</section>

<style>
	.answer { font-size: 1.15rem; }
	section > h3 { margin-top: 2.25rem; }
	details { margin-top: 1.5rem; }
	details > dl { margin-top: 0.8rem; }
	summary { cursor: pointer; font: 0.9375rem/1.5 var(--sans); }
	tbody th { font-weight: 400; }
	table { max-width: 58rem; }
</style>
