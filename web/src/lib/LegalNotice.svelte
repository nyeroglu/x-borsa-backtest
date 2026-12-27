<script lang="ts">
	// Metin değişince bu tarih de değişir; ziyaretçiden yeniden onay istenir.
	const VERSION = '2026-12-24';

	let dialog: HTMLDialogElement;
	let accepted = false;

	export function show() {
		accepted = false;
		dialog.showModal();
	}

	function accept() {
		accepted = true;
		localStorage.setItem('yasal-uyari', VERSION);
	}

	// Escape ikinci basışta `cancel` engelini aşabilir; onaysız kapanan uyarı yeniden açılır.
	function reopen() {
		if (!accepted) dialog.showModal();
	}
</script>

<!-- İlk açılışı app.html yapar; böylece uyarı uygulama yüklenmeden görünür. -->
<dialog
	bind:this={dialog}
	id="yasal-uyari"
	data-version={VERSION}
	aria-labelledby="yasal-baslik"
	oncancel={(event) => event.preventDefault()}
	onclose={reopen}
>
	<h2 id="yasal-baslik">Yasal uyarı <span lang="en">/ Legal notice</span></h2>
	<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
	<div class="text" role="region" aria-labelledby="yasal-baslik" tabindex="0">
		<section>
			<h3>Türkçe</h3>
			<p class="lead">Bu bir araştırma ve deneme projesidir.</p>
			<ul>
				<li><strong>Yatırım tavsiyesi değildir.</strong> Buradaki bilgi, tahmin ve yorumlar yatırım danışmanlığı kapsamında değildir; alım, satım veya elde tutma önerisi sayılmaz.</li>
				<li>Yatırım danışmanlığı, yetkili kuruluşlarca kişinin risk ve getiri tercihlerine göre sunulur. Buradaki içerik mali durumunuza uygun olmayabilir. Yalnız bu içeriğe dayanarak yatırım kararı vermeyin.</li>
				<li>Puanlar yalnız tahminin isabetini ölçer; para yatırılmaz, ödül verilmez. Geçmiş veya geriye dönük sonuçlar gelecekteki sonuçların göstergesi değildir. Yatırım, paranızın tamamını kaybetmenize yol açabilir.</li>
				<li>Tahminlerin bir bölümünü yapay zekâ modelleri üretir. Tahminler ve veriler hatalı, eksik veya gecikmiş olabilir; doğruluk garantisi verilmez.</li>
				<li>Site sahibi, burada adı geçen varlıklarda kendi hesabına işlem yapabilir.</li>
				<li>Site; adı geçen borsalar, şirketler, kişiler, X veya yapay zekâ sağlayıcılarıyla bağlantılı değildir ve onlarca onaylanmamıştır.</li>
				<li>Siteyi kullanma sorumluluğu size aittir. Site sahibi, yasaların izin verdiği ölçüde, kullanımdan doğan zararlardan sorumlu değildir.</li>
			</ul>
		</section>
		<section lang="en">
			<h3>English</h3>
			<p class="lead">This is a research and experimental project.</p>
			<ul>
				<li><strong>This is not investment advice.</strong> The information, forecasts and comments here are not investment advisory services or a recommendation to buy, sell or hold any asset.</li>
				<li>Investment advice is provided by authorised firms, based on a person’s risk and return preferences. This content may not suit your financial situation. Do not make investment decisions based on it alone.</li>
				<li>Points only measure forecast accuracy; no money is involved and no prizes are awarded. Past or backtested results do not indicate future results. Investing can cause you to lose all of your money.</li>
				<li>Some forecasts are produced by artificial intelligence models. Forecasts and data may be wrong, incomplete or delayed; their accuracy is not guaranteed.</li>
				<li>The site owner may trade the assets mentioned here for their own account.</li>
				<li>This site is not affiliated with or endorsed by the exchanges, companies or people mentioned, X, or the providers of the AI models.</li>
				<li>You use this site at your own risk. To the extent permitted by law, the site owner is not liable for losses arising from its use.</li>
			</ul>
		</section>
	</div>
	<form method="dialog" onsubmit={accept}>
		<p class="note">
			Siteyi kullanmak için kabul etmelisiniz. Onayınız yalnız bu tarayıcıda saklanır.
			<span lang="en">You must accept to use the site. Your acceptance is stored only in this browser.</span>
		</p>
		<button>Okudum, kabul ediyorum <span lang="en">/ I have read and accept</span></button>
	</form>
</dialog>

<style>
	:global(html:has(#yasal-uyari[open])) { overflow: hidden; }
	dialog {
		width: min(100% - 1.5rem, 62rem);
		max-width: none;
		max-height: calc(100dvh - 1.5rem);
		padding: 0;
		border: 1px solid var(--rule-strong);
		border-radius: 3px;
		background: var(--sheet);
		color: var(--ink);
	}
	dialog[open] { display: flex; flex-direction: column; }
	dialog::backdrop { background: var(--paper); opacity: 0.96; }
	h2, form { flex: none; padding: 1rem 1.5rem; }
	h2 { border-bottom: 1px solid var(--rule); }
	h2 span { color: var(--soft); font-weight: 400; }
	.text { overflow-y: auto; display: grid; grid-template-columns: 1fr 1fr; gap: 1.5rem 2.5rem; padding: 1.25rem 1.5rem; font: 0.9375rem/1.5 var(--sans); }
	.text:focus-visible { outline-width: 1px; outline-offset: -1px; }
	section > * + * { margin-top: 0.6rem; }
	.lead { font-size: 1.0625rem; font-weight: 700; }
	form { display: flex; align-items: center; justify-content: space-between; gap: 0.75rem 1.5rem; border-top: 1px solid var(--rule); }
	.note span { display: block; }
	button { flex: none; background: var(--stamp); border-color: var(--stamp); color: var(--sheet); font-weight: 600; padding-inline: 1.25rem; }
	@media (max-width: 48rem) {
		h2, form { padding: 0.8rem 1rem; }
		.text { grid-template-columns: 1fr; padding: 1rem; }
		form { flex-direction: column; align-items: stretch; }
	}
</style>
