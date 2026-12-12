<script lang="ts">
	import MoonIcon from '@lucide/svelte/icons/moon';
	import SunIcon from '@lucide/svelte/icons/sun';
	import { toggleMode } from 'mode-watcher';

	import { cn } from '../utils';
	import { Button } from './button';

	let { class: className }: { class?: string } = $props();
</script>

<Button variant="ghost" size="icon" class={cn('relative', className)} onclick={toggleMode}>
	<SunIcon class="scale-100 rotate-0 transition-all dark:scale-0 dark:-rotate-90" />
	<MoonIcon class="absolute scale-0 rotate-90 transition-all dark:scale-100 dark:rotate-0" />
	<span class="sr-only">Switch light or dark theme</span>
</Button>
