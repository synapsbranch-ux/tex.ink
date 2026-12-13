<script lang="ts">
	import type { Snippet } from 'svelte';

	/** A scrollable table frame: wide tables scroll sideways on phones
	 * instead of squeezing their columns. */
	let { children, label }: { children: Snippet; label: string } = $props();
</script>

<div class="bg-card overflow-x-auto rounded-lg border">
	<table class="w-full min-w-[40rem] text-sm" aria-label={label}>
		{@render children()}
	</table>
</div>

<style>
	:global(.bg-card table thead th) {
		text-align: left;
		font-weight: 500;
		font-size: 0.75rem;
		color: var(--muted-foreground);
		padding: 0.5rem 0.75rem;
		border-bottom: 1px solid var(--border);
		white-space: nowrap;
	}
	:global(.bg-card table tbody td) {
		padding: 0.5rem 0.75rem;
		border-bottom: 1px solid var(--border);
		vertical-align: middle;
	}
	:global(.bg-card table tbody tr:last-child td) {
		border-bottom: 0;
	}
	:global(.bg-card table tbody tr[data-href]:hover) {
		background: var(--muted);
		cursor: pointer;
	}
	:global(.bg-card table td.num, .bg-card table th.num) {
		text-align: right;
		font-variant-numeric: tabular-nums;
	}
</style>
