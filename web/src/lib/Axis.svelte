<script lang="ts">
	import { pct } from './format.ts';

	/** Olasılık ekseni: dolu parça, tahminin bahis eşiğinden ne kadar uzak olduğunu gösterir. */
	let { p, p0, mini = false }: { p: number; p0: number | null; mini?: boolean } = $props();
	const from = $derived(p0 ?? p);
	const at = (v: number) => `${v * 100}%`;
</script>

{#if mini}
	<svg class="mini" height="14" aria-hidden="true">
		<line x1="0" x2="100%" y1="7" y2="7" class="axis thin" />
		<rect x={at(Math.min(p, from))} width={at(Math.abs(p - from))} y="4" height="6" class="lean" />
		<line x1={at(from)} x2={at(from)} y1="1" y2="13" class="threshold" />
		<circle cx={at(p)} cy="7" r="4" class="point" />
	</svg>
{:else}
	<div>
		<svg
			height="66"
			role="img"
			aria-label="Yükseliş olasılığı {pct(p)}{p0 === null ? '' : `, bahis eşiği ${pct(p0)}`}"
		>
			<line x1="0" x2="100%" y1="36" y2="36" class="axis" />
			{#each [0, 0.25, 0.5, 0.75, 1] as tick (tick)}
				<line x1={at(tick)} x2={at(tick)} y1="36" y2="42" class="axis" />
				<text x={at(tick)} y="58" text-anchor="middle">{pct(tick, 0)}</text>
			{/each}
			<rect x={at(Math.min(p, from))} width={at(Math.abs(p - from))} y="26" height="10" class="lean" />
			{#if p0 !== null}
				<line x1={at(p0)} x2={at(p0)} y1="16" y2="36" class="threshold" />
				<text x={at(p0)} y="11" text-anchor="middle">eşik {pct(p0, 0)}</text>
			{/if}
			<line x1={at(p)} x2={at(p)} y1="16" y2="36" class="needle" />
			<text x={at(p)} y="11" text-anchor="middle" class="value">{pct(p)}</text>
		</svg>
	</div>
{/if}

<style>
	svg { display: block; width: 100%; overflow: visible; }
	div { padding-inline: 1rem; }
	.mini { width: calc(100% - 8px); min-width: 5rem; margin: 0.25rem 4px 0; }
	.thin { stroke: var(--rule); }
	.lean { fill: var(--stamp); opacity: 0.28; }
	.threshold { stroke: var(--soft); stroke-width: 1.5; stroke-dasharray: 3 2; }
	.needle { stroke: var(--stamp); stroke-width: 3; }
	.point { fill: var(--stamp); }
	.value { fill: var(--ink); font-weight: 700; }
</style>
