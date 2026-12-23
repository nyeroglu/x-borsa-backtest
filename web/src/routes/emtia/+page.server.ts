import { live } from '#lib/server/data.ts';
import { INDEXES, aiMedian, mean, brier, timely, weekOf } from '#lib/ledger.ts';

export function load() {
	const assets = Object.keys(live.names)
		.filter((code) => !INDEXES.includes(code))
		.map((code) => {
			const all = live.targets
				.filter((t) => t.asset === code && weekOf(t))
				.sort((a, b) => a.deadline.localeCompare(b.deadline));
			const weeks = all.map((t) => ({
				week: weekOf(t)!,
				contract: t.contract,
				price: timely(t, 'price'),
				ai: aiMedian(t),
				y: t.settlement?.y ?? null
			}));
			const forecast = weeks.filter((w) => w.price !== null || w.ai !== null);
			// İki taraf yalnız ikisinin de zamanında tahmini olan haftalarda karşılaştırılır.
			const pairs = weeks.filter((w) => w.price !== null && w.ai !== null && w.y !== null);
			const score = (who: 'price' | 'ai') => ({
				brier: mean(pairs.map((w) => brier(w[who]!, w.y!))),
				hit: mean(pairs.map((w) => Number(w[who]! >= 0.5 === (w.y === 1))))
			});
			const cells = all.flatMap((t) => t.forecasts);
			return {
				code,
				name: live.names[code].replace(/ vadeli$/, ''),
				latest: forecast.at(-1) ?? null,
				pairs: pairs.length,
				price: score('price'),
				ai: score('ai'),
				missed: cells.filter((f) => f.status === 'missed').length,
				unproven: cells.filter((f) => f.status === 'unproven').length,
				weeks
			};
		});
	return { assets, registered: assets.some((a) => a.weeks.length > 0) };
}
