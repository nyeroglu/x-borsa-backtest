<script lang="ts">
	import { page } from '$app/state';
	import { resolve } from '$app/paths';
	import Command from '#lib/Command.svelte';
	import Copy from '#lib/Copy.svelte';
	import { REPO, eventUrl, official, outcome, rekorUrl } from '#lib/ledger.ts';
	import { CLONE, DOCKER, TAMPER, VERIFY } from '#lib/rules.ts';
	import type { HypothesisTest } from '#lib/types.ts';

	let { data } = $props();
	const site = $derived(page.data.site);
	const counts = $derived(site.counts);
	const s = $derived(data.stocknet);
	const gain = $derived(s ? s.brier_difference.price_minus_full : null);

	const awaitingResult = $derived(
		Math.max(0, counts.published - counts.invalid - counts.right - counts.wrong)
	);
	const unpublished = $derived(Math.max(0, counts.pending - awaitingResult));

	const fmtInt = (v: number) => Math.round(v).toLocaleString('en-US');
	const fmtNum = (v: number, digits = 2) => {
		const abs = Math.abs(v).toFixed(digits);
		return v < 0 && /[1-9]/.test(abs) ? `−${abs}` : abs;
	};
	const fmtSigned = (v: number, digits = 2) => {
		const t = fmtNum(v, digits);
		return v > 0 && /[1-9]/.test(t) ? `+${t}` : t;
	};
	const fmtPct = (ratio: number, digits = 1) => `${fmtNum(ratio * 100, digits)}%`;
	const fmtSignedPct = (ratio: number, digits = 1) => `${fmtSigned(ratio * 100, digits)}%`;
	const fmtUtc = (iso: string, seconds = false) =>
		`${iso.slice(0, 10)} ${iso.slice(11, seconds ? 19 : 16)} UTC`;
	const fmtP = (p: number) => (p < 0.001 ? '< 0.001' : fmtNum(p, 3));

	const OUTCOME_EN: Record<string, string> = {
		right: 'Direction right',
		wrong: 'Direction wrong',
		missed: 'Missed',
		invalid: 'Void / unresolved',
		pending: 'Awaiting outcome'
	};

	const MODEL_EN: Record<string, string> = {
		llm_deepseek: 'AI: DeepSeek',
		llm_gpt: 'AI: GPT',
		llm_gemini: 'AI: Gemini'
	};

	const tally = $derived<[string, string, (string | null)?][]>([
		['PLANNED', fmtInt(counts.planned)],
		['PUBLISHED', fmtInt(counts.published)],
		['UNPROVEN', fmtInt(counts.unproven)],
		['MISSED', fmtInt(counts.missed)],
		['VOID', fmtInt(counts.invalid)],
		[
			'PENDING',
			fmtInt(counts.pending),
			counts.pending > 0 && awaitingResult > 0
				? `${fmtInt(awaitingResult)} live, ${fmtInt(unpublished)} scheduled`
				: null
		],
		['RIGHT', fmtInt(counts.right)],
		['WRONG', fmtInt(counts.wrong)],
		['CORRECTED', fmtInt(counts.corrected)],
		['BET NET', fmtSigned(counts.bet_net)]
	]);

	function verdictEn(t: HypothesisTest): string {
		if (t.supported) return 'Supported (positive mean Brier gain and Holm-adjusted two-sided p < 0.05).';
		if ((t.mean ?? 0) < 0 && t.p_holm! < 0.05)
			return 'Not supported; the rival performed significantly worse (Holm-adjusted two-sided p < 0.05).';
		if ((t.mean ?? 0) <= 0) return 'Not supported (mean Brier gain is not positive).';
		return 'Not supported (Holm-adjusted two-sided p ≥ 0.05).';
	}
</script>

<svelte:head>
	<title>English Summary | x-borsa-backtest</title>
</svelte:head>

<div lang="en" class="en">
	<h1>Pre-committed market forecasts and cryptographic audit</h1>
	<p class="lede">
		Every forecast is signed before the market outcome occurs, chained by SHA-256 hash to the previous event,
		timestamped by two independent RFC 3161 authorities (DigiCert and freeTSA), and logged to Sigstore Rekor’s
		append-only transparency log. Wrong and missed forecasts remain permanently in the ledger.
	</p>
	<p class="note">
		<strong>Not investment advice.</strong> Points only measure forecast accuracy; no money is involved. The full live dashboard is in Turkish
		(<a href={resolve('/')} hreflang="tr">Türkçe özet</a>).
	</p>

	<section>
		<h2>Live ledger tally</h2>
		<dl class="tally" aria-label="Total ledger count">
			{#each tally as [name, value, detail] (name)}
				<div>
					<dt>{name}</dt>
					<dd>{value}{#if detail}<small>{detail}</small>{/if}</dd>
				</div>
			{/each}
		</dl>
		<p class="note">
			One unit is one forecaster’s prediction for one target: Planned = Missed + Void + Pending + Right + Wrong.
			Published forecasts whose market window has not yet settled remain counted inside Pending.
		</p>
	</section>

	<section>
		<h2>Research design &amp; questions</h2>
		<div class="scroll">
			<table>
				<thead>
					<tr>
						<th scope="col">Question</th>
						<th scope="col">Sample &amp; scope</th>
						<th scope="col">Role in paper</th>
					</tr>
				</thead>
				<tbody>
					<tr>
						<th scope="row">Do X (Twitter) post counts add predictive value over a frozen price-only model?</th>
						<td>52 weeks; S&amp;P 500 &amp; BIST 100</td>
						<td>Primary confirmatory (<strong>H1</strong>)</td>
					</tr>
					<tr>
						<th scope="row">Does the median of three frontier LLMs outperform a simple frozen price model?</th>
						<td>52 weeks; 2 indexes &amp; 15 commodity futures (884 asset-weeks)</td>
						<td>Primary confirmatory (<strong>H2</strong>)</td>
					</tr>
					<tr>
						<th scope="row">How do public market commentators compare with LLMs on matched claims?</th>
						<td>6 pseudonymous commentators, locked within 48h of broadcast</td>
						<td>Descriptive (no p-values or rankings)</td>
					</tr>
					<tr>
						<th scope="row">Will the 2026–2027 Santa Claus rally occur?</th>
						<td>2 pre-committed historical-rate forecasts (S&amp;P 500, BIST 100)</td>
						<td>End-to-end ledger demonstration</td>
					</tr>
					<tr>
						<th scope="row">Did X post text improve daily stock direction forecasts in 2014–2015?</th>
						<td>StockNet benchmark, 87 stocks, 251 trading days</td>
						<td>Supportive retrospective backtest</td>
					</tr>
				</tbody>
			</table>
		</div>
	</section>

	<section>
		<h2>Active showcase: Santa Claus rally 2026</h2>
		<p>
			Will the index close higher across the 7-session window spanning the last 5 sessions of December and first 2
			sessions of January? Probabilities come strictly from historical base rates
			<code>(up + 1) / (years + 2)</code>; no X data, news, or AI was used. Two events do not test model skill—they
			demonstrate end-to-end pre-commitment before settlement.
		</p>
		<div class="pair">
			{#each data.rallies as { target, name, event } (target.id)}
				{const f = $derived(official(target))}
				{const st = $derived(target.settlement)}
				<article class="card">
					<h3>{name}</h3>
					<p class="big">
						{#if f.p === undefined}Missed{:else}{fmtPct(f.p)} <span>{f.p >= 0.5 ? 'Up' : 'Not up'}</span>{/if}
					</p>
					<dl class="facts">
						<dt>Status</dt>
						<dd>
							{#if st?.base && st.end}
								{st.y ? 'Rose' : 'Did not rise'} ({fmtSignedPct(st.end.close / st.base.close - 1, 2)}),
								{OUTCOME_EN[outcome(target, f)]}
							{:else}
								{OUTCOME_EN[outcome(target, f)]}
							{/if}
						</dd>
						<dt>Window</dt>
						<dd>{target.base_session} close → {target.end_session} close</dd>
						<dt>Cutoff</dt>
						<dd>{fmtUtc(target.deadline)}</dd>
						{#if event}
							<dt>Ledger event</dt>
							<dd><a href={eventUrl(event)}>{event.dir}</a></dd>
							<dt>Earliest TSA</dt>
							<dd>{event.stamped ? fmtUtc(event.stamped, true) : 'None'}</dd>
							<dt>Rekor log</dt>
							<dd>
								{#if event.rekor}
									<a href={rekorUrl(event.rekor.uuid)}>{fmtUtc(event.rekor.at, true)}</a>
								{:else}None{/if}
							</dd>
						{/if}
					</dl>
				</article>
			{/each}
		</div>
	</section>

	{#if data.hypotheses}
		{const hyp = $derived(data.hypotheses)}
		<section>
			<h2>2027 weekly series status (H1 &amp; H2)</h2>
			<p>
				Every Sunday before <code>21:00 UTC</code> (27 Dec 2026 – 19 Dec 2027), frozen L2 logistic models
				(<code>price</code>, plus <code>price_x</code> on indexes) and three LLMs (DeepSeek, GPT, Gemini; evaluated via
				their timely median <code>llm_median</code>) forecast whether each asset’s end-of-week close will exceed the
				prior week’s close.
			</p>
			<div class="scroll">
				<table>
					<thead>
						<tr>
							<th scope="col">Hypothesis</th>
							<th scope="col">Weekly metric</th>
							<th scope="col" class="n">Valid weeks</th>
							<th scope="col" class="n">Mean diff</th>
							<th scope="col">Status / verdict</th>
						</tr>
					</thead>
					<tbody>
						<tr>
							<th scope="row">H1 (2 indexes)</th>
							<td><code>Brier(price) − Brier(price_x)</code></td>
							<td class="n">{hyp.h1.weeks} / {hyp.weeks.length}</td>
							<td class="n">{hyp.h1.mean === null ? '—' : fmtSigned(hyp.h1.mean, 4)}</td>
							<td>
								{#if hyp.complete}
									{verdictEn(hyp.h1)} (Holm p = {fmtP(hyp.h1.p_holm!)})
								{:else}
									In progress; p-values are computed only after all 52 weeks settle.
								{/if}
							</td>
						</tr>
						<tr>
							<th scope="row">H2 (17 assets)</th>
							<td><code>Brier(price) − Brier(llm_median)</code></td>
							<td class="n">{hyp.h2.weeks} / {hyp.weeks.length}</td>
							<td class="n">{hyp.h2.mean === null ? '—' : fmtSigned(hyp.h2.mean, 4)}</td>
							<td>
								{#if hyp.complete}
									{verdictEn(hyp.h2)} (Holm p = {fmtP(hyp.h2.p_holm!)})
								{:else}
									In progress; p-values are computed only after all 52 weeks settle.
								{/if}
							</td>
						</tr>
					</tbody>
				</table>
			</div>
			<p class="note">
				Inference uses a Bartlett-kernel HAC(4) t-statistic calibrated against a 100,000-draw simulation null
				distribution (reducing finite-sample over-rejection of asymptotic t-tables from ~7.3–8.0% to 4.7–5.5% in
				simulation at 52 weeks) with two-test Holm adjustment. Pre-registration power simulations (<a href="{REPO}/blob/main/results/power.json"><code>results/power.json</code></a>)
				show that 52 weeks have low statistical power for small effects; an unsupported hypothesis is not proof of zero
				effect. Descriptive individual LLM differences vs. <code>price</code>:
				{#each Object.entries(hyp.models) as [who, val], idx (who)}{idx ? '; ' : ''}{MODEL_EN[who] ?? who}: {val === null ? '—' : fmtSigned(val, 4)}{/each}.
			</p>
		</section>
	{/if}

	{#if s && gain}
		<section>
			<h2>Retrospective benchmark: StockNet (2014–2015)</h2>
			<p>
				On the StockNet dataset ({fmtInt(s.counts.rows.tickers_used)} stocks, {fmtInt(s.counts.test_days)} test days,
				{fmtInt(s.counts.test_rows)} stock-days; not pre-committed), adding X post volume and FinBERT sentiment did not
				improve out-of-sample Brier score: <code>price</code> scored {fmtNum(s.models.price.brier, 5)} vs.
				<code>full</code> {fmtNum(s.models.full.brier, 5)} (HAC({gain.lag}) p = {fmtP(gain.p)}), numerically close to
				predicting a constant 50% ({fmtNum(s.brier_of_constant_half, 5)}) or shuffling sentiment across tickers as a
				placebo ({fmtNum(s.models.placebo.brier, 5)}). Once a 10 bps transaction cost is applied, every hypothetical
				long-short portfolio loses money. Full artifact:
				<a href="{REPO}/blob/main/results/stocknet.json"><code>results/stocknet.json</code></a>.
			</p>
		</section>
	{/if}

	<section>
		<h2>Verify it yourself</h2>
		<p>
			You do not need to trust this website. Anyone with Rust 1.99.1, <code>openssl</code> 3+, and <code>git</code> (or
			Docker) can audit the hash chain, ECDSA P-256 signatures, RFC 3161 certificate chains, Sigstore Rekor inclusion
			proofs, pre-deadline timestamps, Rekor key search for omitted forecasts, and price settlements from primary sources:
		</p>
		<Command code={`${CLONE}\n${VERIFY}`} />
		<h3>With Docker</h3>
		<Command code={DOCKER} />
		<h3>Tamper detection demo</h3>
		<p>Creates temporary copies of the ledger, alters a forecast, deletes an event, and truncates the tail—showing how <code>verify</code> catches each attack:</p>
		<Command code={TAMPER} />
		<h3>Published signing key fingerprints (SHA-256 of SPKI DER)</h3>
		{#each site.key_ids as id (id)}
			<p class="key"><code>{id}</code> <Copy text={id} label="Copy key fingerprint" /></p>
		{/each}
		<dl class="facts">
			<dt>Latest audit</dt>
			<dd>{site.exit_code === 0 ? 'Passed' : 'Partially unauditable'} ({fmtUtc(site.generated_at)})</dd>
			<dt>Chain head (event {site.last.seq})</dt>
			<dd><code>{site.head}</code></dd>
		</dl>
	</section>

	<section>
		<h2>Key limitations &amp; pre-registered plans</h2>
		<ul>
			<li><strong>Cryptographic scope:</strong> Rekor stores hashes rather than plaintext payloads (plaintext becomes public upon GitHub push). Rekor’s search index is not a cryptographic proof of completeness, and a parallel ledger signed with an undisclosed private key cannot be ruled out mathematically—key fingerprints were published prior to the first event to mitigate this risk.</li>
			<li><strong>Frozen baselines &amp; prompt constraints:</strong> Prior to registration on 24 Dec 2026, walk-forward backtests showed neither index nor commodity models beat constant base rates; models were frozen unchanged. In the LLM panel, all 17 assets are queried in a single fixed-order prompt containing reference probability <code>p0</code>, sampling temperature is left at provider defaults, and Gemini uses medium thinking budget while DeepSeek (via OrcaRouter) and GPT use high.</li>
			<li><strong>X count noise:</strong> Keyword queries do not read full context (sarcasm, negation, ambiguous terms, quote posts, and automated bots remain unfiltered), and historical training counts exclude deleted posts whereas live weekly counts include them.</li>
			<li><strong>Single regime &amp; non-tradability:</strong> 52 weeks represent one market regime with cross-correlated assets, and Sunday forecasts are not executable trading returns.</li>
		</ul>
		<p>Pre-registered Turkish protocol documents in the repository:</p>
		<ul>
			<li><a href="{REPO}/blob/main/docs/analysis-plan-santa.md">Santa Claus rally 2026 analysis plan</a></li>
			<li><a href="{REPO}/blob/main/docs/analysis-plan-weekly.md">2027 weekly series primary analysis plan</a></li>
			<li><a href="{REPO}/blob/main/docs/ek-analiz-plani.md">2027 weekly series secondary analysis plan</a></li>
			<li><a href="{REPO}/blob/main/docs/uzman-kodlama-rehberi.md">Expert broadcast coding manual</a></li>
		</ul>
	</section>
</div>

<style>
	.en > * + * { margin-top: 1.25rem; }
	.en > section { margin-top: 3.25rem; }
	section > h3 { margin-top: 1.6rem; }
	.tally {
		display: grid;
		grid-template-columns: repeat(10, 1fr);
		border-block: 1.5px solid var(--rule-strong);
		font-family: var(--sans);
	}
	.tally div {
		padding: 0.7rem 0.6rem 0.6rem;
		border-left: 1px solid var(--rule);
		display: flex;
		flex-direction: column;
		justify-content: space-between;
		gap: 0.3rem;
	}
	.tally div:first-child { border-left: 0; padding-left: 0; }
	.tally dt { font-size: 0.6875rem; font-weight: 600; letter-spacing: 0.01em; color: var(--soft); white-space: nowrap; }
	.tally dd { margin: 0; font-size: 1.45rem; line-height: 1.1; font-weight: 600; font-variant-numeric: tabular-nums; }
	.tally dd small { display: block; margin-top: 0.2rem; font-size: 0.6875rem; line-height: 1.25; font-weight: 400; color: var(--soft); }
	.pair { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 25rem), 1fr)); gap: 1.25rem; margin-top: 1.25rem; }
	.card { background: var(--sheet); border: 1px solid var(--rule); padding: 1.4rem; }
	.card > * + * { margin-top: 0.9rem; }
	.big { font-size: clamp(2rem, 1.6rem + 1.8vw, 2.9rem); line-height: 1.1; font-weight: 700; letter-spacing: -0.02em; }
	.big span { font-size: 0.48em; font-weight: 400; letter-spacing: 0; }
	.key { display: flex; flex-wrap: wrap; align-items: center; gap: 0.5rem; max-width: none; }
	tbody th { font-weight: 400; }
	@media (max-width: 62rem) {
		.tally { grid-template-columns: repeat(5, 1fr); }
		.tally div:nth-child(6) { border-left: 0; padding-left: 0; }
		.tally div:nth-child(n + 6) { border-top: 1px solid var(--rule); }
	}
	@media (max-width: 40rem) {
		.tally { grid-template-columns: 1fr 1fr; column-gap: 1.25rem; grid-auto-flow: column; grid-auto-rows: auto; grid-template-rows: repeat(5, auto); }
		.tally div, .tally div:nth-child(6) { flex-direction: row; align-items: baseline; border-left: 0; padding: 0.45rem 0; border-top: 1px solid var(--rule); }
		.tally div:nth-child(1), .tally div:nth-child(6) { border-top: 0; }
		.tally dd { font-size: 1.15rem; text-align: right; }
		.card { padding: 1.1rem; }
	}
</style>
