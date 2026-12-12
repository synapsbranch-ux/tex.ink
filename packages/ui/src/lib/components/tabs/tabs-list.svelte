<script lang="ts">
	import { Tabs as Primitive } from 'bits-ui';

	import { cn } from '../../utils';

	let { ref = $bindable(null), class: className, ...rest }: Primitive.ListProps = $props();
</script>

<Primitive.List
	bind:ref
	data-slot="tabs-list"
	class={cn(
		'bg-muted text-muted-foreground inline-flex h-9 w-fit items-center justify-center rounded-lg p-[3px]',
		className
	)}
	{...rest}
/>
