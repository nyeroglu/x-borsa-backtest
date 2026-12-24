<script lang="ts">
	import { FORECASTERS } from './ledger.ts';
	import { num, pct, pValue, signed } from './format.ts';
	import type { Hypotheses, HypothesisTest } from './types.ts';
	import WeeklyDiff from './WeeklyDiff.svelte';

	let { data }: { data: Hypotheses } = $props();

	const tests = $derived([
		{
			id: 'H1',
			test: data.h1,
			question: 'X gönderileri, yalnız fiyat kullanan modele ek tahmin başarısı sağlıyor mu?',
			formula: 'Brier(fiyat) − Brier(fiyat + X), iki endeksin haftalık ortalaması'
		},
		{
			id: 'H2',
			test: data.h2,
			question: 'AI modelleri basit fiyat modelinden iyi tahmin ediyor mu?',
			formula: 'Brier(fiyat) − Brier(AI medyanı), 17 varlığın haftalık ortalaması'
		}
	]);
	const diff = (v: number | null | undefined) => (v === null || v === undefined ? '—' : signed(v, 4));
	const lag = (list: [number, number][] | undefined, n: number) =>
		pValue(list!.find(([l]) => l === n)![1]);

	function verdict(t: HypothesisTest): string {
		if (t.supported) return 'Desteklendi: ortalama fark pozitif ve düzeltilmiş p değeri 0,05’in altında.';
		if (t.mean! < 0 && t.p_holm! < 0.05)
			return 'Desteklenmedi: ikinci model anlamlı biçimde daha kötü (düzeltilmiş p < 0,05).';
		if (t.mean! <= 0) return 'Desteklenmedi: ortalama fark pozitif değil.';
		return 'Desteklenmedi: düzeltilmiş p değeri 0,05’in altında değil.';
	}
</script>

{#each tests as { id, test, question, formula } (id)}
	<article>
		<h3>{id}. {question}</h3>
		{#if data.complete}
			<p><strong>{verdict(test)}</strong></p>
		{:else}
			<p>Seri sürüyor. p değeri ve hüküm, bütün hedefler sonuçlanana kadar hesaplanmaz.</p>
		{/if}
		<WeeklyDiff series={test.series} weeks={data.weeks} label={id} />
		<p class="note">{formula}. Çubuk yukarıdaysa ikinci model o hafta daha iyidir. Boş yer: karşılaştırılacak çift yok.</p>
		<dl class="facts">
			<dt>Ortalama fark</dt>
			<dd>{diff(test.mean)}</dd>
			<dt>Geçerli hafta</dt>
			<dd>{test.weeks} / {data.weeks.length}</dd>
			<dt>Karşılaştırılabilen hedef</dt>
			<dd>{pct(test.coverage)}</dd>
			{#if data.complete}
				<dt>p (Holm düzeltmeli)</dt>
				<dd>{pValue(test.p_holm!)}</dd>
				<dt>p (düzeltmesiz)</dt>
				<dd>{pValue(test.p!)}</dd>
			{/if}
		</dl>
		<details>
			<summary>Duyarlılık sonuçları</summary>
			<dl class="facts">
				<dt>Rekor kanıtı geciken tahminler de girerse</dt>
				<dd>{diff(test.with_late)}</dd>
				<dt>Eksik tahmin yerine eşik (p0) konursa</dt>
				<dd>{diff(test.fill_p0)}</dd>
				{#if data.complete}
					<dt>Eksikler için en kötü ve en iyi sınır</dt>
					<dd>{diff(test.bounds![0])} ile {diff(test.bounds![1])}</dd>
					<dt>p, gecikme 2 ve 8</dt>
					<dd>{lag(test.p_lags, 2)} ve {lag(test.p_lags, 8)}</dd>
					<dt>t tablosuyla HAC(4) p (Holm)</dt>
					<dd>{pValue(test.hac_holm!)}</dd>
					<dt>Blok bootstrap p (Holm)</dt>
					<dd>{pValue(test.bootstrap_holm!)}</dd>
				{/if}
			</dl>
		</details>
	</article>
{/each}

<div class="scroll">
	<table>
		<caption>
			Her AI modelinin fiyat modeline göre ortalama Brier farkı. Betimseldir; tek model için p değeri
			hesaplanmaz ve hüküm verilmez.
		</caption>
		<thead><tr><th scope="col">Model</th><th scope="col" class="n">Ortalama fark</th></tr></thead>
		<tbody>
			{#each Object.entries(data.models) as [who, value] (who)}
				<tr><th scope="row">{FORECASTERS[who]}</th><td class="n">{value === null ? '—' : signed(value, 4)}</td></tr>
			{/each}
		</tbody>
	</table>
</div>

<style>
	article { padding-top: 1.25rem; border-top: 1px solid var(--rule); }
	article > * + * { margin-top: 0.8rem; }
	details > dl { margin-top: 0.8rem; }
	summary { cursor: pointer; font: 0.9375rem/1.5 var(--sans); }
	table { max-width: 32rem; }
</style>
