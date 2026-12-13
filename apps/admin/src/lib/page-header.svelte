<script lang="ts">
	import type { Snippet } from 'svelte';

	interface Props {
		title: string;
		description?: string;
		actions?: Snippet;
		back?: Snippet;
	}

	let { title, description, actions, back }: Props = $props();
</script>

<header class="mb-6 flex flex-wrap items-end justify-between gap-3">
	<div class="min-w-0">
		{#if back}<div class="mb-1">{@render back()}</div>{/if}
		<h1 class="truncate text-xl font-semibold tracking-tight sm:text-2xl">{title}</h1>
		{#if description}<p class="text-muted-foreground mt-1 text-sm">{description}</p>{/if}
	</div>
	{#if actions}<div class="flex flex-wrap items-center gap-2">{@render actions()}</div>{/if}
</header>
