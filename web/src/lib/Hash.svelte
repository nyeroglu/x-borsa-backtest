<script lang="ts">
	import Copy from './Copy.svelte';
	let { value, name }: { value: string; name: string } = $props();
</script>

<span class="hash">
	<code title={value}>{value.slice(0, 8)}…{value.slice(-8)}</code>
	<Copy text={value} label="{name} değerini kopyala" />
</span>

<style>
	.hash { display: inline-flex; align-items: center; gap: 0.5rem; white-space: nowrap; }
</style>
