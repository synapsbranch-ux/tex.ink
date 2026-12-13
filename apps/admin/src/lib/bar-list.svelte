<script lang="ts">
	interface Row {
		key: string;
		label: string;
		value: number;
		/** Shown under the label: `1,204 calls`. */
		detail?: string;
		href?: string;
	}

	interface Props {
		title: string;
		rows: Row[];
		format: (value: number) => string;
		empty?: string;
	}

	let { title, rows, format, empty = 'Nothing yet.' }: Props = $props();
	const max = $derived(Math.max(...rows.map((r) => r.value), 0));
	const id = $props.id();
</script>

<!-- Horizontal bars for a ranked breakdown: label and value in text inks,
     the bar beside them in the series colour. -->
<section class="bg-card rounded-lg border p-4" aria-labelledby="{id}-title">
	<h2 id="{id}-title" class="text-sm font-medium">{title}</h2>
	{#if rows.length === 0}
		<p class="text-muted-foreground mt-3 text-sm">{empty}</p>
	{:else}
		<ul class="mt-3 space-y-2.5">
			{#each rows as row (row.key)}
				<li>
					<div class="flex items-baseline justify-between gap-3 text-sm">
						{#if row.href}
							<a href={row.href} class="min-w-0 truncate hover:underline">{row.label}</a>
						{:else}
							<span class="min-w-0 truncate">{row.label}</span>
						{/if}
						<span class="shrink-0 font-medium tabular-nums">{format(row.value)}</span>
					</div>
					<div class="mt-1 flex items-center gap-2">
						<div class="bg-muted h-1.5 flex-1 overflow-hidden rounded-full">
							<div
								class="h-full rounded-full"
								style="width: {max > 0
									? Math.max(1, (row.value / max) * 100)
									: 0}%; background: var(--chart-1);"
							></div>
						</div>
						{#if row.detail}<span class="text-muted-foreground w-24 shrink-0 text-right text-xs">
								{row.detail}
							</span>{/if}
					</div>
				</li>
			{/each}
		</ul>
	{/if}
</section>
