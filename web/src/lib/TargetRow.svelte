<script lang="ts">
	import Axis from './Axis.svelte';
	import Proof from './Proof.svelte';
	import Status from './Status.svelte';
	import { day, num, pct, price, shortDay, signed, signedPct, time } from './format.ts';
	import {
		FORECASTERS, SERIES, SETTLEMENTS, brier, direction, isCorrected, outcome, weekOf
	} from './ledger.ts';
	import type { Forecast, LedgerEvent, Target } from './types.ts';

	let { target, shown, name, events }: { target: Target; shown: Forecast; name: string; events: LedgerEvent[] } =
		$props();

	let open = $state(false);
	const s = $derived(target.settlement);
	const corrected = $derived(isCorrected(target, events));
	const base = $derived(s?.base ?? target.base);
	const change = $derived(
		s?.base && s.end && s.base.close > 0 ? signedPct(s.end.close / s.base.close - 1, 2) : null
	);
	const result = $derived(s ? (s.y === null ? SETTLEMENTS[s.status] : s.y ? 'Yükseldi' : 'Yükselmedi') : null);
	const missedOfficial = $derived(
		target.forecasts.find((f) => f.who === target.official)?.status === 'missed'
	);
	/** Tahminleri veya sonucu taşıyan olaylar, sırayla. */
	const proofs = $derived(
		events.filter((e) => e.seq === s?.seq || target.forecasts.some((f) => f.seq === e.seq))
	);
</script>

<tbody class={{ open }}>
	<tr>
		<th scope="row">
			<button type="button" aria-expanded={open} aria-controls="d-{target.id}" onclick={() => (open = !open)}>
				<span class="caret" aria-hidden="true"></span>
				<span>{name}<small>{weekOf(target) ?? SERIES[target.series] ?? target.series}{target.contract ? `, ${target.contract}` : ''}</small></span>
			</button>
		</th>
		<td class="wide">{shortDay(target.end_session)}</td>
		<td class="p">
			{#if shown.p === undefined}—{:else}{pct(shown.p)}<Axis mini p={shown.p} p0={target.p0} />{/if}
		</td>
		<td class="wide">{result ?? '—'}{#if change}<small>{change}</small>{/if}</td>
		<td>
			<Status value={outcome(target, shown)} />
			{#if shown.status === 'unproven'}<br /><Status value="unproven" />{/if}
			{#if corrected}<small>Düzeltildi</small>{/if}
		</td>
		<td class="n wide">{s?.bet_pnl != null ? signed(s.bet_pnl) : '—'}</td>
	</tr>
	{#if open}
		<tr id="d-{target.id}" class="detail">
			<td colspan="6">
				<div class="scroll">
					<table>
						<caption>Bütün tahminciler. Brier küçükse tahmin daha iyidir.</caption>
						<thead>
							<tr>
								<th scope="col">Tahminci</th><th scope="col" class="n">Olasılık</th><th scope="col">Yön</th>
								<th scope="col">Durum</th><th scope="col" class="n">Brier</th>
							</tr>
						</thead>
						<tbody>
							{#each target.forecasts as f (f.who)}
								<tr>
									<th scope="row">{FORECASTERS[f.who] ?? f.who}{#if f.who === target.official}<small>Resmî tahmin</small>{/if}</th>
									<td class="n">{f.p === undefined ? '—' : pct(f.p)}</td>
									<td>{f.p === undefined ? '—' : direction(f.p)}</td>
									<td>
										<Status value={outcome(target, f)} />
										{#if f.status === 'unproven'}<br /><Status value="unproven" label="Zamanında taahhüt kanıtı yok" />{/if}
									</td>
									<td class="n">{f.p !== undefined && s && s.y !== null ? num(brier(f.p, s.y), 4) : '—'}</td>
								</tr>
							{/each}
						</tbody>
					</table>
				</div>
				<div class="columns">
					<dl class="facts">
						<dt>Kimlik</dt><dd><code>{target.id}</code></dd>
						<dt>Son an</dt><dd>{time(target.deadline)}</dd>
						<dt>Baz kapanışı</dt>
						<dd>{base ? `${price(base.close)} (${day(base.date)})` : `Bekleniyor (${day(target.base_session)})`}</dd>
						<dt>Bitiş kapanışı</dt>
						<dd>
							{#if s?.end}{price(s.end.close)} ({day(s.end.date)}){:else if s}Yok{:else}Bekleniyor ({day(target.end_session)}){/if}
						</dd>
						{#if s}<dt>Sonuç</dt><dd>{result}{change ? `, ${change}` : ''}</dd>
							{#if s.y !== null}<dt>Fiyat kaynağı</dt><dd>{SETTLEMENTS[s.status]}</dd>{/if}
						{/if}
						<dt>Bahis eşiği (p0)</dt><dd>{target.p0 === null ? '—' : pct(target.p0)}</dd>
						<dt>Sanal bahis</dt>
						<dd>
							{#if s && s.bet_pnl === null}Bahis sayılmadı
							{:else if s}{signed(s.bet_pnl!)} birim{missedOfficial ? ' (kaçırma cezası)' : ''}
							{:else}Sonuç bekleniyor{/if}
						</dd>
					</dl>
					{#each proofs as event (event.seq)}
						<div>
							<h3>{event.seq === s?.seq ? 'Sonuç olayı' : event.type === 'missed' ? 'Kaçırma olayı' : 'Tahmin olayı'}</h3>
							<Proof {event} />
						</div>
					{/each}
				</div>
			</td>
		</tr>
	{/if}
</tbody>

<style>
	small { display: block; font-weight: 400; }
	button { display: flex; gap: 0.6rem; align-items: baseline; text-align: left; background: none; border: 0; padding: 0; min-height: 2.75rem; font: inherit; }
	button:hover { text-decoration: underline; }
	.caret { flex: none; width: 0.45rem; height: 0.45rem; border: solid var(--soft); border-width: 0 2px 2px 0; transform: translateY(-2px) rotate(-45deg); }
	.open .caret { transform: translateY(-3px) rotate(45deg); }
	.p { width: 11rem; }
	.open > tr > * { background: var(--sheet); }
	.open > tr:first-child > * { border-bottom-color: transparent; }
	.detail > td { padding: 0.25rem 1rem 1.5rem 1.05rem; }
	.columns { display: flex; flex-wrap: wrap; gap: 1.5rem 3rem; margin-top: 1.25rem; }
	h3 { font: 600 0.9375rem/1.4 var(--sans); margin-bottom: 0.4rem; }
	@media (max-width: 40rem) {
		.wide { display: none; }
		.p { width: 5rem; }
		.p :global(.mini) { min-width: 3.5rem; }
		.detail > td { padding-inline: 0.5rem; }
	}
</style>
