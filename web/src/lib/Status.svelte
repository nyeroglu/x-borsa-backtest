<script lang="ts">
	import { OUTCOMES, type Outcome } from './ledger.ts';

	let { value, label, bare = false }: { value: Outcome | 'unproven'; label?: string; bare?: boolean } =
		$props();
	const text = $derived(label ?? (value === 'unproven' ? 'Kanıtsız' : OUTCOMES[value]));
</script>

<span class="status {value}">
	<svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
		{#if value === 'right'}<circle cx="6" cy="6" r="5" />
		{:else if value === 'wrong'}<path d="M2 2l8 8M10 2l-8 8" class="line" />
		{:else if value === 'missed'}<path d="M1.5 6h9" class="line" />
		{:else if value === 'invalid'}<path d="M6 1l5 5-5 5-5-5z" class="hollow" />
		{:else if value === 'unproven'}<path d="M6 1.2l5 9.3H1z" class="hollow" />
		{:else}<circle cx="6" cy="6" r="4.4" class="hollow" />{/if}
	</svg>
	{#if !bare}{text}{/if}
</span>

<style>
	.status { display: inline-flex; align-items: center; gap: 0.4rem; font-weight: 600; color: var(--c); white-space: nowrap; }
	svg { flex: none; fill: var(--c); }
	.line, .hollow { stroke: var(--c); fill: none; stroke-width: 1.6; }
	.line { stroke-width: 2.6; }
	.right { --c: var(--right); }
	.wrong { --c: var(--wrong); }
	.missed { --c: var(--missed); }
	.invalid { --c: var(--invalid); }
	.unproven { --c: var(--unproven); }
	.pending { --c: var(--soft); font-weight: 400; }
</style>
