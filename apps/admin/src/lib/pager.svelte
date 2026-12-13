<script lang="ts">
	import ChevronLeftIcon from '@lucide/svelte/icons/chevron-left';
	import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
	import { Button } from '@texink/ui';

	import { formatNumber } from './format.ts';

	interface Props {
		page: number;
		total: number;
		perPage?: number;
		onPage: (page: number) => void;
	}

	let { page, total, perPage = 50, onPage }: Props = $props();
	const pages = $derived(Math.max(1, Math.ceil(total / perPage)));
	const from = $derived(total === 0 ? 0 : (page - 1) * perPage + 1);
	const to = $derived(Math.min(total, page * perPage));
</script>

<div class="text-muted-foreground mt-3 flex items-center justify-between gap-2 text-sm">
	<span>{formatNumber(from)}–{formatNumber(to)} of {formatNumber(total)}</span>
	{#if pages > 1}
		<div class="flex items-center gap-1">
			<Button
				variant="outline"
				size="icon-sm"
				aria-label="Previous page"
				disabled={page <= 1}
				onclick={() => onPage(page - 1)}
			>
				<ChevronLeftIcon />
			</Button>
			<span class="px-2 tabular-nums">{page} / {pages}</span>
			<Button
				variant="outline"
				size="icon-sm"
				aria-label="Next page"
				disabled={page >= pages}
				onclick={() => onPage(page + 1)}
			>
				<ChevronRightIcon />
			</Button>
		</div>
	{/if}
</div>
