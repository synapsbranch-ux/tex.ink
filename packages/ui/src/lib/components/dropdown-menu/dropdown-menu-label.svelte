<script lang="ts">
	import type { HTMLAttributes } from 'svelte/elements';

	import { cn, type WithElementRef } from '../../utils';

	// A plain heading inside a menu. (bits-ui's GroupHeading needs a
	// surrounding Menu.Group and throws without one.)

	let {
		ref = $bindable(null),
		class: className,
		children,
		...rest
	}: WithElementRef<HTMLAttributes<HTMLDivElement>> = $props();
</script>

<div
	bind:this={ref}
	data-slot="dropdown-menu-label"
	class={cn('px-2 py-1.5 text-sm font-semibold', className)}
	{...rest}
>
	{@render children?.()}
</div>
