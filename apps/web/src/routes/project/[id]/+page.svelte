<script lang="ts">
	import ArrowLeftIcon from '@lucide/svelte/icons/arrow-left';
	import { page } from '$app/state';
	import type { Schema } from '@texink/api-client';
	import {
		Alert,
		AlertDescription,
		Badge,
		Button,
		Card,
		CardContent,
		CardDescription,
		CardHeader,
		CardTitle,
		Label,
		Skeleton
	} from '@texink/ui';

	import { formatBytes } from '#lib/format.ts';
	import { message, session } from '#lib/session.svelte.ts';
	import Select from '#lib/ui/select.svelte';

	// The project page. The editor (three columns, PDF panel) arrives with
	// the editor package; until then this page shows the project's files
	// and settings.

	const id = $derived(page.params.id ?? '');
	let project = $state<Schema<'Project'> | null>(null);
	let files = $state<Schema<'FileEntry'>[]>([]);
	let error = $state<string | null>(null);
	let saved = $state<string | null>(null);

	$effect(() => {
		const projectId = id;
		Promise.all([
			session.api.GET('/api/v1/projects/{id}', { params: { path: { id: projectId } } }),
			session.api.GET('/api/v1/projects/{id}/files', { params: { path: { id: projectId } } })
		])
			.then(([p, f]) => {
				project = p.data ?? null;
				files = f.data ?? [];
			})
			.catch((e) => (error = message(e)));
	});

	/** Full path of each entry, for display and the main document choice. */
	const paths = $derived.by(() => {
		const byId = new Map(files.map((f) => [f.id, f]));
		const pathOf = (entry: Schema<'FileEntry'>): string => {
			const parent = entry.parent_id ? byId.get(entry.parent_id) : undefined;
			return parent ? `${pathOf(parent)}/${entry.name}` : entry.name;
		};
		return files
			.map((entry) => ({ entry, path: pathOf(entry) }))
			.sort((a, b) => a.path.localeCompare(b.path));
	});

	const owner = $derived(project?.role === 'owner');

	async function update(body: Schema<'UpdateProject'>) {
		saved = null;
		try {
			const { data } = await session.api.PATCH('/api/v1/projects/{id}', {
				params: { path: { id } },
				body
			});
			if (data) project = data;
			saved = 'Settings saved.';
		} catch (e) {
			error = message(e);
		}
	}
</script>

<svelte:head><title>{project?.name ?? 'Project'} · TexInk</title></svelte:head>

<div class="mx-auto flex max-w-5xl flex-col gap-6 px-4 py-8">
	<div class="flex items-center gap-3">
		<Button variant="ghost" size="icon" href="/projects" aria-label="Back to projects">
			<ArrowLeftIcon />
		</Button>
		{#if project}
			<h1 class="text-2xl font-semibold tracking-tight">{project.name}</h1>
			<Badge variant="secondary">{project.role}</Badge>
		{:else}
			<Skeleton class="h-8 w-64" />
		{/if}
	</div>

	{#if error}
		<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
	{/if}

	{#if project}
		<div class="grid gap-6 md:grid-cols-[1fr_20rem]">
			<Card>
				<CardHeader>
					<CardTitle>Files</CardTitle>
					<CardDescription>{files.length} entries</CardDescription>
				</CardHeader>
				<CardContent>
					<ul class="divide-y text-sm">
						{#each paths as { entry, path } (entry.id)}
							<li class="flex items-center justify-between py-1.5">
								<span class={entry.kind === 'folder' ? 'font-medium' : ''}>
									{path}{entry.kind === 'folder' ? '/' : ''}
								</span>
								{#if entry.kind !== 'folder'}
									<span class="text-muted-foreground text-xs">{formatBytes(entry.size)}</span>
								{/if}
							</li>
						{/each}
					</ul>
				</CardContent>
			</Card>
			<Card>
				<CardHeader>
					<CardTitle>Settings</CardTitle>
					{#if !owner}<CardDescription>Only the owner can change these.</CardDescription>{/if}
				</CardHeader>
				<CardContent class="grid gap-4">
					<div class="grid gap-2">
						<Label for="main-document">Main document</Label>
						<Select
							id="main-document"
							disabled={!owner}
							value={project.main_document_id ?? ''}
							onchange={(e) => update({ main_document_id: e.currentTarget.value || null })}
						>
							<option value="" disabled>Choose a document</option>
							{#each paths.filter((p) => p.entry.kind === 'doc') as { entry, path } (entry.id)}
								<option value={entry.id}>{path}</option>
							{/each}
						</Select>
					</div>
					<div class="grid gap-2">
						<Label for="compiler">Compiler</Label>
						<Select
							id="compiler"
							disabled={!owner}
							value={project.compiler}
							onchange={(e) =>
								update({ compiler: e.currentTarget.value as Schema<'CompilerName'> })}
						>
							<option value="pdflatex">pdfLaTeX</option>
							<option value="xelatex">XeLaTeX</option>
							<option value="lualatex">LuaLaTeX</option>
							<option value="latex">LaTeX</option>
						</Select>
					</div>
					<div class="grid gap-2">
						<Label for="spellcheck">Spellcheck language</Label>
						<Select
							id="spellcheck"
							disabled={!owner}
							value={project.spellcheck_language}
							onchange={(e) => update({ spellcheck_language: e.currentTarget.value })}
						>
							<option value="en">English</option>
							<option value="fr">French</option>
						</Select>
					</div>
					{#if saved}<p class="text-muted-foreground text-sm" role="status">{saved}</p>{/if}
				</CardContent>
			</Card>
		</div>
	{/if}
</div>
