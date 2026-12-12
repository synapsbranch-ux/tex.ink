<script lang="ts">
	import { cn } from '@texink/ui';
	import type { HTMLSelectAttributes } from 'svelte/elements';

	let { value = $bindable(), class: className, children, ...rest }: HTMLSelectAttributes = $props();
</script>

<!-- A native select: accessible and keyboard friendly everywhere. -->
<select
	bind:value
	class={cn(
		'border-input bg-background focus-visible:ring-ring/50 h-9 rounded-md border px-3 text-sm shadow-xs outline-none focus-visible:ring-[3px] disabled:opacity-50 dark:bg-input/30',
		className
	)}
	{...rest}
>
	{@render children?.()}
</select>
