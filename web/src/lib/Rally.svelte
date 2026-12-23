<script lang="ts">
	import Axis from './Axis.svelte';
	import Proof from './Proof.svelte';
	import Status from './Status.svelte';
	import { day, pct, price, signed, signedPct, span, time } from './format.ts';
	import { SETTLEMENTS, direction, official, outcome } from './ledger.ts';
	import type { LedgerEvent, Target } from './types.ts';

	let { target, event, name }: { target: Target; event: LedgerEvent | undefined; name: string } = $props();

	// docs/analysis-plan-santa.md: sonuç bu andan önce yazılmaz.
	const SETTLE_AFTER = '2027-01-07T09:00:00Z';

	const f = $derived(official(target));
	const s = $derived(target.settlement);
	const late = $derived(f.status === 'unproven');
</script>

<article>
	<h3>{name}</h3>
	{#if f.p === undefined}
		<p class="big">{f.status === 'missed' ? 'Kaçırıldı' : 'Henüz yayımlanmadı'}</p>
	{:else}
		<p class="big">{pct(f.p)} <span>{direction(f.p)}</span></p>
		<Axis p={f.p} p0={target.p0} />
	{/if}

	<div class="result">
		<Status value={outcome(target, f)} label={s ? undefined : 'Sonuç bekleniyor'} />
		{#if late}<Status value="unproven" label="Zamanında taahhüt kanıtı yok" />{/if}
	</div>

	<dl class="facts">
		{#if s?.base && s.end}
			<dt>Gerçekleşen</dt>
			<dd>
				{s.y ? 'Yükseldi' : 'Yükselmedi'}, {signedPct(s.end.close / s.base.close - 1, 2)}
				({price(s.base.close)} → {price(s.end.close)})
			</dd>
			<dt>Sanal bahis</dt>
			<dd>{signed(s.bet_pnl ?? 0)} birim</dd>
			<dt>Fiyat kaynağı</dt>
			<dd>{SETTLEMENTS[s.status]}</dd>
		{:else if s}
			<dt>Sonuç</dt>
			<dd>{SETTLEMENTS[s.status]}</dd>
		{/if}
		<dt>Soru</dt>
		<dd>{day(target.end_session)} kapanışı, {day(target.base_session)} kapanışından yüksek mi?</dd>
		<dt>Tahminin son anı</dt>
		<dd>{time(target.deadline)}</dd>
		{#if !s}
			<dt>Sonuç yazımı</dt>
			<dd>{time(SETTLE_AFTER)} sonrası</dd>
		{/if}
		{#if event?.rekor && !late}
			<dt>Kanıt payı</dt>
			<dd>Rekor kaydı son andan {span(event.rekor.at, target.deadline)} önce</dd>
		{/if}
	</dl>
	{#if event}<Proof {event} />{/if}
</article>

<style>
	article { background: var(--sheet); border: 1px solid var(--rule); padding: 1.5rem; }
	article > * + * { margin-top: 1rem; }
	@media (min-width: 40.01rem) { article > :global(.facts) { grid-template-columns: 8rem 1fr; } }
	article > :global(.facts + .facts) { margin-top: 0.35rem; }
	.big { font-size: clamp(2.25rem, 1.8rem + 2vw, 3.25rem); line-height: 1.1; font-weight: 700; letter-spacing: -0.02em; margin-top: 0.4rem; }
	.big span { font-size: 0.45em; font-weight: 400; letter-spacing: 0; }
	.result { display: flex; flex-wrap: wrap; gap: 0.3rem 1.25rem; font-family: var(--sans); }
	@media (max-width: 40rem) { article { padding: 1.1rem; } }
</style>
