<script lang="ts">
	import { Dialog as Primitive } from 'bits-ui';

	import { cn } from '../../utils';

	let { ref = $bindable(null), class: className, ...rest }: Primitive.OverlayProps = $props();
</script>

<Primitive.Overlay
	bind:ref
	data-slot="dialog-overlay"
	class={cn(
		'data-[state=open]:animate-in data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=open]:fade-in-0 fixed inset-0 z-50 bg-black/50',
		className
	)}
	{...rest}
/>
