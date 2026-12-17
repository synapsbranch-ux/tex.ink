<script lang="ts">
	import type { Snippet } from 'svelte';

	// The frame of the terms and privacy pages.

	let { title, updated, children }: { title: string; updated: string; children: Snippet } =
		$props();
</script>

<article class="legal mx-auto max-w-3xl px-4 py-16 sm:px-6">
	<h1 class="text-4xl font-semibold tracking-tight">{title}</h1>
	<p class="text-muted-foreground mt-2 text-sm">Last updated {updated}</p>
	{@render children()}
</article>

<style>
	.legal :global(h2) {
		margin-top: 2.5rem;
		font-size: 1.25rem;
		font-weight: 600;
	}
	.legal :global(h3) {
		margin-top: 1.5rem;
		font-weight: 600;
	}
	.legal :global(p),
	.legal :global(ul) {
		margin-top: 0.75rem;
		line-height: 1.7;
		color: var(--color-muted-foreground);
	}
	.legal :global(ul) {
		list-style: disc;
		padding-left: 1.25rem;
	}
	.legal :global(li + li) {
		margin-top: 0.375rem;
	}
	.legal :global(a) {
		color: var(--color-primary);
		text-decoration: underline;
	}
	.legal :global(strong) {
		color: var(--color-foreground);
		font-weight: 500;
	}
</style>
