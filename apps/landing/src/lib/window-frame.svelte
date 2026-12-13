<script lang="ts">
	import { cn } from '@texink/ui';

	// A product shot in a quiet browser window.

	let {
		src,
		alt,
		width,
		height,
		class: className = '',
		eager = false
	}: {
		src: string;
		alt: string;
		width: number;
		height: number;
		class?: string;
		eager?: boolean;
	} = $props();
</script>

<figure
	class={cn(
		'bg-background overflow-hidden rounded-xl border shadow-[0_24px_60px_-20px_rgb(0_0_0/0.25)]',
		className
	)}
>
	<div class="bg-muted/60 flex h-7 items-center gap-1.5 border-b px-3" aria-hidden="true">
		<span class="size-2.5 rounded-full bg-black/10"></span>
		<span class="size-2.5 rounded-full bg-black/10"></span>
		<span class="size-2.5 rounded-full bg-black/10"></span>
	</div>
	<img
		{src}
		{alt}
		{width}
		{height}
		loading={eager ? 'eager' : 'lazy'}
		decoding="async"
		class="block h-auto w-full"
	/>
</figure>
