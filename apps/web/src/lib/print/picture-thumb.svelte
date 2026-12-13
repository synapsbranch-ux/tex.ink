<script lang="ts">
	import ImageIcon from '@lucide/svelte/icons/image';
	import { cn } from '@texink/ui';

	import type { PrintOrderDraft } from './print.svelte.ts';

	// A small preview of a project picture.

	let {
		draft,
		path,
		class: className = ''
	}: { draft: PrintOrderDraft; path: string; class?: string } = $props();

	let url = $state<string | null>(null);
	let failed = $state(false);

	$effect(() => {
		const wanted = path;
		url = null;
		failed = false;
		void draft.pictureUrl(wanted).then((found) => {
			if (wanted !== path) return;
			url = found;
			failed = !found;
		});
	});
</script>

<span
	class={cn(
		'bg-muted relative inline-flex shrink-0 items-center justify-center overflow-hidden rounded-md border',
		className
	)}
>
	{#if url && !failed}
		<img
			src={url}
			alt={path.split('/').pop()}
			class="size-full object-cover"
			onerror={() => (failed = true)}
		/>
	{:else}
		<ImageIcon class={cn('text-muted-foreground size-4', !failed && !url && 'animate-pulse')} />
	{/if}
</span>
