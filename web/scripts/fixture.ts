/**
 * Yalnız geliştirme için bir yıllık uydurma `live.json` üretir.
 * Kullanım: npm run fixture [hedef klasör]
 */
import { mkdirSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { Counts, Forecast, LedgerEvent, Live, Target } from '../src/lib/types.ts';

let seed = 42;
function random(): number {
	seed = (seed + 0x6d2b79f5) | 0;
	let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
	t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
	return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
}
const hex = (n: number) => Array.from({ length: n }, () => Math.floor(random() * 16).toString(16)).join('');
const clamp = (p: number) => Math.min(0.99, Math.max(0.01, p));
const DAY = 86_400_000;
const iso = (ms: number) => new Date(ms).toISOString().replace('.000Z', 'Z');
const date = (ms: number) => iso(ms).slice(0, 10);

const names: Record<string, string> = {
	SP500: 'S&P 500 endeksi', BIST100: 'BIST 100 endeksi', GC: 'Altın vadeli', SI: 'Gümüş vadeli',
	HG: 'Bakır vadeli', PL: 'Platin vadeli', PA: 'Paladyum vadeli', CL: 'WTI petrol vadeli',
	BZ: 'Brent petrol vadeli', NG: 'Doğal gaz vadeli', ZC: 'Mısır vadeli', ZW: 'Buğday vadeli',
	ZS: 'Soya fasulyesi vadeli', KC: 'Kahve vadeli', SB: 'Şeker vadeli', CC: 'Kakao vadeli', CT: 'Pamuk vadeli'
};
const LLM = ['llm_deepseek', 'llm_gpt', 'llm_gemini'];

const events: LedgerEvent[] = [];
function event(type: string, at: number, late = false): number {
	const seq = events.length + 1;
	events.push({
		seq,
		type,
		dir: `${String(seq).padStart(6, '0')}-${type}`,
		stamped: iso(at),
		rekor: { at: iso(at + (late ? 9 * 3_600_000 : 2000)), uuid: hex(80) }
	});
	return seq;
}

function settle(t: Target, status: 'ok' | 'single_source' | 'official', seq: number, base: number, change: number) {
	const y = change > 0 ? 1 : 0;
	const p0 = t.p0!;
	let pnl = -1;
	for (const f of t.forecasts) {
		if (f.p === undefined) continue;
		f.right = f.p >= 0.5 === (y === 1);
		if (f.who === t.official && f.p >= p0 === (y === 1)) pnl = y ? (1 - p0) / p0 : p0 / (1 - p0);
	}
	t.settlement = {
		seq, status, y, bet_pnl: pnl, log_return: Math.log1p(change),
		base: { date: t.base_session, close: base },
		end: { date: t.end_session, close: base * (1 + change) }
	};
}

const targets: Target[] = [];
event('registration', Date.parse('2026-12-23T12:31:49Z'));
const rallySeq = event('forecast', Date.parse('2026-12-23T12:32:12Z'));
for (const [market, asset, base_session, p] of [
	['TR', 'BIST100', '2026-12-24', 22 / 31],
	['US', 'SP500', '2026-12-23', 60 / 81]
] as const) {
	targets.push({
		id: `santa-2026-${market}`, series: 'santa-2026', asset, base_session, end_session: '2027-01-05',
		deadline: '2026-12-24T14:00:00Z', official: 'history_rate', contract: null, base: null, p0: 0.5,
		forecasts: [{ who: 'history_rate', status: 'published', p, seq: rallySeq }], settlement: null
	});
}
event('registration', Date.parse('2027-01-02T10:00:00Z'));

const FIRST = Date.parse('2027-01-03T21:00:00Z');
const weeks: string[] = [];
for (let w = 0; w < 52; w++) {
	const deadline = FIRST + w * 7 * DAY;
	const week = `2027-W${String(w + 1).padStart(2, '0')}`;
	weeks.push(week);
	const late = w === 18;
	const skipped = w === 30;
	const forecastSeq = skipped ? 0 : event('forecast', deadline - (late ? 1 : 12) * 3_600_000, late);
	const missedSeq = w % 9 === 4 || skipped ? event('missed', deadline + 300_000) : 0;
	for (const asset of Object.keys(names)) {
		const index = asset === 'SP500' || asset === 'BIST100';
		const p0 = index ? (asset === 'SP500' ? 0.572 : 0.561) : 0.5;
		const forecast = (who: string, p: number): Forecast =>
			skipped || (missedSeq && who === LLM[w % 3])
				? { who, status: 'missed', seq: missedSeq }
				: { who, status: late ? 'unproven' : 'published', p, seq: forecastSeq };
		const price = p0 + (random() - 0.5) * 0.12;
		targets.push({
			id: `weekly-${week}-${asset}`, series: 'weekly-2027', asset,
			base_session: date(deadline - 2 * DAY), end_session: date(deadline + 5 * DAY),
			deadline: iso(deadline), official: index ? 'price_x' : 'price',
			contract: index ? null : `${asset}${'HKNUZ'[Math.min(4, Math.floor(w / 10))]}27`,
			base: { date: date(deadline - 2 * DAY), close: 50 + random() * 400 }, p0,
			forecasts: [
				forecast('base', p0),
				...LLM.map((who) => forecast(who, clamp(0.5 + (random() - 0.47) * 0.5))),
				forecast('price', price),
				...(index ? [forecast('price_x', clamp(price + (random() - 0.5) * 0.14))] : [])
			],
			settlement: null
		});
	}
}

// Sonuçlar: her hafta bir olay, ayrıca birer `void`, `unresolved` ve düzeltme.
const rallySettlement = event('settlement', Date.parse('2027-01-07T09:05:00Z'));
settle(targets[0], 'ok', rallySettlement, 10_980.4, 0.0121);
settle(targets[1], 'ok', rallySettlement, 6_912.33, -0.0042);
for (const [w, week] of weeks.entries()) {
	const seq = event('settlement', FIRST + (w + 1) * 7 * DAY - 11 * 3_600_000);
	for (const t of targets.filter((t) => t.id.startsWith(`weekly-${week}-`))) {
		const none = (status: 'void' | 'unresolved') =>
			(t.settlement = { seq, status, base: null, end: null, y: null, log_return: null, bet_pnl: null });
		if (w === 11 && t.asset === 'BIST100') none('void');
		else if (w === 24 && t.asset === 'CC') none('unresolved');
		else settle(t, random() < 0.08 ? 'single_source' : 'ok', seq, t.base!.close, (random() - 0.48) * 0.06);
	}
}
const fixed = targets.find((t) => t.id === 'weekly-2027-W40-KC')!;
settle(fixed, 'official', event('correction', Date.parse('2027-10-20T08:00:00Z')), fixed.base!.close, -0.013);

const cells = targets.flatMap((t) => t.forecasts.map((f) => ({ t, f })));
const count = (test: (c: (typeof cells)[number]) => boolean) => cells.filter(test).length;
const counts: Counts = {
	planned: cells.length,
	published: count(({ f }) => f.p !== undefined),
	unproven: count(({ f }) => f.status === 'unproven'),
	missed: count(({ f }) => f.status === 'missed'),
	invalid: count(({ t, f }) => f.p !== undefined && t.settlement?.y === null),
	pending: 0,
	right: count(({ f }) => f.right === true),
	wrong: count(({ f }) => f.right === false),
	corrected: 1,
	bet_net: targets.reduce((sum, t) => sum + (t.settlement?.bet_pnl ?? 0), 0)
};

const avg = (v: number[]) => (v.length ? v.reduce((a, b) => a + b, 0) / v.length : null);
function series(rival: (t: Target) => number | null, indexOnly: boolean): (number | null)[] {
	return weeks.map((week) =>
		avg(
			targets
				.filter((t) => t.id.startsWith(`weekly-${week}-`) && (!indexOnly || t.contract === null))
				.flatMap((t) => {
					const a = t.forecasts.find((f) => f.who === 'price')!;
					const b = rival(t);
					const y = t.settlement?.y ?? null;
					return a.status !== 'published' || b === null || y === null ? [] : [(a.p! - y) ** 2 - (b - y) ** 2];
				})
		)
	);
}
const one = (who: string) => (t: Target) => {
	const f = t.forecasts.find((f) => f.who === who);
	return f?.status === 'published' ? f.p! : null;
};
const median = (t: Target) => {
	const p = LLM.map((who) => one(who)(t)).filter((v) => v !== null).sort((a, b) => a - b);
	return p.length < 2 ? null : p.length === 3 ? p[1] : (p[0] + p[1]) / 2;
};
function test(rival: string, values: (number | null)[], p: number) {
	const known = values.filter((v) => v !== null);
	const m = avg(known)!;
	return {
		rival, series: values, weeks: known.length, coverage: 0.957, mean: m, with_late: m * 0.98, fill_p0: m * 0.95,
		bounds: [m - 0.031, m + 0.034] as [number, number], p, p_holm: Math.min(1, p * 2), supported: false,
		p_lags: [[2, p * 0.9], [8, Math.min(1, p * 1.1)]] as [number, number][],
		hac: [[2, p * 0.88], [4, p * 0.94], [8, p]] as [number, number][],
		hac_holm: Math.min(1, p * 1.9), bootstrap: p * 1.03, bootstrap_holm: Math.min(1, p * 2.06)
	};
}

const share = (k: number, n: number) => (n ? k / n : null);
function comparison(months: [month: string, n: number, ai: number, expert: number, both: number][]) {
	const sum = (i: 1 | 2 | 3 | 4) => months.reduce((s, m) => s + m[i], 0);
	const [n, ai, expert, both] = [sum(1), sum(2), sum(3), sum(4)];
	return {
		n, ai_rate: share(ai, n), expert_rate: share(expert, n), difference: share(ai - expert, n),
		discordant: ai + expert - 2 * both, ai_only_right: ai - both, expert_only_right: expert - both,
		equal_weight_difference: 0.013, always_up_rate: 0.561, unique_asset_days: 19,
		by_month: months.map(([month, n, ai, expert]) => ({
			month, n, ai_rate: share(ai, n), expert_rate: share(expert, n), difference: share(ai - expert, n)
		}))
	};
}
const table = (scored: number, hits: number) =>
	scored < 20 ? { scored, rate: null, status: 'YETERSİZ VERİ' } : { scored, rate: hits / scored, status: null };
const expert = (code: string, scored: number, hits: number, compared: number, ai: number, both: number) => ({
	code, ...table(scored, hits), unscored: 41, unscored_reasons: { conditional: 17, no_maturity: 13, quoted: 6, rejected: 5 },
	compared, ai_rate: compared < 20 ? null : ai / compared, compared_rate: compared < 20 ? null : both / compared,
	maturity_months: 6, consistency: { pairs: 9, contradictions: 2 },
	within: table(7, 4), separate: table(3, 1), history: table(22, 10)
});
const experts: Live['experts'] = {
	rules: { lock_hours: 48, coding_days: 14, min_scored: 20 },
	counts: {
		weeks_sampled: 36, videos_locked: 118, videos_coded: 115, videos_second_coded: 24,
		claims_locked: 281, claims_settled: 274, claims_pending: 7
	},
	results: {
		comparison: comparison([
			['2027-06', 18, 9, 10, 6], ['2027-08', 14, 8, 6, 4], ['2027-10', 21, 11, 10, 5], ['2027-12', 43, 20, 21, 9]
		]),
		locked_comparison: comparison([['2027-06', 40, 21, 20, 12], ['2027-12', 97, 47, 49, 25]]),
		experts: [
			expert('U1', 34, 17, 31, 16, 15), expert('U2', 29, 13, 27, 13, 13),
			expert('U3', 9, 5, 8, 4, 4), expert('U4', 32, 17, 30, 15, 15),
			expert('U5', 0, 0, 0, 0, 0), expert('U6', 0, 0, 0, 0, 0)
		],
		agreement: {
			videos: 24, both_empty: 5, detection: { first: 52, second: 47, matched: 41, f1: 82 / 99 },
			classification: { n: 41, same_rate: 0.854, kappa: 0.78, same_maturity_rate: 0.902 }
		}
	}
};

const live: Live = {
	fixture: true,
	generated_at: '2028-01-16T09:00:00Z',
	exit_code: 2,
	unauditable: ['Rekor araması 1 kayıt için yanıt vermedi'],
	head: hex(64),
	key_ids: [hex(64), hex(64)],
	counts,
	names,
	events,
	targets,
	experts,
	hypotheses: {
		complete: true,
		weeks,
		h1: test('price_x', series(one('price_x'), true), 0.412),
		h2: test('llm_median', series(median, false), 0.038),
		models: Object.fromEntries(LLM.map((who) => [who, avg(series(one(who), false).filter((v) => v !== null))]))
	}
};

const out = process.argv[2] ?? join(tmpdir(), 'xborsa-fixture');
mkdirSync(out, { recursive: true });
writeFileSync(join(out, 'live.json'), JSON.stringify(live));
console.log(join(out, 'live.json'));
