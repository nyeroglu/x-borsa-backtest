import type { Forecast, LedgerEvent, Target } from './types.ts';

export const REPO = 'https://github.com/nyeroglu/x-borsa-backtest';

export const eventUrl = (e: LedgerEvent) => `${REPO}/tree/main/ledger/events/${e.dir}`;
export const rekorUrl = (uuid: string) => `https://search.sigstore.dev/?uuid=${uuid}`;

export const INDEXES = ['SP500', 'BIST100'];

export const FORECASTERS: Record<string, string> = {
	history_rate: 'Tarihsel oran',
	base: 'Sabit oran',
	price: 'Fiyat modeli',
	price_x: 'Fiyat + X modeli',
	llm_deepseek: 'AI: DeepSeek',
	llm_gpt: 'AI: GPT',
	llm_gemini: 'AI: Gemini'
};

export const SERIES: Record<string, string> = {
	'santa-2026': 'Noel Baba rallisi 2026',
	'weekly-2027': 'Haftalık seri 2027'
};

/** Planlanan her hücre bunlardan tam birindedir. */
export type Outcome = 'right' | 'wrong' | 'missed' | 'invalid' | 'pending';

export const OUTCOMES: Record<Outcome, string> = {
	right: 'Yön doğru',
	wrong: 'Yön yanlış',
	missed: 'Kaçırıldı',
	invalid: 'Geçersiz',
	pending: 'Bekliyor'
};

export function outcome(t: Target, f: Forecast): Outcome {
	if (f.status === 'missed') return 'missed';
	if (f.status === 'pending' || !t.settlement) return 'pending';
	if (f.right === undefined) return 'invalid';
	return f.right ? 'right' : 'wrong';
}

export const SETTLEMENTS: Record<string, string> = {
	ok: 'İki kaynak karşılaştırıldı',
	single_source: 'Tek kaynak',
	official: 'Resmî uzlaşma fiyatı',
	unresolved: 'Fiyat bulunamadı',
	void: 'Haftada seans yok'
};

export const official = (t: Target): Forecast => t.forecasts.find((f) => f.who === t.official)!;

/** `weekly-2027-W01-GC` → `2027-W01` */
export const weekOf = (t: Target) => t.id.match(/^weekly-(\d{4}-W\d{2})-/)?.[1] ?? null;

export interface MapCell {
	week: string;
	asset: string;
	outcome: Outcome;
}

/** Haftalık resmî tahminler; çizelge yalnız bunlara bakar. */
export const mapCells = (targets: Target[]): MapCell[] =>
	targets
		.filter((t) => weekOf(t))
		.map((t) => ({ week: weekOf(t)!, asset: t.asset, outcome: outcome(t, official(t)) }));

/** Sonraki sonuç düzeltme olayıyla yazıldıysa. */
export const isCorrected = (t: Target, events: LedgerEvent[]) =>
	t.settlement !== null &&
	events.find((e) => e.seq === t.settlement!.seq)?.type === 'correction';

/** `p >= 0,5` yükseliş. */
export const direction = (p: number) => (p >= 0.5 ? 'Yükselir' : 'Yükselmez');

export const brier = (p: number, y: number) => (p - y) ** 2;

export function mean(values: number[]): number | null {
	return values.length ? values.reduce((a, b) => a + b, 0) / values.length : null;
}

/** Zamanında kanıtlı en az iki AI yanıtının medyanı. */
export function aiMedian(t: Target): number | null {
	const p = t.forecasts
		.filter((f) => f.who.startsWith('llm_') && f.status === 'published')
		.map((f) => f.p!)
		.sort((a, b) => a - b);
	if (p.length < 2) return null;
	const mid = Math.floor(p.length / 2);
	return p.length % 2 ? p[mid] : (p[mid - 1] + p[mid]) / 2;
}

/** Zamanında kanıtlı tahmin; yoksa `null`. */
export function timely(t: Target, who: string): number | null {
	const f = t.forecasts.find((f) => f.who === who);
	return f?.status === 'published' ? f.p! : null;
}
