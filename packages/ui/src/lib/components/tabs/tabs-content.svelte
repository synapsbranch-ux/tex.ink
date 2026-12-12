<script lang="ts">
	import { Tabs as Primitive } from 'bits-ui';

	import { cn } from '../../utils';

	let { ref = $bindable(null), class: className, ...rest }: Primitive.ContentProps = $props();
</script>

<Primitive.Content
	bind:ref
	data-slot="tabs-content"
	class={cn('flex-1 outline-none', className)}
	{...rest}
/>
