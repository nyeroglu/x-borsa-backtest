<script lang="ts">
	

	let { rows }: { rows: { label: string; mean: number; se: number }[] } = $props();

	const ROW = 54;
	const ends = $derived(rows.map((r) => [r.mean - 1.96 * r.se, r.mean + 1.96 * r.se]));
	const max = $derived(Math.max(...ends.flat().map(Math.abs)) * 1.1);
	const x = (v: number) => `${50 + (v / max) * 50}%`;
</script>

<svg height={rows.length * ROW + 24} role="img" aria-label="Brier farkları ve yaklaşık %95 aralıkları. Değerler aşağıdaki tablodadır.">
	<line x1="50%" x2="50%" y1="0" y2={rows.length * ROW} class="axis" />
	{#each rows as r, i (r.label)}
		<text x="0" y={i * ROW + 14} class="name">{r.label}</text>
		<line x1={x(ends[i][0])} x2={x(ends[i][1])} y1={i * ROW + 32} y2={i * ROW + 32} class="range" />
		<circle cx={x(r.mean)} cy={i * ROW + 32} r="5" />
	{/each}
	<text x="0" y={rows.length * ROW + 16}>← ilk model daha iyi</text>
	<text x="50%" y={rows.length * ROW + 16} text-anchor="middle">0</text>
	<text x="100%" y={rows.length * ROW + 16} text-anchor="end">ikinci daha iyi →</text>
</svg>

<style>
	svg { display: block; width: 100%; max-width: 46rem; overflow: visible; }
	.name { fill: var(--ink); font-size: 13px; paint-order: stroke; stroke: var(--paper); stroke-width: 5px; }
	.range { stroke: var(--stamp); stroke-width: 2; }
	circle { fill: var(--stamp); }
</style>
