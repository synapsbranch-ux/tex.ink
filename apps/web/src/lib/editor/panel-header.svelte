<script lang="ts">
	import PanelLeftCloseIcon from '@lucide/svelte/icons/panel-left-close';
	import { Button } from '@texink/ui';
	import type { Snippet } from 'svelte';

	// The top row of a side panel: same height as the editor toolbar and the PDF bar.

	let {
		title,
		children,
		onhide,
		compact = false
	}: { title: string; children?: Snippet; onhide?: () => void; compact?: boolean } = $props();
</script>

<div class="flex h-11 shrink-0 items-center gap-0.5 border-b pr-1.5 pl-3">
	<h2
		class={[
			'text-muted-foreground mr-auto truncate text-xs font-semibold tracking-wide uppercase',
			compact && 'sr-only'
		]}
	>
		{title}
	</h2>
	{@render children?.()}
	{#if onhide}
		<Button
			variant="ghost"
			size="icon-sm"
			aria-label="Hide side panel"
			title="Hide side panel"
			onclick={onhide}
		>
			<PanelLeftCloseIcon />
		</Button>
	{/if}
</div>
