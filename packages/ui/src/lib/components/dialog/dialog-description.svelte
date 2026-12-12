<script lang="ts">
	import { Dialog as Primitive } from 'bits-ui';

	import { cn } from '../../utils';

	let {
		ref = $bindable(null),
		class: className,
		children,
		...rest
	}: Primitive.DescriptionProps = $props();
</script>

<Primitive.Description
	bind:ref
	data-slot="dialog-description"
	class={cn('text-muted-foreground text-sm', className)}
	{...rest}
>
	{@render children?.()}
</Primitive.Description>
