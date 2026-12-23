<script lang="ts">
	import { num } from './format.ts';

	interface Row {
		code: string;
		name: string;
		price: { brier: number | null };
		ai: { brier: number | null };
	}
	let { rows }: { rows: Row[] } = $props();

	const ROW = 30;
	const TOP = 26;
	const values = $derived([0.25, ...rows.flatMap((r) => [r.price.brier!, r.ai.brier!])]);
	const lo = $derived(Math.floor(Math.min(...values) * 50 - 0.2) / 50);
	const hi = $derived(Math.ceil(Math.max(...values) * 50 + 0.2) / 50);
	const x = (v: number) => `${((v - lo) / (hi - lo)) * 100}%`;
	const y = (i: number) => TOP + i * ROW + ROW / 2;
	const ticks = $derived(
		Array.from({ length: Math.round((hi - lo) / 0.02) + 1 }, (_, i) => lo + i * 0.02)
	);
	const every = $derived(Math.ceil(ticks.length / 5));
</script>

<p class="key">
	<span><i class="price"></i>Fiyat modeli</span><span><i class="ai"></i>AI medyanı</span>
</p>
<div>
	<svg
		height={TOP + rows.length * ROW + 24}
		role="img"
		aria-label="Emtia başına ortalama Brier skoru, fiyat modeli ve AI medyanı. Değerler aşağıdaki tablodadır."
	>
		{#each ticks as t, i (t)}
			{#if i % every === 0}
				<line x1={x(t)} x2={x(t)} y1={TOP} y2={TOP + rows.length * ROW} class="grid" />
				<text x={x(t)} y={TOP + rows.length * ROW + 18} text-anchor="middle">{num(t, 2)}</text>
			{/if}
		{/each}
		<line x1={x(0.25)} x2={x(0.25)} y1={TOP - 6} y2={TOP + rows.length * ROW} class="coin" />
		<text x={x(0.25)} y={TOP - 12} text-anchor="middle">hep %50</text>
		{#each rows as r, i (r.code)}
			<text x="-10" y={y(i) + 4} text-anchor="end" class="name">{r.name}</text>
			<line x1={x(r.price.brier!)} x2={x(r.ai.brier!)} y1={y(i)} y2={y(i)} class="link" />
			<circle cx={x(r.price.brier!)} cy={y(i)} r="5" class="price" />
			<svg x={x(r.ai.brier!)} y={y(i)} overflow="visible"><path d="M0-6.5L6.5 0 0 6.5-6.5 0z" class="ai" /></svg>
		{/each}
	</svg>
</div>

<style>
	div { padding: 0 1.25rem 0 7.5rem; }
	svg { display: block; width: 100%; overflow: visible; }
	.name { fill: var(--ink); font-size: 13px; }
	.coin { stroke: var(--soft); stroke-dasharray: 4 3; }
	.link { stroke: var(--soft); stroke-width: 1.5; }
	circle.price { fill: var(--paper); stroke: var(--ink); stroke-width: 2; }
	path.ai { fill: var(--stamp); }
	.key { display: flex; gap: 1.5rem; font: 0.875rem/1.4 var(--sans); }
	.key span { display: inline-flex; align-items: center; gap: 0.5rem; }
	i { width: 10px; height: 10px; }
	i.price { border: 2px solid var(--ink); border-radius: 50%; }
	i.ai { background: var(--stamp); transform: rotate(45deg); }
</style>
