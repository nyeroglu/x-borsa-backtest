import { live } from '#lib/server/data.ts';

export const prerender = true;
export const trailingSlash = 'always';

export function load() {
	const { fixture = false, generated_at, exit_code, unauditable, head, key_ids, counts } = live;
	const { seq, type } = live.events[live.events.length - 1];
	return {
		site: { fixture, generated_at, exit_code, unauditable, head, key_ids, counts, last: { seq, type } }
	};
}
