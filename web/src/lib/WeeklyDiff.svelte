<script lang="ts">
	import { num, signed } from './format.ts';

	let { series, weeks, label }: { series: (number | null)[]; weeks: string[]; label: string } = $props();

	const H = 140;
	const known = $derived(series.filter((v) => v !== null));
	const max = $derived(Math.max(0.01, ...known.map(Math.abs)));
	const y = (v: number) => H / 2 - (v / max) * (H / 2 - 4);
	const step = $derived(100 / weeks.length);
</script>

<div>
	<svg height={H + 24} role="img" aria-label="{label}: {known.length} haftanın haftalık Brier farkı, en büyük mutlak değer {num(max, 3)}">
		<line x1="0" x2="100%" y1={y(max)} y2={y(max)} class="grid" />
		<line x1="0" x2="100%" y1={y(-max)} y2={y(-max)} class="grid" />
		<text x="-8" y={y(max) + 4} text-anchor="end">{signed(max, 3)}</text>
		<text x="-8" y={H / 2 + 4} text-anchor="end">0</text>
		<text x="-8" y={y(-max) + 4} text-anchor="end">{signed(-max, 3)}</text>
		{#each series as v, i (i)}
			{#if v !== null}
				<rect
					x="{i * step + step * 0.15}%"
					width="{step * 0.7}%"
					y={Math.min(y(v), H / 2)}
					height={Math.abs(y(v) - H / 2)}
					class={{ down: v < 0 }}
				/>
			{/if}
			{#if i % 13 === 0}<text x="{i * step}%" y={H + 18}>{weeks[i].slice(5)}</text>{/if}
		{/each}
		<line x1="0" x2="100%" y1={H / 2} y2={H / 2} class="axis" />
	</svg>
</div>

<style>
	div { padding-left: 3.6rem; }
	svg { display: block; width: 100%; overflow: visible; }
	rect { fill: var(--right); }
	.down { fill: var(--wrong); }
</style>
