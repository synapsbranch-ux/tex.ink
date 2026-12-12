<script lang="ts">
	import { Tooltip as Primitive } from 'bits-ui';

	import { cn } from '../../utils';

	let {
		ref = $bindable(null),
		sideOffset = 4,
		class: className,
		children,
		...rest
	}: Primitive.ContentProps = $props();
</script>

<Primitive.Portal>
	<Primitive.Content
		bind:ref
		{sideOffset}
		data-slot="tooltip-content"
		class={cn(
			'bg-foreground text-background animate-in fade-in-0 zoom-in-95 data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=closed]:zoom-out-95 z-50 w-fit rounded-md px-3 py-1.5 text-xs text-balance',
			className
		)}
		{...rest}
	>
		{@render children?.()}
	</Primitive.Content>
</Primitive.Portal>
