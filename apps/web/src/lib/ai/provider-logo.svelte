<script lang="ts">
	import { cn } from '@texink/ui';

	import { PROVIDER_MARKS, providerName } from './provider-marks.ts';

	// A model maker's logo in a rounded tile, or its initials when there is no logo.

	let { provider, class: className }: { provider: string; class?: string } = $props();

	const slug = $derived(provider.split('/')[0] ?? provider);
	const mark = $derived(PROVIDER_MARKS[slug]);
	const initials = $derived(
		providerName(slug)
			.replace(/[^A-Za-z0-9]/g, '')
			.slice(0, 2)
	);
</script>

<span
	class={cn(
		'bg-background inline-flex size-6 shrink-0 items-center justify-center rounded-md border',
		className
	)}
	title={providerName(slug)}
	aria-hidden="true"
>
	{#if mark}
		<svg viewBox="0 0 24 24" class="size-3.5" fill={mark.color}><path d={mark.path} /></svg>
	{:else}
		<span class="text-[9px] leading-none font-bold tracking-tight">{initials}</span>
	{/if}
</span>
