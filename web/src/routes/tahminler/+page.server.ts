import { live } from '#lib/server/data.ts';

export function load() {
	const published = (i: number) => live.targets[i].forecasts.some((f) => f.status !== 'pending');
	// Tahmini olanlar yeniden eskiye, sonra sırası gelmemiş haftalar yakından uzağa.
	const order = live.targets
		.map((_, i) => i)
		.sort((a, b) => {
			const [pa, pb] = [published(a), published(b)];
			if (pa !== pb) return pa ? -1 : 1;
			const [x, y] = [live.targets[a], live.targets[b]];
			return (Date.parse(x.deadline) - Date.parse(y.deadline)) * (pa ? -1 : 1) || a - b;
		});
	return { targets: order.map((i) => live.targets[i]), events: live.events, names: live.names };
}
