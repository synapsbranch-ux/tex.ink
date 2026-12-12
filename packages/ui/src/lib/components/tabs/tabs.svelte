<script lang="ts">
	import { Tabs as Primitive } from 'bits-ui';

	import { cn } from '../../utils';

	let {
		ref = $bindable(null),
		value = $bindable(''),
		class: className,
		...rest
	}: Primitive.RootProps = $props();
</script>

<Primitive.Root
	bind:ref
	bind:value
	data-slot="tabs"
	class={cn('flex flex-col gap-2', className)}
	{...rest}
/>
