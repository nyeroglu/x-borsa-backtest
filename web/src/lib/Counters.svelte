<script lang="ts">
	import Status from './Status.svelte';
	import { num, signed } from './format.ts';
	import type { Outcome } from './ledger.ts';
	import type { Counts } from './types.ts';

	let { counts }: { counts: Counts } = $props();

	const awaitingResult = $derived(
		Math.max(0, counts.published - counts.invalid - counts.right - counts.wrong)
	);
	const unpublished = $derived(Math.max(0, counts.pending - awaitingResult));
	const pendingDetail = $derived(
		counts.pending > 0 && awaitingResult > 0
			? `${num(awaitingResult)} yayında, ${num(unpublished)} sırada`
			: null
	);

	// Sıra ve adlar `xborsa verify` çıktısının son satırıyla aynıdır.
	const rows = $derived<[string, string, (Outcome | 'unproven')?, (string | null)?][]>([
		['PLANLANAN', num(counts.planned)],
		['YAYIMLANAN', num(counts.published)],
		['KANITSIZ', num(counts.unproven), 'unproven'],
		['KAÇIRILAN', num(counts.missed), 'missed'],
		['GEÇERSİZ', num(counts.invalid), 'invalid'],
		['BEKLEYEN', num(counts.pending), 'pending', pendingDetail],
		['YÖN DOĞRU', num(counts.right), 'right'],
		['YÖN YANLIŞ', num(counts.wrong), 'wrong'],
		['DÜZELTİLEN', num(counts.corrected)],
		['BAHİS NET', signed(counts.bet_net)]
	]);
</script>

<dl aria-label="Defterin toplam sayımı">
	{#each rows as [name, value, mark, detail] (name)}
		<div>
			<dt>{#if mark}<Status value={mark} bare />{/if}{name}</dt>
			<dd>{value}{#if detail}<small>{detail}</small>{/if}</dd>
		</div>
	{/each}
</dl>

<style>
	dl {
		display: grid;
		grid-template-columns: repeat(10, 1fr);
		border-block: 1.5px solid var(--rule-strong);
		font-family: var(--sans);
	}
	div { padding: 0.7rem 0.6rem 0.6rem; border-left: 1px solid var(--rule); display: flex; flex-direction: column; justify-content: space-between; gap: 0.3rem; }
	div:first-child { border-left: 0; padding-left: 0; }
	dt { font-size: 0.6875rem; font-weight: 600; letter-spacing: 0.01em; color: var(--soft); display: flex; align-items: center; gap: 0.3rem; white-space: nowrap; }
	dt :global(svg) { width: 9px; height: 9px; }
	dd { margin: 0; font-size: 1.5rem; line-height: 1.1; font-weight: 600; font-variant-numeric: tabular-nums; }
	dd small { display: block; margin-top: 0.2rem; font-size: 0.6875rem; line-height: 1.25; font-weight: 400; color: var(--soft); }
	@media (max-width: 62rem) {
		dl { grid-template-columns: repeat(5, 1fr); }
		div:nth-child(6) { border-left: 0; padding-left: 0; }
		div:nth-child(n + 6) { border-top: 1px solid var(--rule); }
	}
	@media (max-width: 40rem) {
		dl { grid-template-columns: 1fr 1fr; column-gap: 1.25rem; grid-auto-flow: column; grid-template-rows: repeat(5, auto); }
		div, div:nth-child(6) { flex-direction: row; align-items: baseline; border-left: 0; padding: 0.45rem 0; border-top: 1px solid var(--rule); }
		div:nth-child(1), div:nth-child(6) { border-top: 0; }
		dd { font-size: 1.15rem; text-align: right; }
	}
</style>
