/** `xborsa export` çıktısı; biçimi `crates/xborsa-core/src/report.rs` belirler. */

export interface Counts {
	planned: number;
	published: number;
	unproven: number;
	missed: number;
	invalid: number;
	pending: number;
	right: number;
	wrong: number;
	corrected: number;
	bet_net: number;
}

export interface LedgerEvent {
	seq: number;
	type: string;
	dir: string;
	stamped: string | null;
	rekor: { at: string; uuid: string } | null;
}

export interface Forecast {
	who: string;
	status: 'pending' | 'published' | 'unproven' | 'missed';
	/** Tahmini veya kaçırma kaydını taşıyan olay; beklerken yoktur. */
	seq?: number;
	p?: number;
	/** Yalnız sonuç yazıldıysa ve tahmin puanlanabildiyse vardır. */
	right?: boolean;
}

export interface Close {
	date: string;
	close: number;
}

export interface Settlement {
	seq: number;
	status: 'ok' | 'single_source' | 'official' | 'unresolved' | 'void';
	base: Close | null;
	end: Close | null;
	y: 0 | 1 | null;
	log_return: number | null;
	bet_pnl: number | null;
}

export interface Target {
	id: string;
	series: string;
	asset: string;
	base_session: string;
	end_session: string;
	deadline: string;
	official: string;
	contract: string | null;
	base: Close | null;
	p0: number | null;
	forecasts: Forecast[];
	settlement: Settlement | null;
}

export interface HypothesisTest {
	rival: string;
	series: (number | null)[];
	weeks: number;
	coverage: number;
	mean: number | null;
	with_late: number | null;
	fill_p0: number | null;
	/** Aşağıdakiler yalnız `complete` ise vardır. */
	bounds?: [number | null, number | null];
	p?: number;
	p_holm?: number;
	supported?: boolean;
	p_lags?: [number, number][];
	hac?: [number, number][];
	hac_holm?: number;
	bootstrap?: number;
	bootstrap_holm?: number;
}

export interface Hypotheses {
	complete: boolean;
	weeks: string[];
	h1: HypothesisTest;
	h2: HypothesisTest;
	models: Record<string, number | null>;
}

export interface ExpertComparison {
	n: number;
	ai_rate: number | null;
	expert_rate: number | null;
	difference: number | null;
	discordant: number;
	ai_only_right: number;
	expert_only_right: number;
	equal_weight_difference: number | null;
	always_up_rate: number | null;
	unique_asset_days: number;
	by_month: { month: string; n: number; ai_rate: number | null; expert_rate: number | null; difference: number | null }[];
}

export interface HitTable {
	scored: number;
	rate: number | null;
	status: string | null;
}

export interface ExpertRow extends HitTable {
	code: string;
	unscored: number;
	unscored_reasons: Record<string, number>;
	compared: number;
	ai_rate: number | null;
	compared_rate: number | null;
	maturity_months: number;
	consistency: { pairs: number; contradictions: number };
	within: HitTable;
	separate: HitTable;
	history: HitTable;
}

export interface Experts {
	rules: { lock_hours: number; coding_days: number; min_scored: number };
	counts: {
		weeks_sampled: number;
		videos_locked: number;
		videos_coded: number;
		videos_second_coded: number;
		claims_locked: number;
		claims_settled: number;
		claims_pending: number;
	};
	results: {
		comparison: ExpertComparison;
		locked_comparison: ExpertComparison;
		experts: ExpertRow[];
		agreement: {
			videos: number;
			both_empty: number;
			detection: { first: number; second: number; matched: number; f1: number | null };
			classification: { n: number; same_rate: number | null; kappa: number | null; same_maturity_rate: number | null };
		};
	} | null;
}

export interface Live {
	/** Yalnız geliştirme verisinde bulunur. */
	fixture?: boolean;
	generated_at: string;
	exit_code: number;
	unauditable: string[];
	head: string;
	key_ids: string[];
	counts: Counts;
	names: Record<string, string>;
	events: LedgerEvent[];
	targets: Target[];
	hypotheses: Hypotheses | null;
	/** İlk uzman kilidinden önce boştur. */
	experts?: Experts | null;
}

export interface BrierDifference {
	days: number;
	lag: number;
	mean: number;
	p: number;
	se: number;
	t: number;
}

export interface RetroModel {
	brier: number;
	direction_accuracy: number;
	portfolio: {
		mean_daily_turnover: number;
		by_cost: {
			cost_bp: number;
			cumulative_return: number;
			mean_daily_return: number;
			sharpe_annualized: number;
		}[];
	};
}

export interface StockNet {
	title: string;
	brier_of_constant_half: number;
	test_share_up: number;
	test_period: { first_day: string; last_day: string };
	counts: {
		test_days: number;
		test_rows: number;
		tweets: {
			unique: number;
			duplicates: number;
			retweets: number;
			used: number;
			outside_panel_windows: number;
			unreadable: number;
		};
		rows: { tickers_used: number; used: number; used_without_post: number };
	};
	models: Record<'price' | 'attention' | 'full' | 'placebo', RetroModel>;
	brier_difference: Record<
		| 'price_minus_full'
		| 'price_minus_attention'
		| 'price_minus_placebo'
		| 'placebo_minus_full',
		BrierDifference
	>;
	sharpe_difference: {
		cost_bp: number;
		full_minus_price: {
			difference: number;
			ci95: [number, number];
			block_days: number;
			repeats: number;
		};
	}[];
	limitations: string[];
	hashes: {
		stocknet_commit: string;
		finbert_revision: string;
		sentiment_sha256: string;
		config_sha256: string;
	};
}

/** `support`: H1 ve H2'nin desteklenme oranı; `price` ve `rival` gerçek sinyali yakalama oranıdır. */
export interface PowerCase {
	delta: number;
	price: number;
	rival: number;
	brier_gain: number;
	main: { single: [number, number]; support: [number, number] };
}

export interface Power {
	sims: number;
	null: PowerCase[];
	signal: PowerCase[];
}

export interface QwenGroup {
	n: number;
	brier: number | null;
	brier_reference: number | null;
	direction_ok: number;
	difference: { weeks: number; mean: number | null; p: number | null };
}

export interface Qwen {
	model: string;
	weeks: number;
	invalid_weeks: number;
	missing_cells: number;
	index: QwenGroup;
	commodity: QwenGroup;
}

export interface Retro {
	stocknet?: StockNet;
	power?: Power;
	/** Varlık koduna göre. */
	index?: Record<string, { p0: number; retro: { from: string; weeks: number; brier: Record<string, number> } }>;
	qwen?: Qwen;
}
