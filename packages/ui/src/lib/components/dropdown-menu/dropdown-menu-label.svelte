<script lang="ts">
	import { DropdownMenu as Primitive } from 'bits-ui';

	import { cn } from '../../utils';

	let {
		ref = $bindable(null),
		class: className,
		children,
		...rest
	}: Primitive.GroupHeadingProps = $props();
</script>

<Primitive.GroupHeading
	bind:ref
	data-slot="dropdown-menu-label"
	class={cn('px-2 py-1.5 text-sm font-semibold', className)}
	{...rest}
>
	{@render children?.()}
</Primitive.GroupHeading>
