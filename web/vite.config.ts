import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vite';

export default defineConfig(({ command }) => {
	const fallback = command === 'build' ? '/x-borsa-backtest' : '';
	return {
		plugins: [
			sveltekit({
				adapter: adapter(),
				paths: { base: (process.env.BASE_PATH ?? fallback) as '' | `/${string}` }
			})
		]
	};
});
