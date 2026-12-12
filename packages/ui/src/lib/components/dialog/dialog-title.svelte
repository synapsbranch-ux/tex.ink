<script lang="ts">
	import { Dialog as Primitive } from 'bits-ui';

	import { cn } from '../../utils';

	let {
		ref = $bindable(null),
		class: className,
		children,
		...rest
	}: Primitive.TitleProps = $props();
</script>

<Primitive.Title
	bind:ref
	data-slot="dialog-title"
	class={cn('text-lg leading-none font-semibold', className)}
	{...rest}
>
	{@render children?.()}
</Primitive.Title>
