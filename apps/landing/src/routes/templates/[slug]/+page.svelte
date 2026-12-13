<script lang="ts">
	import ArrowLeftIcon from '@lucide/svelte/icons/arrow-left';
	import FileTextIcon from '@lucide/svelte/icons/file-text';
	import { Badge, Button } from '@texink/ui';

	import Seo from '#lib/seo.svelte';
	import { useTemplateUrl } from '#lib/site.ts';

	let { data } = $props();
	const t = $derived(data.template);
</script>

<Seo
	title="{t.name} LaTeX template"
	description={t.description}
	image="/templates/{t.slug}/thumbnail.png"
/>

<section class="mx-auto max-w-6xl px-4 py-12 sm:px-6">
	<a
		href="/templates"
		class="text-muted-foreground hover:text-foreground inline-flex items-center gap-1 text-sm"
	>
		<ArrowLeftIcon class="size-4" /> All templates
	</a>
	<div class="mt-6 grid gap-10 lg:grid-cols-[1.3fr_1fr]">
		<div class="bg-muted/40 overflow-hidden rounded-xl border">
			<object
				data="/templates/{t.slug}/preview.pdf#view=FitH"
				type="application/pdf"
				title="{t.name}, compiled"
				class="hidden aspect-[3/4] w-full sm:block"
			>
				<img src="/templates/{t.slug}/thumbnail.png" alt="First page of {t.name}" class="w-full" />
			</object>
			<img
				src="/templates/{t.slug}/thumbnail.png"
				alt="First page of {t.name}"
				class="mx-auto block w-full max-w-md bg-white sm:hidden"
			/>
		</div>
		<div class="lg:pt-4">
			<div class="flex flex-wrap gap-1.5">
				<Badge variant="secondary">{t.category}</Badge>
				<Badge variant="outline">{t.compiler}</Badge>
				<Badge variant="outline">{t.pages} {t.pages === 1 ? 'page' : 'pages'}</Badge>
			</div>
			<h1 class="mt-4 text-3xl font-semibold tracking-tight sm:text-4xl">{t.name}</h1>
			<p class="text-muted-foreground mt-3 text-lg">{t.description}</p>
			<div class="mt-6 flex flex-wrap gap-3">
				<Button size="lg" href={useTemplateUrl(t.slug)}>Use this template</Button>
				<Button size="lg" variant="outline" href="/templates/{t.slug}/preview.pdf" target="_blank">
					Download the PDF
				</Button>
			</div>
			<h2 class="mt-10 text-sm font-medium">What's inside</h2>
			<ul class="text-muted-foreground mt-2 grid gap-1.5 text-sm">
				{#each t.files as file (file)}
					<li class="flex items-center gap-2">
						<FileTextIcon class="size-4 shrink-0" />
						<code>{file}</code>
					</li>
				{/each}
			</ul>
			{#if data.others.length}
				<h2 class="mt-10 text-sm font-medium">More templates</h2>
				<ul class="mt-2 flex flex-wrap gap-2">
					{#each data.others as other (other.slug)}
						<li>
							<a
								href="/templates/{other.slug}"
								class="hover:bg-accent inline-block rounded-md border px-3 py-1.5 text-sm"
							>
								{other.name}
							</a>
						</li>
					{/each}
				</ul>
			{/if}
		</div>
	</div>
</section>
