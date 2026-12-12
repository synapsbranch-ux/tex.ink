<script lang="ts">
	import { DropdownMenu as Primitive } from 'bits-ui';

	import { cn } from '../../utils';

	let { ref = $bindable(null), class: className, ...rest }: Primitive.SeparatorProps = $props();
</script>

<Primitive.Separator
	bind:ref
	data-slot="dropdown-menu-separator"
	class={cn('bg-border -mx-1 my-1 h-px', className)}
	{...rest}
/>
