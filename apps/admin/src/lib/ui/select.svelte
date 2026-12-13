<script lang="ts">
	import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
	import { cn } from '@texink/ui';
	import type { HTMLSelectAttributes } from 'svelte/elements';

	let {
		value = $bindable(),
		class: className,
		size = 'default',
		children,
		...rest
	}: Omit<HTMLSelectAttributes, 'size'> & { size?: 'default' | 'sm' } = $props();
</script>

<!-- A native select (accessible and keyboard friendly everywhere) drawn like the inputs. -->
<div class={cn('relative inline-flex min-w-0', className)}>
	<select
		bind:value
		class={cn(
			'border-input bg-background focus-visible:border-ring focus-visible:ring-ring/50 dark:bg-input/30 w-full min-w-0 appearance-none truncate rounded-md border shadow-xs outline-none focus-visible:ring-[3px] disabled:cursor-not-allowed disabled:opacity-50',
			size === 'sm' ? 'h-7 pr-7 pl-2 text-xs' : 'h-9 pr-8 pl-3 text-sm'
		)}
		{...rest}
	>
		{@render children?.()}
	</select>
	<ChevronDownIcon
		class={cn(
			'text-muted-foreground pointer-events-none absolute top-1/2 -translate-y-1/2',
			size === 'sm' ? 'right-2 size-3.5' : 'right-2.5 size-4'
		)}
		aria-hidden="true"
	/>
</div>
