import { live } from '#lib/server/data.ts';

export function load() {
	return {
		rallies: live.targets
			.filter((t) => t.series === 'santa-2026')
			.sort((a, b) => (a.asset < b.asset ? 1 : -1))
			.map((target) => ({
				target,
				name: live.names[target.asset],
				event: live.events.find((e) => e.seq === target.forecasts[0].seq)
			})),
		hypotheses: live.hypotheses
	};
}
