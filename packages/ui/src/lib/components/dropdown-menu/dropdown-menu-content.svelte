<script lang="ts">
	import { DropdownMenu as Primitive } from 'bits-ui';

	import { cn } from '../../utils';

	let {
		ref = $bindable(null),
		sideOffset = 4,
		class: className,
		...rest
	}: Primitive.ContentProps = $props();
</script>

<Primitive.Portal>
	<Primitive.Content
		bind:ref
		{sideOffset}
		data-slot="dropdown-menu-content"
		class={cn(
			'bg-popover text-popover-foreground data-[state=open]:animate-in data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=open]:fade-in-0 data-[state=closed]:zoom-out-95 data-[state=open]:zoom-in-95 z-50 max-h-(--bits-dropdown-menu-content-available-height) min-w-[8rem] overflow-x-hidden overflow-y-auto rounded-md border p-1 shadow-md outline-none',
			className
		)}
		{...rest}
	/>
</Primitive.Portal>
