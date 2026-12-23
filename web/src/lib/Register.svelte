<script lang="ts">
	import { OUTCOMES, type MapCell, type Outcome } from './ledger.ts';
	import Status from './Status.svelte';

	/** Hafta × varlık çizelgesi; her kare resmî tahminin durumudur. */
	let { data, names }: { data: MapCell[]; names: Record<string, string> } = $props();

	const weeks = $derived([...new Set(data.map((c) => c.week))].sort());
	const assets = $derived(Object.keys(names).filter((a) => data.some((c) => c.asset === a)));
	const cells = $derived(
		data.map((c) => ({
			id: c.week + c.asset,
			w: weeks.indexOf(c.week) + 2,
			a: assets.indexOf(c.asset) + 2,
			o: c.outcome,
			title: `${names[c.asset]}, ${c.week}: ${OUTCOMES[c.outcome]}`
		}))
	);
	const kinds: Outcome[] = ['right', 'wrong', 'missed', 'invalid', 'pending'];
	const tally = $derived(kinds.map((k) => [k, cells.filter((c) => c.o === k).length] as const));
</script>

<figure>
	<div
		class="map"
		role="img"
		aria-label="Haftalık resmî tahminler: {tally.map(([k, n]) => `${OUTCOMES[k]} ${n}`).join(', ')}"
	>
		{#each assets as a, i (a)}
			<b class="asset" style:--a={i + 2}>{a === 'SP500' ? 'S&P' : a === 'BIST100' ? 'BIST' : a}</b>
		{/each}
		{#each weeks as w, i (w)}
			{#if i % 4 === 0}<b class="week" style:--w={i + 2}>{w.slice(5)}</b>{/if}
		{/each}
		{#each cells as c (c.id)}
			<i class={c.o} style:--w={c.w} style:--a={c.a} title={c.title}></i>
		{/each}
	</div>
	<figcaption>
		{#each tally as [k, n] (k)}<Status value={k} label="{OUTCOMES[k]} {n}" />{/each}
	</figcaption>
</figure>

<style>
	.map { display: grid; grid-template-columns: 2.4rem repeat(52, minmax(0, 1fr)); gap: 2px; font-family: var(--sans); }
	b { font-weight: 400; font-size: 0.6875rem; line-height: 1; color: var(--soft); white-space: nowrap; }
	.asset { grid-column: 1; grid-row: var(--a); align-self: center; }
	.week { grid-row: 1; grid-column: var(--w) / span 4; padding-bottom: 4px; }
	i { grid-column: var(--w); grid-row: var(--a); aspect-ratio: 1; border: 1px solid transparent; }
	.right { background: var(--right); }
	.wrong { background: linear-gradient(135deg, var(--wrong) 43%, var(--paper) 43% 57%, var(--wrong) 57%); }
	.missed { background: linear-gradient(transparent 38%, var(--missed) 38% 62%, transparent 62%); }
	.invalid { border-color: var(--invalid); background: color-mix(in srgb, var(--invalid) 30%, transparent); }
	.pending { border-color: var(--rule); }
	figcaption { display: flex; flex-wrap: wrap; gap: 0.35rem 1.25rem; margin-top: 0.9rem; font: 0.875rem/1.4 var(--sans); }
	/* Telefonda haftalar aşağı, varlıklar sağa gider. */
	@media (max-width: 40rem) {
		.map { grid-template-columns: 2rem repeat(17, minmax(0, 1fr)); }
		.asset { grid-row: 1; grid-column: var(--a); writing-mode: vertical-rl; transform: rotate(180deg); align-self: end; justify-self: center; }
		.week { grid-column: 1; grid-row: var(--w); padding: 0; align-self: center; }
		i { grid-column: var(--a); grid-row: var(--w); aspect-ratio: 1.5; }
	}
</style>
