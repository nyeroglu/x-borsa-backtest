<script lang="ts">
	import { resolve } from '$app/paths';
	import BrierPairs from '#lib/BrierPairs.svelte';
	import WeeklyChart from '#lib/WeeklyChart.svelte';
	import { num, pct, signed } from '#lib/format.ts';

	let { data } = $props();
	let code = $state('GC');
	const asset = $derived(data.assets.find((a) => a.code === code)!);
	const scored = $derived(data.assets.filter((a) => a.pairs > 0));
	const show = (v: number | null, f: (v: number) => string) => (v === null ? '—' : f(v));
</script>

<svelte:head><title>Emtia | x-borsa-backtest</title></svelte:head>

<h1>15 emtia: fiyat modeli ve AI</h1>
<p class="lede">
	Her hafta aynı soru sorulur: seçilen vadeli kontratın hafta sonu kapanışı, önceki haftanınkinden yüksek
	olacak mı? Basit fiyat modeli ve üç AI modeli aynı anda yanıtlar.
</p>

{#if !data.registered}
	<div class="empty">
		<p><strong>Haftalık seri henüz kaydedilmedi.</strong></p>
		<p>
			Plana göre ilk tahmin 27 Aralık 2026 Pazar günü yapılır ve seri 52 hafta sürer. Aşağıdaki tablo o günden
			sonra dolar.
		</p>
	</div>
{/if}

{#if scored.length}
	<section>
		<h2>Hangi emtiada kim daha az yanıldı?</h2>
		<BrierPairs rows={scored} />
		<p class="note">
			Ortalama Brier skoru; solda olan daha iyidir. Kesik çizgi, her soruya %50 diyen birinin skorudur
			(0,25). AI medyanı en az iki modelin zamanında yanıtını gerektirir. Tek emtia için “başarılı” hükmü
			verilmez; ana test bütün varlıkların haftalık ortalamasıdır.
		</p>
	</section>
{/if}

{#if data.registered}
	<section>
		<h2>Hafta hafta olasılıklar</h2>
		<label>Emtia
			<select bind:value={code}>
				{#each data.assets as a (a.code)}<option value={a.code}>{a.name}</option>{/each}
			</select>
		</label>
		<WeeklyChart weeks={asset.weeks} name={asset.name} />
	</section>
{/if}

<section>
	<h2>Emtia tablosu</h2>
	<div class="scroll" role="region" aria-label="Emtia tablosu, yana kaydırılabilir">
		<table>
			<thead>
				<tr>
					<th scope="col" rowspan="2">Emtia</th>
					<th scope="colgroup" colspan="2" class="group">Son tahmin</th>
					<th scope="col" rowspan="2" class="n">Karşılaştırılan<br />hafta</th>
					<th scope="colgroup" colspan="3" class="group">Ortalama Brier</th>
					<th scope="colgroup" colspan="2" class="group">Yön isabeti</th>
					<th scope="col" rowspan="2" class="n">Kaçırılan /<br />kanıtsız</th>
				</tr>
				<tr>
					<th scope="col" class="n">Fiyat</th><th scope="col" class="n">AI</th>
					<th scope="col" class="n">Fiyat</th><th scope="col" class="n">AI</th><th scope="col" class="n">Fark</th>
					<th scope="col" class="n">Fiyat</th><th scope="col" class="n">AI</th>
				</tr>
			</thead>
			<tbody>
				{#each data.assets as a (a.code)}
					<tr>
						<th scope="row">
							{#if a.weeks.length}<a href="{resolve('/tahminler')}?varlik={a.code}">{a.name}</a>{:else}{a.name}{/if}
							<small>{a.latest?.contract ?? a.code}</small>
						</th>
						<td class="n">{show(a.latest?.price ?? null, pct)}</td>
						<td class="n">{show(a.latest?.ai ?? null, pct)}</td>
						<td class="n">{a.pairs}</td>
						<td class="n">{show(a.price.brier, (v) => num(v, 3))}</td>
						<td class="n">{show(a.ai.brier, (v) => num(v, 3))}</td>
						<td class="n">
							{a.pairs ? signed(a.price.brier! - a.ai.brier!, 3) : '—'}
						</td>
						<td class="n">{show(a.price.hit, pct)}</td>
						<td class="n">{show(a.ai.hit, pct)}</td>
						<td class="n">{a.missed} / {a.unproven}</td>
					</tr>
				{/each}
			</tbody>
		</table>
	</div>
	<p class="note">
		Fark pozitifse AI medyanı daha az yanılmıştır. Kaçırılan ve kanıtsız sayıları, o emtianın bütün
		tahmincilerini kapsar. Ortalamalar sitede, defterdeki olasılık ve sonuçlardan hesaplanır.
	</p>
</section>

<style>
	label { display: grid; gap: 0.25rem; width: max-content; font: 0.875rem/1.4 var(--sans); color: var(--soft); }
	select { color: var(--ink); }
	th small { display: block; font-weight: 400; }
	.group { text-align: right; border-bottom: 1px solid var(--rule); }
	thead tr:last-child th:last-child { padding-right: 0.9rem; }
	td.n, th.n { padding-left: 0.6rem; }
	thead tr:first-child th:first-child, tbody th { position: sticky; left: 0; background: var(--paper); }
</style>
