<script lang="ts">
	let { text, label = 'Kopyala' }: { text: string; label?: string } = $props();
	let state = $state<'idle' | 'ok' | 'err'>('idle');
	let timer: ReturnType<typeof setTimeout> | undefined;

	async function copy() {
		clearTimeout(timer);
		try {
			await navigator.clipboard.writeText(text);
			state = 'ok';
		} catch {
			state = 'err';
		}
		timer = setTimeout(() => (state = 'idle'), 1800);
	}
</script>

<button
	type="button"
	onclick={copy}
	aria-label={state === 'ok' ? 'Kopyalandı' : state === 'err' ? 'Kopyalanamadı' : label}
>
	<span aria-live="polite">{state === 'ok' ? 'Kopyalandı' : state === 'err' ? 'Kopyalanamadı' : 'Kopyala'}</span>
</button>

<style>
	button {
		min-height: 1.75rem;
		padding: 0.1rem 0.5rem;
		font-size: 0.8125rem;
	}
</style>
