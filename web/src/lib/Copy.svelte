<script lang="ts">
	let { text, label = 'Kopyala' }: { text: string; label?: string } = $props();
	let done = $state(false);

	async function copy() {
		await navigator.clipboard.writeText(text);
		done = true;
		setTimeout(() => (done = false), 1800);
	}
</script>

<button type="button" onclick={copy} aria-label={done ? 'Kopyalandı' : label}>
	<span aria-live="polite">{done ? 'Kopyalandı' : 'Kopyala'}</span>
</button>

<style>
	button {
		min-height: 1.75rem;
		padding: 0.1rem 0.5rem;
		font-size: 0.8125rem;
	}
</style>
