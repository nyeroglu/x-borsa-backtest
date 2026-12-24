import { live, retro } from '#lib/server/data.ts';

const EN_NAMES: Record<string, string> = {
	SP500: 'S&P 500 index',
	BIST100: 'BIST 100 index'
};

export function load() {
	return {
		rallies: live.targets
			.filter((t) => t.series === 'santa-2026')
			.sort((a, b) => (a.asset < b.asset ? 1 : -1))
			.map((target) => ({
				target,
				name: EN_NAMES[target.asset] ?? live.names[target.asset],
				event: live.events.find((e) => e.seq === target.forecasts[0].seq)
			})),
		hypotheses: live.hypotheses,
		stocknet: retro.stocknet ?? null
	};
}
