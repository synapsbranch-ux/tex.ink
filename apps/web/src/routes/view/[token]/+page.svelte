<script lang="ts">
	import { page } from '$app/state';
	import type { Schema } from '@texink/api-client';
	import {
		Badge,
		Button,
		Card,
		CardDescription,
		CardHeader,
		CardTitle,
		Skeleton,
		Tabs,
		TabsList,
		TabsTrigger
	} from '@texink/ui';
	import { MediaQuery } from 'svelte/reactivity';

	import PdfViewer from '#lib/editor/pdf-viewer.svelte';
	import { pathIndex } from '#lib/editor/tree.ts';
	import { message, session } from '#lib/session.svelte.ts';
	import Select from '#lib/ui/select.svelte';

	const token = $derived(page.params.token ?? '');
	let project = $state<Schema<'PublicProject'> | null>(null);
	let problem = $state<string | null>(null);
	let openId = $state<string | null>(null);
	let content = $state<Schema<'EntryContent'> | null>(null);
	let loadingFile = $state(false);
	let pane = $state<'source' | 'pdf'>('source');
	const wide = new MediaQuery('min-width: 1024px');

	const paths = $derived(
		project ? [...pathIndex(project.files)].filter(([, e]) => e.kind !== 'folder') : []
	);
	const lines = $derived(content?.kind === 'doc' ? content.text.split('\n') : []);

	$effect(() => {
		void session.start().then(async () => {
			try {
				const { data } = await session.api.GET('/api/v1/public/{token}', {
					params: { path: { token } }
				});
				project = data ?? null;
				if (project) {
					openId =
						project.main_document_id ?? project.files.find((f) => f.kind === 'doc')?.id ?? null;
					if (!project.pdf_url) pane = 'source';
				}
			} catch {
				problem = 'The owner turned this page off or replaced its link.';
			}
		});
	});

	$effect(() => {
		const id = openId;
		if (!id || !project) return;
		loadingFile = true;
		session.api
			.GET('/api/v1/public/{token}/files/{entry}', { params: { path: { token, entry: id } } })
			.then(({ data }) => (content = data ?? null))
			.catch((e) => (content = { kind: 'doc', text: message(e) }))
			.finally(() => (loadingFile = false));
	});
</script>

<svelte:head><title>{project ? `${project.name} · TexInk` : 'TexInk'}</title></svelte:head>

{#if problem}
	<main class="flex min-h-[80dvh] items-center justify-center px-4">
		<Card class="w-full max-w-md">
			<CardHeader>
				<CardTitle><h1>This page is not available</h1></CardTitle>
				<CardDescription>{problem}</CardDescription>
			</CardHeader>
		</Card>
	</main>
{:else}
	<div class="flex h-dvh min-h-0 flex-col" data-testid="public-view">
		<header class="flex h-12 shrink-0 items-center gap-2 border-b px-3">
			<a href="/" class="flex size-8 shrink-0 items-center justify-center" aria-label="TexInk">
				<img src="/favicon.svg" alt="" class="size-6" />
			</a>
			{#if project}
				<div class="min-w-0">
					<h1 class="truncate text-sm leading-tight font-semibold">{project.name}</h1>
					<p class="text-muted-foreground truncate text-xs leading-tight">
						by {project.owner_name}
					</p>
				</div>
				<Badge variant="secondary" class="hidden sm:inline-flex">Read-only</Badge>
			{:else}
				<Skeleton class="h-5 w-40" />
			{/if}
			<div class="ml-auto">
				{#if session.status === 'signed-in'}
					<Button variant="ghost" size="sm" href="/projects">Your projects</Button>
				{:else}
					<Button variant="ghost" size="sm" onclick={() => session.signIn('/projects')}>
						Sign in
					</Button>
				{/if}
			</div>
		</header>

		{#if project}
			{#if !wide.current}
				<div class="flex items-center gap-2 border-b px-3 py-2">
					<Tabs bind:value={pane}>
						<TabsList>
							<TabsTrigger value="source">Source</TabsTrigger>
							<TabsTrigger value="pdf" disabled={!project.pdf_url}>PDF</TabsTrigger>
						</TabsList>
					</Tabs>
				</div>
			{/if}
			<div class="grid min-h-0 flex-1 lg:grid-cols-2">
				{#if wide.current || pane === 'source'}
					<section class="flex min-h-0 flex-col border-r" aria-label="Source">
						<div class="flex items-center gap-2 border-b px-3 py-2">
							<Select
								size="sm"
								aria-label="File"
								class="max-w-full min-w-48"
								value={openId ?? ''}
								onchange={(e) => (openId = e.currentTarget.value)}
								data-testid="public-file"
							>
								{#each paths as [path, entry] (entry.id)}
									<option value={entry.id}>{path}</option>
								{/each}
							</Select>
						</div>
						<div class="min-h-0 flex-1 overflow-auto" aria-busy={loadingFile}>
							{#if content?.kind === 'doc'}
								<pre class="py-2 font-mono text-[13px] leading-5" data-testid="public-source"><code
										>{#each lines as line, i (i)}<span class="flex"
												><span
													class="text-muted-foreground w-12 shrink-0 pr-3 text-right select-none"
													>{i + 1}</span
												><span class="pr-4 whitespace-pre-wrap">{line || ' '}</span></span
											>{/each}</code
									></pre>
							{:else if content?.kind === 'file'}
								<div class="flex flex-col items-center gap-3 p-6">
									{#if content.content_type.startsWith('image/')}
										<img src={content.url} alt="" class="max-h-[60dvh] max-w-full rounded border" />
									{/if}
									<Button variant="outline" size="sm" href={content.url}>Download</Button>
								</div>
							{/if}
						</div>
					</section>
				{/if}
				{#if wide.current || pane === 'pdf'}
					<section class="bg-muted/40 min-h-0" aria-label="PDF">
						{#if project.pdf_url}
							<PdfViewer url={project.pdf_url} highlight={[]} />
						{:else}
							<p class="text-muted-foreground p-6 text-center text-sm">
								This project has not been compiled yet.
							</p>
						{/if}
					</section>
				{/if}
			</div>
		{/if}
	</div>
{/if}
