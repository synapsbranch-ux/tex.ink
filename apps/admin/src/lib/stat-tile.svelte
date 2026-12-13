<script lang="ts">
	import { cn } from '@texink/ui';

	interface Props {
		label: string;
		value: string;
		/** A short second line: a comparison or the unit of the value. */
		hint?: string;
		/** Draws attention to a figure that needs it (queue backing up). */
		tone?: 'default' | 'warning';
		class?: string;
	}

	let { label, value, hint, tone = 'default', class: className }: Props = $props();
</script>

<div
	class={cn(
		'bg-card rounded-lg border px-4 py-3',
		tone === 'warning' && 'border-warning',
		className
	)}
>
	<div class="text-muted-foreground text-xs font-medium">{label}</div>
	<div class="mt-1 text-2xl font-semibold tabular-nums">{value}</div>
	{#if hint}<div class="text-muted-foreground mt-0.5 truncate text-xs">{hint}</div>{/if}
</div>
