<script lang="ts">
	import LoaderCircle from '@lucide/svelte/icons/loader-circle';

	import { cn } from '../utils';

	let { class: className, label = 'Loading' }: { class?: string; label?: string } = $props();
</script>

<LoaderCircle role="status" aria-label={label} class={cn('size-4 animate-spin', className)} />
