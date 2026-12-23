<script lang="ts">
	import { onMount } from 'svelte';

	const NEXT = { sistem: 'light', light: 'dark', dark: 'sistem' } as const;
	const LABEL = { sistem: 'Sistem', light: 'Açık', dark: 'Koyu' };
	type Theme = keyof typeof NEXT;

	let theme = $state<Theme>('sistem');
	onMount(() => {
		theme = (document.documentElement.dataset.theme as Theme | undefined) ?? 'sistem';
	});

	function change() {
		theme = NEXT[theme];
		if (theme === 'sistem') {
			localStorage.removeItem('tema');
			delete document.documentElement.dataset.theme;
		} else {
			localStorage.setItem('tema', theme);
			document.documentElement.dataset.theme = theme;
		}
	}
</script>

<button type="button" onclick={change}>Tema: {LABEL[theme]}</button>

<style>
	button { white-space: nowrap; font-size: 0.875rem; }
</style>
