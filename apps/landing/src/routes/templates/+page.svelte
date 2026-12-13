<script lang="ts">
	import { Button, cn } from '@texink/ui';

	import Seo from '#lib/seo.svelte';

	let { data } = $props();
	let category = $state('All');

	const categories = $derived(['All', ...new Set(data.templates.map((t) => t.category))]);
	const shown = $derived(
		data.templates.filter((t) => category === 'All' || t.category === category)
	);
</script>

<Seo
	title="LaTeX templates"
	description="Free LaTeX templates that compile as they are: research article, conference paper, thesis, lab report, problem set, book, CV, letter and Beamer slides."
/>

<section class="mx-auto max-w-6xl px-4 py-16 sm:px-6">
	<h1 class="text-4xl font-semibold tracking-tight sm:text-5xl">Templates</h1>
	<p class="text-muted-foreground mt-3 max-w-2xl text-lg">
		Each one compiles as it is. Open it in TexInk and make it yours.
	</p>
	<div class="mt-8 flex flex-wrap gap-1.5" role="group" aria-label="Category">
		{#each categories as c (c)}
			<Button
				size="sm"
				variant={category === c ? 'secondary' : 'ghost'}
				aria-pressed={category === c}
				onclick={() => (category = c)}
			>
				{c}
			</Button>
		{/each}
	</div>
	<ul class="mt-8 grid grid-cols-2 gap-x-5 gap-y-8 sm:grid-cols-3 lg:grid-cols-4">
		{#each shown as t (t.slug)}
			<li>
				<a href="/templates/{t.slug}" class="group block">
					<span
						class={cn(
							'bg-muted/50 relative block aspect-[3/4] overflow-hidden rounded-lg border transition-shadow',
							'group-hover:shadow-md'
						)}
					>
						<img
							src="/templates/{t.slug}/thumbnail.png"
							alt=""
							loading="lazy"
							class="absolute inset-0 m-auto max-h-[calc(100%-1rem)] max-w-[calc(100%-1rem)] rounded-sm bg-white shadow-sm"
						/>
					</span>
					<span class="mt-3 block font-medium">{t.name}</span>
					<span class="text-muted-foreground mt-0.5 line-clamp-2 block text-sm">
						{t.description}
					</span>
				</a>
			</li>
		{/each}
	</ul>
</section>
