<script lang="ts">
	import type { HTMLTextareaAttributes } from 'svelte/elements';

	import { cn, type WithElementRef } from '../utils';

	let {
		ref = $bindable(null),
		value = $bindable(),
		class: className,
		...rest
	}: WithElementRef<HTMLTextareaAttributes, HTMLTextAreaElement> = $props();
</script>

<textarea
	bind:this={ref}
	bind:value
	data-slot="textarea"
	class={cn(
		'border-input bg-background placeholder:text-muted-foreground focus-visible:border-ring focus-visible:ring-ring/50 aria-invalid:border-destructive dark:bg-input/30 flex min-h-16 w-full rounded-md border px-3 py-2 text-base shadow-xs outline-none focus-visible:ring-[3px] disabled:cursor-not-allowed disabled:opacity-50 md:text-sm',
		className
	)}
	{...rest}></textarea>
