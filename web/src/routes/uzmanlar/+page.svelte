<script lang="ts">
	import { num, pct, signed } from '#lib/format.ts';
	import { EXPERT_RULES } from '#lib/rules.ts';
	import type { HitTable } from '#lib/types.ts';

	let { data } = $props();
	const counts = $derived(data.experts?.counts);
	const results = $derived(data.experts?.results);

	const aliases: Record<string, string> = {
		U1: 'Atlas', U2: 'Bulut', U3: 'Çınar', U4: 'Deniz', U5: 'Kuzey', U6: 'Yıldız'
	};
	const alias = (code: string) => Object.hasOwn(aliases, code) ? aliases[code] : 'Anonim uzman';

	const MONTHS = ['Oca', 'Şub', 'Mar', 'Nis', 'May', 'Haz', 'Tem', 'Ağu', 'Eyl', 'Eki', 'Kas', 'Ara'];
	const month = (m: string) => `${MONTHS[Number(m.slice(5)) - 1]} ${m.slice(0, 4)}`;

	const REASONS: Record<string, string> = {
		not_expert: 'kişinin kendi sözü değil',
		quoted: 'başkasını aktarıyor',
		conditional: 'koşullu',
		unknown_asset: 'listede olmayan varlık',
		no_maturity: 'vadesiz',
		not_matured: 'vadesi dolmadı',
		no_direction: 'yön yok',
		maturity_before_base: 'vade başlangıç fiyatından önce',
		target_passed: 'hedef zaten aşılmıştı',
		duplicate: 'yinelenen iddia',
		price_missing: 'fiyat bulunamadı',
		rejected: 'insan doğrulamasında elendi',
		not_coded: 'henüz kodlanmadı'
	};
	const rate = (r: number | null) => (r === null ? '—' : pct(r));
	const points = (d: number | null) => (d === null ? '—' : `${signed(d * 100, 1)} puan`);
	const hit = (t: HitTable) => (t.scored ? `${t.status ?? pct(t.rate!)} (${num(t.scored)})` : '—');
</script>

<svelte:head><title>Uzmanlar | x-borsa-backtest</title></svelte:head>

<h1>Uzmanlar ve AI</h1>
<p class="lede">
	Aynı varlık, aynı vade ve aynı başlangıç fiyatıyla sorulduğunda uzmanlar mı, AI modelleri mi yönü daha sık
	doğru bildi?
</p>

{#snippet rates(name: string, values: (string | number)[])}
	<tr><th scope="row">{name}</th>{#each values as v, i (i)}<td class="n">{v}</td>{/each}</tr>
{/snippet}

{#if counts}
	<section>
		<h2>Toplanan veri</h2>
		<dl class="facts">
			<dt>Taranan hafta</dt><dd>{num(counts.weeks_sampled)}</dd>
			<dt>Kilitlenen yayın</dt><dd>{num(counts.videos_locked)}</dd>
			<dt>İnsanın doğruladığı yayın</dt><dd>{num(counts.videos_coded)}</dd>
			<dt>İkinci kodlayıcının yayını</dt><dd>{num(counts.videos_second_coded)}</dd>
			<dt>Kilitlenen iddia adayı</dt><dd>{num(counts.claims_locked)}</dd>
			<dt>Sonucu yazılan</dt><dd>{num(counts.claims_settled)}</dd>
			<dt>Bekleyen</dt><dd>{num(counts.claims_pending)}</dd>
		</dl>
		{#if !results}<p>Henüz sonuçlanan iddia yok; isabet oranı bu yüzden verilmiyor.</p>{/if}
	</section>
{/if}

{#if results}
	{const c = $derived(results.comparison)}
	{const l = $derived(results.locked_comparison)}
	{const a = $derived(results.agreement)}
	<section>
		<h2>Aynı sorularda isabet</h2>
		<div class="scroll">
			<table>
				<thead>
					<tr><th></th><th scope="col" class="n">İnsanın doğruladığı iddialar</th><th scope="col" class="n">Kilitlenen bütün adaylar</th></tr>
				</thead>
				<tbody>
					{@render rates('Karşılaştırılan soru', [num(c.n), num(l.n)])}
					{@render rates('AI medyanının isabeti', [rate(c.ai_rate), rate(l.ai_rate)])}
					{@render rates('Uzmanların isabeti', [rate(c.expert_rate), rate(l.expert_rate)])}
					{@render rates('Hep “yükselir” diyenin isabeti', [rate(c.always_up_rate), rate(l.always_up_rate)])}
					{@render rates('Fark (AI − uzman)', [points(c.difference), points(l.difference)])}
					{@render rates('Fark, kişilere eşit ağırlıkla', [points(c.equal_weight_difference), points(l.equal_weight_difference)])}
					{@render rates('Yalnız AI doğru', [num(c.ai_only_right), num(l.ai_only_right)])}
					{@render rates('Yalnız uzman doğru', [num(c.expert_only_right), num(l.expert_only_right)])}
					{@render rates('Farklı varlık ve vade günü', [num(c.unique_asset_days), num(l.unique_asset_days)])}
				</tbody>
			</table>
		</div>
		<p class="note">
			İkinci sütun, insan elemesinden önceki adayları da sayar; kodlayıcının seçiminin sonucu ne kadar değiştirdiğini
			gösterir. Bağımsız gözlem sayısı soru sayısına değil, farklı varlık ve vade günü sayısına yakındır.
		</p>
	</section>

	<section>
		<h2>Kişi kişi</h2>
		<div class="scroll">
			<table>
				<thead>
					<tr>
						<th scope="col">Uzman</th><th scope="col" class="n">Puanlanan</th><th scope="col" class="n">Puanlanmayan</th>
						<th scope="col" class="n">İsabet</th><th scope="col" class="n">Ortak soru</th>
						<th scope="col" class="n">Ortak soruda uzman</th><th scope="col" class="n">Ortak soruda AI</th>
						<th scope="col" class="n">Vade ayı</th><th scope="col" class="n">Çelişki</th>
					</tr>
				</thead>
				<tbody>
					{#each results.experts as e (e.code)}
						{@render rates(alias(e.code), [
							num(e.scored), num(e.unscored), e.status ?? rate(e.rate), num(e.compared), rate(e.compared_rate),
							rate(e.ai_rate), num(e.maturity_months), `${num(e.consistency.contradictions)} / ${num(e.consistency.pairs)}`
						])}
					{/each}
				</tbody>
			</table>
		</div>
		<p class="note">
			Uzmanlar takma adlarıyla gösterilir, başarıya göre sıralanmaz. {data.experts!.rules.min_scored} iddiadan az puanlananda oran
			verilmez. Çelişki: 30 gün içinde aynı varlık ve yakın vadede gerekçesiz ters görüş / karşılaştırılabilen çift.
		</p>
	</section>

	<section>
		<h2>Neden puanlanmadı?</h2>
		<ul>
			{#each results.experts as e (e.code)}
				<li>
					<strong>{alias(e.code)}:</strong>
					{Object.entries(e.unscored_reasons).sort((x, y) => y[1] - x[1])
						.map(([k, n]) => `${REASONS[k] ?? k} ${num(n)}`).join(', ') || 'puanlanmayan iddia yok'}
				</li>
			{/each}
		</ul>
	</section>

	<section>
		<h2>Karşılaştırmaya girmeyen iddialar</h2>
		<div class="scroll">
			<table>
				<thead>
					<tr><th scope="col">Uzman</th><th scope="col" class="n">Vade içinde seviye</th><th scope="col" class="n">Geç kodlanan veya değişen</th><th scope="col" class="n">2026 geçmişi</th></tr>
				</thead>
				<tbody>
					{#each results.experts as e (e.code)}{@render rates(alias(e.code), [hit(e.within), hit(e.separate), hit(e.history)])}{/each}
				</tbody>
			</table>
		</div>
		<p class="note">İsabet oranı; parantezde puanlanan iddia sayısı.</p>
	</section>

	{#if c.by_month.length}
		<section>
			<h2>Vade ayına göre</h2>
			<div class="scroll">
				<table>
					<thead>
						<tr><th scope="col">Vade ayı</th><th scope="col" class="n">Soru</th><th scope="col" class="n">AI</th><th scope="col" class="n">Uzman</th><th scope="col" class="n">Fark</th></tr>
					</thead>
					<tbody>
						{#each c.by_month as m (m.month)}
							{@render rates(month(m.month), [num(m.n), rate(m.ai_rate), rate(m.expert_rate), points(m.difference)])}
						{/each}
					</tbody>
				</table>
			</div>
		</section>
	{/if}

	<section>
		<h2>İki kodlayıcı ne kadar uyuştu?</h2>
		{#if a.videos}
			<dl class="facts">
				<dt>Ortak kodlanan yayın</dt><dd>{num(a.videos)}; ikisinin de boş bulduğu {num(a.both_empty)}</dd>
				<dt>Bulunan iddia</dt><dd>birinci {num(a.detection.first)}, ikinci {num(a.detection.second)}, eşleşen {num(a.detection.matched)}</dd>
				<dt>Bulma uyumu (F1)</dt><dd>{a.detection.f1 === null ? '—' : num(a.detection.f1, 2)}</dd>
				<dt>Aynı sınıf</dt><dd>{rate(a.classification.same_rate)}</dd>
				<dt>Cohen kappa</dt><dd>{a.classification.kappa === null ? '—' : num(a.classification.kappa, 2)}</dd>
				<dt>Aynı vade</dt><dd>{rate(a.classification.same_maturity_rate)}</dd>
			</dl>
		{:else}<p>İkinci kodlama henüz yok.</p>{/if}
	</section>
{/if}

{#if !counts}<div class="empty">
	<p><strong>Henüz veri toplanmadı.</strong></p>
</div>{/if}

<section>
	<h2>Karşılaştırma nasıl yapılır?</h2>
	<ul>{#each EXPERT_RULES as rule (rule)}<li>{rule}</li>{/each}</ul>
</section>

<section>
	<h2>Neden p değeri yok?</h2>
	<p>
		İddiaların çoğu aynı birkaç vade gününe ve aynı fiyat hareketine bağlanır. Yüzlerce iddia bile az sayıda
		bağımsız gözlem demektir. Bu yüzden isabet oranları ve farklar verilir; “AI uzmanı yendi” gibi bir hüküm
		verilmez ve kişiler sıralanmaz.
	</p>
	<p>Uzman haberleri bilir, AI yalnız fiyatları görür. Bu, eşit bilgiyle yapılan bir yarış değildir.</p>
</section>

<section>
	<h2>Gizlilik</h2>
	<p>
		Her uzman için sabit bir takma ad kullanılır. Gerçek ad, yayın bağlantısı ve alıntı ne sitede ne açık
		defterde yer alır. Yalnız herkese açık yayınlar kullanılır. İddiaları çıkarmak için yayın bağlantısı ve kişinin adı
		Google Gemini’ye gönderilir.
	</p>
</section>
