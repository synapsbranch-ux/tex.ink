<script lang="ts">
	import ArrowLeftIcon from '@lucide/svelte/icons/arrow-left';
	import ExternalLinkIcon from '@lucide/svelte/icons/external-link';
	import type { Schema } from '@texink/api-client';
	import {
		Alert,
		AlertDescription,
		Badge,
		Button,
		cn,
		Dialog,
		DialogContent,
		DialogDescription,
		DialogHeader,
		DialogTitle,
		Input,
		Label,
		Skeleton
	} from '@texink/ui';

	import { message, session } from '#lib/session.svelte.ts';

	type Template = Schema<'TemplateInfo'>;
	type Project = Schema<'Project'>;

	// Starting a project from the template gallery: pick a template, check
	// its preview, name the project, create.

	interface Props {
		open: boolean;
		/** Template to show first, from a `?template=` link. */
		initial?: string | null;
		workspace?: string;
		onCreated: (project: Project) => void;
	}

	let { open = $bindable(), initial = null, workspace = '', onCreated }: Props = $props();

	let templates = $state<Template[] | null>(null);
	let loadError = $state<string | null>(null);
	let category = $state('All');
	let chosen = $state<Template | null>(null);
	let name = $state('');
	let busy = $state(false);
	let error = $state<string | null>(null);

	const categories = $derived(['All', ...new Set((templates ?? []).map((t) => t.category))]);
	const shown = $derived(
		(templates ?? []).filter((t) => category === 'All' || t.category === category)
	);

	$effect(() => {
		if (!open || templates) return;
		session.api
			.GET('/api/v1/templates')
			.then(({ data }) => {
				templates = data ?? [];
				const first = templates.find((t) => t.slug === initial);
				if (first) choose(first);
			})
			.catch((e: unknown) => (loadError = message(e)));
	});

	$effect(() => {
		if (open) return;
		chosen = null;
		error = null;
	});

	function choose(template: Template) {
		chosen = template;
		name = template.name;
		error = null;
	}

	async function create(event: SubmitEvent) {
		event.preventDefault();
		if (!chosen || !name.trim()) return;
		busy = true;
		error = null;
		try {
			const { data } = await session.api.POST('/api/v1/projects', {
				body: { name: name.trim(), template: chosen.slug, workspace_id: workspace || null }
			});
			if (data) {
				open = false;
				onCreated(data);
			}
		} catch (e) {
			error = message(e);
		} finally {
			busy = false;
		}
	}
</script>

<Dialog bind:open>
	<DialogContent class="flex max-h-[90dvh] flex-col gap-0 p-0 sm:max-w-4xl">
		<DialogHeader class="border-b px-5 py-4">
			<DialogTitle>{chosen ? chosen.name : 'Start from a template'}</DialogTitle>
			<DialogDescription>
				{chosen ? chosen.description : 'Every template compiles as is. Pick one and make it yours.'}
			</DialogDescription>
		</DialogHeader>

		{#if loadError}
			<div class="p-5">
				<Alert variant="destructive">
					<AlertDescription>The templates could not be loaded: {loadError}</AlertDescription>
				</Alert>
			</div>
		{:else if chosen}
			<form
				class="grid min-h-0 flex-1 gap-5 overflow-y-auto p-5 sm:grid-cols-[1fr_16rem]"
				onsubmit={create}
			>
				<div class="bg-muted/50 flex items-start justify-center rounded-md border p-3">
					<img
						src={chosen.thumbnail_url}
						alt="First page of {chosen.name}"
						class="max-h-[60dvh] w-auto rounded-sm bg-white shadow-sm"
						data-testid="template-preview"
					/>
				</div>
				<div class="flex flex-col gap-4">
					<div class="flex flex-wrap gap-1.5">
						<Badge variant="secondary">{chosen.category}</Badge>
						<Badge variant="outline">{chosen.compiler}</Badge>
						<Badge variant="outline">
							{chosen.pages}
							{chosen.pages === 1 ? 'page' : 'pages'}
						</Badge>
					</div>
					<a
						href={chosen.preview_url}
						target="_blank"
						rel="noopener"
						class="text-primary inline-flex items-center gap-1.5 text-sm hover:underline"
					>
						<ExternalLinkIcon class="size-3.5" /> Open the full PDF
					</a>
					<div class="grid gap-1.5">
						<Label for="template-project-name">Project name</Label>
						<Input id="template-project-name" bind:value={name} maxlength={255} required />
					</div>
					{#if error}
						<Alert variant="destructive">
							<AlertDescription>{error}</AlertDescription>
						</Alert>
					{/if}
					<div class="mt-auto flex gap-2">
						<Button type="button" variant="outline" onclick={() => (chosen = null)}>
							<ArrowLeftIcon /> Back
						</Button>
						<Button type="submit" class="flex-1" disabled={busy || !name.trim()}>
							{busy ? 'Creating…' : 'Create project'}
						</Button>
					</div>
				</div>
			</form>
		{:else}
			<div class="flex flex-wrap gap-1.5 border-b px-5 py-3" role="group" aria-label="Category">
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
			<div class="min-h-0 flex-1 overflow-y-auto p-5">
				<ul class="grid grid-cols-2 gap-4 sm:grid-cols-3 lg:grid-cols-4" aria-label="Templates">
					{#if !templates}
						{#each [1, 2, 3, 4] as i (i)}
							<li><Skeleton class="aspect-[3/4] w-full" /></li>
						{/each}
					{:else}
						{#each shown as t (t.slug)}
							<li>
								<button
									type="button"
									class={cn(
										'group hover:border-primary/60 focus-visible:ring-ring flex w-full flex-col overflow-hidden rounded-md border text-left transition-colors',
										'focus-visible:ring-2 focus-visible:outline-none'
									)}
									onclick={() => choose(t)}
									data-testid="template-card"
								>
									<span class="bg-muted/50 relative block aspect-[3/4] border-b">
										<img
											src={t.thumbnail_url}
											alt=""
											loading="lazy"
											class="absolute inset-0 m-auto max-h-[calc(100%-1rem)] max-w-[calc(100%-1rem)] rounded-sm bg-white shadow-sm"
										/>
									</span>
									<span class="grid gap-0.5 p-2.5">
										<span class="text-sm font-medium">{t.name}</span>
										<span class="text-muted-foreground line-clamp-2 text-xs">{t.description}</span>
									</span>
								</button>
							</li>
						{/each}
					{/if}
				</ul>
			</div>
		{/if}
	</DialogContent>
</Dialog>
