<script lang="ts">
	import { onMount, tick } from 'svelte';
	import { replaceState } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import Axis from '#lib/Axis.svelte';
	import Counters from '#lib/Counters.svelte';
	import Register from '#lib/Register.svelte';
	import Status from '#lib/Status.svelte';
	import Theme from '#lib/Theme.svelte';
	import { num, pct, price, pValue, signed, signedPct, span, time } from '#lib/format.ts';
	import { SETTLEMENTS, direction, official, outcome } from '#lib/ledger.ts';
	import { CLONE, EXPERT_RULES, LIMITS, TAMPER, VERIFY } from '#lib/rules.ts';

	let { data } = $props();
	const counts = $derived(page.data.site.counts);
	const hyp = $derived(data.hypotheses);
	const tests = $derived(
		hyp
			? [
					{ id: 'H1', text: 'X verisi, yalnız fiyat kullanan modele katkı sağlıyor mu?', t: hyp.h1 },
					{ id: 'H2', text: 'AI medyanı, basit fiyat modelinden iyi mi?', t: hyp.h2 }
				]
			: []
	);

	const TITLES = [
		'Sonuç belli olmadan imzalanan piyasa tahminleri',
		'Sorular',
		'Örnek: Noel Baba rallisi 2026',
		'Tahmin ne zaman kilitlendi?',
		'Ne oldu?',
		'Bütün yanlışlar dahil',
		'Ana testler',
		'Uzmanlar ve AI',
		'Kendiniz denetleyin',
		'Biri defteri değiştirirse?',
		'Neyi kanıtlamaz?'
	];
	let current = $state(0);
	let deck: HTMLElement;

	async function go(to: number) {
		const next = Math.min(TITLES.length - 1, Math.max(0, to));
		if (next === current) return;
		current = next;
		replaceState(`#${next + 1}`, {});
		await tick();
		scrollTo(0, 0);
		deck.querySelector<HTMLElement>('section:not([hidden]) h1')!.focus({ preventScroll: true });
	}

	function fullscreen() {
		if (document.fullscreenElement) document.exitFullscreen();
		else document.documentElement.requestFullscreen();
	}

	function onkeydown(e: KeyboardEvent) {
		if (e.ctrlKey || e.metaKey || e.altKey) return;
		const onControl = (e.target as HTMLElement).closest('button, a, summary');
		if (e.key === ' ' && onControl) return;
		const step: Record<string, () => void> = {
			ArrowRight: () => go(current + 1),
			PageDown: () => go(current + 1),
			' ': () => go(current + (e.shiftKey ? -1 : 1)),
			ArrowLeft: () => go(current - 1),
			PageUp: () => go(current - 1),
			Home: () => go(0),
			End: () => go(TITLES.length - 1),
			f: fullscreen,
			F: fullscreen
		};
		if (!step[e.key]) return;
		e.preventDefault();
		step[e.key]();
	}

	onMount(() => {
		const n = Number(location.hash.slice(1));
		if (n >= 1 && n <= TITLES.length) current = n - 1;
	});
</script>

<svelte:window {onkeydown} />
<svelte:head><title>{current + 1}. {TITLES[current]} | Sunum</title></svelte:head>

{#snippet slide(i: number, body: import('svelte').Snippet)}
	<section hidden={current !== i} aria-label="{i + 1} / {TITLES.length}">
		<h1 tabindex="-1">{TITLES[i]}</h1>
		{@render body()}
	</section>
{/snippet}

<div class="deck" bind:this={deck}>
	{@render slide(0, intro)}
	{@render slide(1, questions)}
	{@render slide(2, rally)}
	{@render slide(3, proof)}
	{@render slide(4, result)}
	{@render slide(5, wrongs)}
	{@render slide(6, main)}
	{@render slide(7, experts)}
	{@render slide(8, verify)}
	{@render slide(9, tamper)}
	{@render slide(10, limits)}
</div>

<div class="controls">
	<button type="button" onclick={() => go(current - 1)} disabled={current === 0}>← Geri</button>
	<span aria-live="polite">{current + 1} / {TITLES.length}</span>
	<button type="button" onclick={() => go(current + 1)} disabled={current === TITLES.length - 1}>İleri →</button>
	<span class="hint">Ok tuşları, boşluk, Home, End. F: tam ekran</span>
	<span class="side"><button type="button" class="full" onclick={fullscreen}>Tam ekran</button><Theme /><a href={resolve('/')}>Çıkış</a></span>
</div>

{#snippet intro()}
	<p>X gönderileri, yapay zekâ modelleri ve uzmanlar piyasayı ne kadar doğru tahmin ediyor?</p>
	<p>Her tahmin sonuçtan önce imzalanır. Yanlışlar silinemez.</p>
{/snippet}

{#snippet questions()}
	<ol>
		<li>X gönderileri, yalnız fiyat kullanan modele ek başarı sağlıyor mu?</li>
		<li>AI modelleri basit fiyat modelinden iyi tahmin ediyor mu?</li>
		<li>Aynı sorularda uzmanlar mı, AI mı daha isabetli?</li>
	</ol>
	<p>52 hafta, 2 endeks, 15 emtia. Kurallar ilk tahminden önce imzalanır.</p>
{/snippet}

{#snippet rally()}
	<div class="pair">
		{#each data.rallies as { target, name } (target.id)}
			{const f = $derived(official(target))}
			<div>
				<h2>{name}</h2>
				{#if f.p === undefined}<p class="big">Kaçırıldı</p>
				{:else}<p class="big">{pct(f.p)}</p><p>{direction(f.p)}</p><Axis p={f.p} p0={target.p0} />{/if}
			</div>
		{/each}
	</div>
	<p>Aralık’ın son 5 ve Ocak’ın ilk 2 seansı. Olasılık yalnız geçmiş yılların sayımıdır.</p>
{/snippet}

{#snippet proof()}
	{#each data.rallies.slice(0, 1) as { target, event } (target.id)}
		<ol class="line">
			<li><strong>İmza ve zaman damgası</strong><span>{event?.stamped ? time(event.stamped, true) : 'Yok'}</span></li>
			<li><strong>Rekor’a yazıldı</strong><span>{event?.rekor ? time(event.rekor.at, true) : 'Yok'}</span></li>
			<li><strong>Son an</strong><span>{time(target.deadline, true)}</span></li>
		</ol>
		{#if event?.rekor && official(target).status === 'published'}
			<p>Kayıt, son andan {span(event.rekor.at, target.deadline)} önce herkese açık günlükteydi.</p>
		{:else if event}
			<p><Status value="unproven" label="Zamanında taahhüt kanıtı yok" /></p>
		{/if}
	{/each}
	<p>Damgayı DigiCert ve freeTSA, günlüğü Sigstore işletir. Üçü de bizden bağımsızdır.</p>
{/snippet}

{#snippet result()}
	<div class="pair">
		{#each data.rallies as { target, name } (target.id)}
			{const f = $derived(official(target))}
			{const s = $derived(target.settlement)}
			<div>
				<h2>{name}</h2>
				{#if s?.base && s.end}
					<p class="big">{signedPct(s.end.close / s.base.close - 1, 2)}</p>
					<p>{price(s.base.close)} → {price(s.end.close)}</p>
					<p><Status value={outcome(target, f)} /></p>
					<p>Sanal bahis: {signed(s.bet_pnl ?? 0)} birim</p>
				{:else}
					<p><Status value={outcome(target, f)} label={s ? SETTLEMENTS[s.status] : 'Sonuç bekleniyor'} /></p>
					{#if !s}<p>Sonuç 7 Ocak 2027 12:00 TSİ’den sonra yazılır.</p>{/if}
				{/if}
			</div>
		{/each}
	</div>
	<p>İki tahmin yöntemin başarısını göstermez. Burada gösterilen, kayıt sisteminin çalıştığıdır.</p>
{/snippet}

{#snippet wrongs()}
	<Counters {counts} />
	{#if data.weekly.length}<Register data={data.weekly} names={data.names} />
	{:else}<p>Haftalık seri 3 Ocak 2027’de başlar. Her yanlış ve her kaçırılan tahmin bu satırda sayılacak.</p>{/if}
{/snippet}

{#snippet main()}
	{#if tests.length}
		<div class="pair">
			{#each tests as { id, text, t } (id)}
				<div>
					<h2>{id}</h2>
					<p>{text}</p>
					{#if hyp?.complete}
						<p class="big">{t.supported ? 'Desteklendi' : 'Desteklenmedi'}</p>
						<p>Ortalama Brier farkı {signed(t.mean ?? 0, 4)}, düzeltilmiş p = {pValue(t.p_holm!)}</p>
					{:else}
						<p class="big">{t.weeks} / {hyp?.weeks.length} hafta</p>
						<p>Hüküm ve p değeri seri bitince hesaplanır.</p>
					{/if}
				</div>
			{/each}
		</div>
	{:else}
		<ul>
			<li>H1: X verisi eklenen model, yalnız fiyat kullanandan daha az mı yanılıyor?</li>
			<li>H2: AI medyanı, fiyat modelinden daha az mı yanılıyor?</li>
		</ul>
		<p>Seri henüz başlamadı. p değeri yalnız 52 hafta tamamlanınca hesaplanır.</p>
	{/if}
{/snippet}

{#snippet experts()}
	{#if data.experts?.n}
		<div class="pair">
			<div><h2>AI medyanı</h2><p class="big">{pct(data.experts.ai_rate!)}</p></div>
			<div><h2>Uzmanlar</h2><p class="big">{pct(data.experts.expert_rate!)}</p></div>
		</div>
		<p>
			Aynı {num(data.experts.n)} soruda yön isabeti; yalnız {num(data.experts.unique_asset_days)} farklı varlık ve
			vade günü. Hep “yükselir” diyen {pct(data.experts.always_up_rate!)} isabet ederdi.
		</p>
	{:else}
		<p>Karşılaştırılabilen sonuç henüz yok. Toplama, etik kurul onayından sonra başlar. Kurallar bellidir:</p>
		<ul>{#each EXPERT_RULES.slice(1, 4) as rule (rule)}<li>{rule}</li>{/each}</ul>
	{/if}
	<p>Sonuç betimseldir: p değeri, sıralama ve “AI yendi” hükmü yoktur.</p>
{/snippet}

{#snippet verify()}
	<p>Bu siteye güvenmek gerekmez. Aynı denetimi herkes kendi bilgisayarında çalıştırabilir:</p>
	<pre>{CLONE}
{VERIFY}</pre>
	<p>Çıkış 0: geçti. 1: hata var. 2: denetlenemedi, geçti sayılmaz.</p>
{/snippet}

{#snippet tamper()}
	<pre>{TAMPER}</pre>
	<p>Defterin bir kopyası üç şekilde bozulur:</p>
	<ol>
		<li>Bir tahminin yönü değiştirilir. İmza geçersiz olur.</li>
		<li>İlk olay silinir. Zincir kopar.</li>
		<li>Sondaki olay silinir. Rekor’da kalan kayıt bunu ele verir.</li>
	</ol>
{/snippet}

{#snippet limits()}
	<ul>{#each [LIMITS[4], LIMITS[2], LIMITS[1]] as l (l)}<li>{l}</li>{/each}</ul>
	<p>Defterde {num(counts.planned)} planlanan tahmin var; {num(counts.wrong)} yanlış ve {num(counts.missed)} kaçırılan görünür durumda.</p>
{/snippet}

<style>
	:global(main.slides) { display: flex; flex-direction: column; }
	.deck { flex: 1; display: grid; align-items: center; width: min(100% - 3rem, 72rem); margin-inline: auto; padding-block: 2rem; }
	section { margin: 0; min-width: 0; }
	section[hidden] { display: none; }
	section > :global(* + *) { margin-top: clamp(1.1rem, 3vh, 2rem); }
	h1 { font-size: clamp(2rem, 1.2rem + 3.4vw, 4rem); max-width: 18ch; }
	h1:focus { outline: none; }
	h2 { font-size: clamp(1.2rem, 1rem + 1vw, 1.8rem); }
	p, li { font-size: clamp(1.1rem, 0.9rem + 0.9vw, 1.65rem); line-height: 1.45; max-width: 46ch; }
	li + li { margin-top: 0.6em; }
	pre { font-size: clamp(0.85rem, 0.6rem + 0.9vw, 1.35rem); padding: 1.25rem; }
	.big { font-size: clamp(2.2rem, 1.2rem + 3.5vw, 4.25rem); font-weight: 700; line-height: 1.1; letter-spacing: -0.02em; }
	.pair { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 20rem), 1fr)); gap: 2rem 4rem; }
	.pair > div > :global(* + *) { margin-top: 0.6rem; }
	.line { list-style: none; padding: 0; max-width: none; display: grid; grid-template-columns: repeat(3, 1fr); border-top: 3px solid var(--stamp); }
	.line li { margin: 0; padding: 1rem 1rem 0 0; position: relative; }
	.line li::before { content: ''; position: absolute; top: -10px; left: 0; width: 3px; height: 17px; background: var(--stamp); }
	.line li:last-child::before { background: var(--ink); }
	.line span { display: block; font: 0.8em/1.4 var(--sans); font-variant-numeric: tabular-nums; }
	.controls { position: sticky; bottom: 0; background: var(--paper); border-top: 1px solid var(--rule); display: flex; flex-wrap: wrap; align-items: center; gap: 0.5rem 1rem; padding: 0.6rem 1.5rem; font: 0.9375rem/1.4 var(--sans); font-variant-numeric: tabular-nums; }
	.hint { color: var(--soft); font-size: 0.875rem; }
	.side { margin-left: auto; display: flex; align-items: center; gap: 1rem; }
	/* Slaytta sayım haritası ekrana sığsın. */
	section :global(figure) { max-width: min(100%, 118vh); }
	@media (max-width: 48rem) {
		.deck { align-items: start; width: calc(100% - 2rem); }
		.hint, .full { display: none; }
		.controls { padding-inline: 1rem; }
		.line { grid-template-columns: 1fr; border-top: 0; border-left: 3px solid var(--stamp); gap: 1rem; }
		.line li { padding: 0 0 0 1rem; }
		.line li::before { top: 0.6em; left: -10px; width: 17px; height: 3px; }
	}
</style>
