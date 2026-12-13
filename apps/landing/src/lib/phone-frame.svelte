<script lang="ts">
	import { cn } from '@texink/ui';

	let { src, alt, class: className = '' }: { src: string; alt: string; class?: string } = $props();
</script>

<figure
	class={cn(
		'overflow-hidden rounded-[2.25rem] border-[6px] border-neutral-900 bg-neutral-900 shadow-[0_24px_60px_-20px_rgb(0_0_0/0.35)]',
		className
	)}
>
	<img
		{src}
		{alt}
		width="390"
		height="844"
		loading="lazy"
		class="block h-auto w-full rounded-[1.75rem]"
	/>
</figure>
