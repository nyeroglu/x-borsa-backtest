<script lang="ts">
	import '../app.css';
	import { page } from '$app/state';
	import { resolve } from '$app/paths';
	import { afterNavigate } from '$app/navigation';
	import Hash from '#lib/Hash.svelte';
	import LegalNotice from '#lib/LegalNotice.svelte';
	import Theme from '#lib/Theme.svelte';
	import { REPO } from '#lib/ledger.ts';
	import { SITE_ORIGIN } from '#lib/rules.ts';
	import { time } from '#lib/format.ts';

	let { data, children } = $props();
	const site = $derived(data.site);
	const slides = $derived(page.route.id === '/sunum');

	const META: Record<string, { title: string; description: string; path: string }> = {
		'/': {
			title: 'Önceden imzalanan piyasa tahminleri',
			description: 'Sonuç belli olmadan imzalanan piyasa tahminleri ve sonradan denetimi.',
			path: '/'
		},
		'/tahminler': {
			title: 'Tahminler | x-borsa-backtest',
			description: 'Planlanan bütün piyasa tahminleri: doğru, yanlış, kaçırılmış, kanıtsız ve bekleyen kayıtlar.',
			path: '/tahminler/'
		},
		'/emtia': {
			title: 'Emtia | x-borsa-backtest',
			description: '15 emtia vadeli kontratında dondurulmuş fiyat modeli ile AI medyanının haftalık karşılaştırması.',
			path: '/emtia/'
		},
		'/uzmanlar': {
			title: 'Uzmanlar | x-borsa-backtest',
			description: 'Aynı varlık, aynı vade ve aynı başlangıç fiyatında uzman yorumları ile AI modellerinin betimsel karşılaştırması.',
			path: '/uzmanlar/'
		},
		'/geriye-donuk': {
			title: 'Geriye dönük testler | x-borsa-backtest',
			description: 'StockNet 2014–2015, endeks ileri doğrulama ve 10.000 yıllık istatistiksel güç benzetimi sonuçları.',
			path: '/geriye-donuk/'
		},
		'/yontem': {
			title: 'Yöntem | x-borsa-backtest',
			description: 'Kriptografik ön kayıt zinciri, zaman damgası, Rekor günlüğü, hipotez testleri ve bağımsız doğrulama adımları.',
			path: '/yontem/'
		},
		'/sunum': {
			title: 'Sunum | x-borsa-backtest',
			description: 'Sonuç belli olmadan imzalanan piyasa tahminleri projesi için etkileşimli sunum.',
			path: '/sunum/'
		},
		'/en': {
			title: 'English Summary | x-borsa-backtest',
			description: 'Pre-committed market forecasts signed before outcomes are known and their subsequent cryptographic audit.',
			path: '/en/'
		}
	};
	const meta = $derived(META[page.route.id ?? '/'] ?? META['/']);
	const canonical = $derived(`${SITE_ORIGIN}${meta.path}`);
	const enPage = $derived(page.route.id === '/en');

	const NAV = [
		['/', 'Özet'],
		['/tahminler', 'Tahminler'],
		['/emtia', 'Emtia'],
		['/uzmanlar', 'Uzmanlar'],
		['/geriye-donuk', 'Geriye dönük'],
		['/yontem', 'Yöntem'],
		['/sunum', 'Sunum'],
		['/en', 'EN']
	] as const;

	let notice: LegalNotice;
	let open = $state(false);
	afterNavigate(() => (open = false));
</script>

<svelte:head>
	<meta name="description" content={meta.description} />
	<link rel="canonical" href={canonical} />
	<meta property="og:site_name" content="x-borsa-backtest" />
	<meta property="og:type" content="website" />
	<meta property="og:locale" content={enPage ? 'en_US' : 'tr_TR'} />
	<meta property="og:title" content={meta.title} />
	<meta property="og:description" content={meta.description} />
	<meta property="og:url" content={canonical} />
	<meta name="twitter:card" content="summary" />
	<meta name="twitter:title" content={meta.title} />
	<meta name="twitter:description" content={meta.description} />
</svelte:head>

<LegalNotice bind:this={notice} />

{#if site.fixture}
	<p class="banner fixture" role="alert">
		<strong>DENEME VERİSİ</strong> Bu sayfadaki bütün sayılar uydurmadır; geliştirme için üretildi.
	</p>
{/if}
{#if site.exit_code === 2}
	<div class="banner" role="alert">
		<strong>DENETLENEMEDİ</strong> Son denetimin bir bölümü tamamlanamadı. Bu, geçti demek değildir.
		{#if site.unauditable.length}
			<ul>{#each site.unauditable as reason (reason)}<li>{reason}</li>{/each}</ul>
		{/if}
	</div>
{/if}

{#if !slides}
	<a class="skip" href="#icerik">İçeriğe geç</a>
	<header>
		<div class="wrap bar">
			<a class="name" href={resolve('/')}>x-borsa-backtest</a>
			<button class="menu" type="button" aria-expanded={open} aria-controls="gezinme" onclick={() => (open = !open)}>
				Menü
			</button>
			<nav id="gezinme" class={{ open }} aria-label="Sayfalar">
				{#each NAV as [href, label] (href)}
					<a
						href={resolve(href)}
						lang={href === '/en' ? 'en' : undefined}
						aria-label={href === '/en' ? 'English summary' : undefined}
						aria-current={page.route.id === href ? 'page' : undefined}
					>{label}</a>
				{/each}
			</nav>
			<Theme />
		</div>
	</header>
{/if}

<main id="icerik" class={slides ? 'slides' : 'wrap'}>{@render children()}</main>

<footer class={{ slides }}>
	<div class="wrap">
		<span>Son olay {site.last.seq}: <Hash value={site.head} name="Son olay özeti" /></span>
		<span>Üretim: {time(site.generated_at)}</span>
		<span>Kanıt <code>xborsa verify</code> çıktısıdır.</span>
		<span class="keep">Yatırım tavsiyesi değildir.</span>
		<button class="legal keep" type="button" onclick={() => notice.show()}>Yasal uyarı <span lang="en">/ Legal notice</span></button>
		<a href={REPO}>GitHub deposu</a>
	</div>
</footer>

<style>
	.banner { max-width: none; padding: 0.7rem 1rem; text-align: center; font: 0.9375rem/1.45 var(--sans); background: light-dark(#ffe9a8, #5a4300); color: light-dark(#2d2200, #fff1c9); }
	.banner strong { margin-right: 0.5rem; }
	.banner ul { margin: 0.3rem auto 0; text-align: left; font-size: 0.875rem; }
	.fixture { background: light-dark(#b3123b, #d11b4a); color: #fff; font-size: 1.0625rem; }
	.fixture strong { font-size: 1.25rem; }
	.skip { position: absolute; left: -99rem; }
	.skip:focus { left: 1rem; top: 0.5rem; background: var(--sheet); padding: 0.5rem; z-index: 2; }

	header { border-bottom: 1px solid var(--rule); font-family: var(--sans); }
	.bar { display: flex; align-items: center; gap: 0.5rem 1.5rem; padding-block: 0.7rem; }
	.name { font-weight: 700; color: var(--ink); text-decoration: none; white-space: nowrap; }
	nav { display: flex; flex-wrap: wrap; gap: 0 1.15rem; margin-left: auto; font-size: 0.9375rem; }
	nav a { color: var(--soft); text-decoration: none; padding-block: 0.55rem; border-bottom: 2px solid transparent; }
	nav a:hover { color: var(--ink); }
	nav a[aria-current] { color: var(--ink); border-color: var(--stamp); }
	.menu { display: none; }

	footer { border-top: 1px solid var(--rule); font: 0.8125rem/1.5 var(--sans); color: var(--soft); padding-block: 1.15rem; }
	footer .wrap { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 0.4rem 0.9rem; }
	.legal { min-height: 0; padding: 0; border: 0; background: none; color: var(--stamp); font: inherit; text-decoration: underline; text-underline-offset: 0.18em; }
	main.slides { padding: 0; }
	footer.slides { padding-block: 0.5rem; font-size: 0.8125rem; }
	@media (max-width: 48rem) {
		footer.slides .wrap > :not(.keep) { display: none; }
	}

	@media (max-width: 56rem) {
		.bar { flex-wrap: wrap; gap: 0.5rem; }
		.menu { display: block; margin-left: auto; font-size: 0.875rem; }
		nav { display: none; order: 3; width: 100%; flex-direction: column; margin: 0; }
		nav.open { display: flex; }
		nav a { border: 0; border-top: 1px solid var(--rule); padding-block: 0.7rem; font-size: 1.0625rem; }
		nav a[aria-current] { font-weight: 700; }
	}
</style>
