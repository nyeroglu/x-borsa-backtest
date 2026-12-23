<script lang="ts">
	import Copy from './Copy.svelte';
	let { code }: { code: string } = $props();
</script>

<div>
	<pre>{code}</pre>
	<Copy text={code} label="Komutu kopyala" />
</div>

<style>
	div { position: relative; max-width: 48rem; }
	pre { padding-right: 6.5rem; }
	div :global(button) { position: absolute; top: 0.6rem; right: 0.6rem; }
</style>
