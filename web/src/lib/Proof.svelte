<script lang="ts">
	import { eventUrl, rekorUrl } from './ledger.ts';
	import { time } from './format.ts';
	import type { LedgerEvent } from './types.ts';

	let { event }: { event: LedgerEvent } = $props();
</script>

<dl class="facts">
	<dt>Olay dosyası</dt>
	<dd><a href={eventUrl(event)}>{event.dir}</a></dd>
	<dt>Zaman damgası</dt>
	<dd>{event.stamped ? time(event.stamped, true) : 'Yok'}</dd>
	<dt>Rekor kaydı</dt>
	<dd>
		{#if event.rekor}
			<a href={rekorUrl(event.rekor.uuid)}>{time(event.rekor.at, true)}</a>
		{:else}Yok{/if}
	</dd>
</dl>
