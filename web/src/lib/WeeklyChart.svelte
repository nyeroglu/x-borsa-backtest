<script lang="ts">
	import { pct } from './format.ts';

	interface Week {
		week: string;
		price: number | null;
		ai: number | null;
		y: 0 | 1 | null;
	}
	let { weeks, name }: { weeks: Week[]; name: string } = $props();

	const H = 220;
	const x = (i: number) => `${((i + 0.5) / weeks.length) * 100}%`;
	const y = (p: number) => H - p * H;
	const segments = (who: 'price' | 'ai') =>
		weeks.flatMap((w, i) => {
			const next = weeks[i + 1]?.[who];
			return w[who] === null || next == null ? [] : [[i, w[who]!, next] as const];
		});
</script>

<p class="key">
	<span><i class="price"></i>Fiyat modeli</span>
	<span><i class="ai"></i>AI medyanı</span>
	<span>▲ yükseldi, ▽ yükselmedi</span>
</p>
<div>
	<svg height={H + 52} role="img" aria-label="{name}: haftalık yükseliş olasılıkları, fiyat modeli ve AI medyanı, altta gerçekleşen yön">
		{#each [0, 0.25, 0.5, 0.75, 1] as t (t)}
			<line x1="0" x2="100%" y1={y(t)} y2={y(t)} class={t === 0.5 ? 'axis' : 'grid'} />
			<text x="-8" y={y(t) + 4} text-anchor="end">{pct(t, 0)}</text>
		{/each}
		{#each ['price', 'ai'] as const as who (who)}
			{#each segments(who) as [i, a, b] (i)}
				<line x1={x(i)} x2={x(i + 1)} y1={y(a)} y2={y(b)} class={who} />
			{/each}
			{#each weeks as w, i (w.week)}
				{#if w[who] !== null}<circle cx={x(i)} cy={y(w[who]!)} r="2.4" class={who} />{/if}
			{/each}
		{/each}
		{#each weeks as w, i (w.week)}
			{#if w.y !== null}
				<svg x={x(i)} y={H + 14} overflow="visible">
					<path d={w.y ? 'M0-4L4 4H-4z' : 'M0 4L4-4H-4z'} class={w.y ? 'up' : 'flat'} />
				</svg>
			{/if}
			{#if i % 13 === 0}<text x={x(i)} y={H + 40}>{w.week.slice(5)}</text>{/if}
		{/each}
	</svg>
</div>

<style>
	div { padding-left: 3rem; }
	svg { display: block; width: 100%; overflow: visible; }
	line.price { stroke: var(--ink); stroke-width: 1.5; stroke-dasharray: 4 3; }
	line.ai { stroke: var(--stamp); stroke-width: 2; }
	circle.price { fill: var(--ink); }
	circle.ai { fill: var(--stamp); }
	.up { fill: var(--ink); }
	.flat { fill: none; stroke: var(--soft); stroke-width: 1.2; }
	.key { display: flex; flex-wrap: wrap; gap: 0.3rem 1.5rem; font: 0.875rem/1.4 var(--sans); }
	.key span { display: inline-flex; align-items: center; gap: 0.5rem; }
	i { width: 20px; border-top: 2px solid var(--stamp); }
	i.price { border-top: 2px dashed var(--ink); }
</style>
