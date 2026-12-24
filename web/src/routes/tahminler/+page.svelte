<script lang="ts">
	import { onMount } from 'svelte';
	import { replaceState } from '$app/navigation';
	import { page } from '$app/state';
	import Counters from '#lib/Counters.svelte';
	import Register from '#lib/Register.svelte';
	import TargetRow from '#lib/TargetRow.svelte';
	import { num } from '#lib/format.ts';
	import {
		FORECASTERS, OUTCOMES, SERIES, isCorrected, mapCells, official, outcome, weekOf
	} from '#lib/ledger.ts';
	import type { Forecast, Target } from '#lib/types.ts';

	let { data } = $props();

	const EMPTY = { seri: '', varlik: '', tahminci: '', durum: '', hafta: '' };
	const STEP = 50;
	const STATES = { ...OUTCOMES, unproven: 'Kanıtsız', corrected: 'Düzeltildi' };

	let filter = $state({ ...EMPTY });
	let shown = $state(STEP);

	const seriesList = $derived([...new Set(data.targets.map((t) => t.series))]);
	const assets = $derived(Object.keys(data.names).filter((a) => data.targets.some((t) => t.asset === a)));
	const weeks = $derived([...new Set(data.targets.map(weekOf))].filter((w) => w !== null).sort());
	const people = $derived(
		Object.keys(FORECASTERS).filter((w) => data.targets.some((t) => t.forecasts.some((f) => f.who === w)))
	);
	const hasWeekly = $derived(weeks.length > 0);

	function chosen(t: Target): Forecast[] {
		if (filter.tahminci === 'hepsi') return t.forecasts;
		const f = filter.tahminci ? t.forecasts.find((f) => f.who === filter.tahminci) : official(t);
		return f ? [f] : [];
	}

	function inState(t: Target, f: Forecast): boolean {
		if (!filter.durum) return true;
		if (filter.durum === 'corrected') return isCorrected(t, data.events);
		if (filter.durum === 'unproven') return f.status === 'unproven';
		return outcome(t, f) === filter.durum;
	}

	const found = $derived(
		data.targets.filter(
			(t) =>
				(!filter.seri || t.series === filter.seri) &&
				(!filter.varlik || t.asset === filter.varlik) &&
				(!filter.hafta || weekOf(t) === filter.hafta) &&
				chosen(t).some((f) => inState(t, f))
		)
	);
	const active = $derived(Object.values(filter).some(Boolean));

	onMount(() => {
		const params = new URLSearchParams(location.search);
		for (const key of Object.keys(EMPTY) as (keyof typeof EMPTY)[]) filter[key] = params.get(key) ?? '';
	});

	function changed() {
		shown = STEP;
		const params = new URLSearchParams(Object.entries(filter).filter(([, v]) => v));
		replaceState(params.size ? `?${params}` : location.pathname, {});
	}

	function reset() {
		filter = { ...EMPTY };
		changed();
	}
</script>

<svelte:head><title>Tahminler | x-borsa-backtest</title></svelte:head>

<h1>Bütün tahminler</h1>
<p class="lede">Planlanan her hedef buradadır. Yanlış, kaçırılmış, kanıtsız ve geçersiz olanlar da listede kalır.</p>

<Counters counts={page.data.site.counts} />
<p class="note">Bu satır bütün defteri sayar; aşağıdaki süzgeçler onu değiştirmez.</p>

{#if hasWeekly}
	<section>
		<h2>Haftalık seri, bir bakışta</h2>
		<Register data={mapCells(data.targets)} names={data.names} />
		<p class="note">Her kare bir haftanın bir varlığıdır ve resmî tahminin durumunu gösterir. Tekil hedefleri incelemek için aşağıdaki süzgeçleri kullanabilirsiniz.</p>
	</section>
{/if}

<section>
	<h2>Liste</h2>
	<form onsubmit={(e) => e.preventDefault()}>
		<label>Seri
			<select bind:value={filter.seri} onchange={changed}>
				<option value="">Tümü</option>
				{#each seriesList as s (s)}<option value={s}>{SERIES[s] ?? s}</option>{/each}
			</select>
		</label>
		<label>Varlık
			<select bind:value={filter.varlik} onchange={changed}>
				<option value="">Tümü</option>
				{#each assets as a (a)}<option value={a}>{data.names[a]}</option>{/each}
			</select>
		</label>
		<label>Tahminci
			<select bind:value={filter.tahminci} onchange={changed}>
				<option value="">Resmî tahmin</option>
				<option value="hepsi">Herhangi biri</option>
				{#each people as w (w)}<option value={w}>{FORECASTERS[w]}</option>{/each}
			</select>
		</label>
		<label>Durum
			<select bind:value={filter.durum} onchange={changed}>
				<option value="">Tümü</option>
				{#each Object.entries(STATES) as [value, label] (value)}<option {value}>{label}</option>{/each}
			</select>
		</label>
		<label>Hafta
			<select bind:value={filter.hafta} onchange={changed} disabled={!hasWeekly}>
				<option value="">Tümü</option>
				{#each weeks as w (w)}<option value={w}>{w}</option>{/each}
			</select>
		</label>
		{#if active}<button type="button" onclick={reset}>Süzgeçleri temizle</button>{/if}
	</form>
	<p class="note" aria-live="polite">{num(found.length)} hedef bulundu, {num(Math.min(shown, found.length))} tanesi gösteriliyor.</p>

	{#if found.length}
		<table>
			<thead>
				<tr>
					<th scope="col">Hedef</th>
					<th scope="col" class="wide">Bitiş</th>
					<th scope="col">Olasılık</th>
					<th scope="col" class="wide">Gerçekleşen</th>
					<th scope="col">Durum</th>
					<th scope="col" class="n wide">Bahis</th>
				</tr>
			</thead>
			{#each found.slice(0, shown) as target (target.id)}
				{const one = $derived(chosen(target))}
				<TargetRow
					{target}
					shown={one.length === 1 ? one[0] : official(target)}
					name={data.names[target.asset]}
					events={data.events}
				/>
			{/each}
		</table>
		{#if found.length > shown}
			<button type="button" onclick={() => (shown += STEP)}>{Math.min(STEP, found.length - shown)} hedef daha göster</button>
		{/if}
	{:else}
		<p class="empty">Bu süzgeçlere uyan hedef yok.</p>
	{/if}
</section>

<style>
	form { display: flex; flex-wrap: wrap; gap: 0.75rem 1rem; align-items: end; }
	label { display: grid; gap: 0.25rem; font: 0.875rem/1.4 var(--sans); color: var(--soft); }
	select { color: var(--ink); }
	@media (max-width: 40rem) {
		form { display: grid; grid-template-columns: 1fr 1fr; }
		select { width: 100%; min-width: 0; }
		.wide { display: none; }
	}
</style>
