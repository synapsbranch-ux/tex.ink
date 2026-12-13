<script lang="ts">
	import InfoIcon from '@lucide/svelte/icons/info';
	import TriangleAlertIcon from '@lucide/svelte/icons/triangle-alert';
	import XIcon from '@lucide/svelte/icons/x';
	import { cn } from '@texink/ui';

	import { notifications } from './center.svelte.ts';

	// Messages from the operators, shown live at the top of every page.
</script>

{#each notifications.visibleBanners as b (b.id)}
	<div
		role={b.level === 'info' ? 'status' : 'alert'}
		class={cn(
			'flex items-center gap-2 border-b px-3 py-1.5 text-sm',
			b.level === 'info' && 'bg-sky-50 text-sky-950 dark:bg-sky-950/40 dark:text-sky-100',
			b.level === 'warning' &&
				'bg-amber-50 text-amber-950 dark:bg-amber-950/40 dark:text-amber-100',
			b.level === 'critical' && 'bg-red-600 text-white'
		)}
		data-testid="system-banner"
	>
		{#if b.level === 'info'}
			<InfoIcon class="size-4 shrink-0" />
		{:else}
			<TriangleAlertIcon class="size-4 shrink-0" />
		{/if}
		<p class="min-w-0 flex-1">
			{b.message}
			{#if b.link_url}
				<a
					class="ml-1 font-medium underline"
					href={b.link_url}
					target={b.link_url.startsWith('/') ? undefined : '_blank'}
					rel="noreferrer"
				>
					Learn more
				</a>
			{/if}
		</p>
		<button
			class="rounded p-0.5 hover:bg-black/10"
			aria-label="Dismiss"
			onclick={() => notifications.dismiss(b.id)}
		>
			<XIcon class="size-4" />
		</button>
	</div>
{/each}
