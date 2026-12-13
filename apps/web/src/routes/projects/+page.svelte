<script lang="ts">
	import FilePlusIcon from '@lucide/svelte/icons/file-plus';
	import FolderArchiveIcon from '@lucide/svelte/icons/folder-archive';
	import LayoutTemplateIcon from '@lucide/svelte/icons/layout-template';
	import PlusIcon from '@lucide/svelte/icons/plus';
	import SearchIcon from '@lucide/svelte/icons/search';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import type { Schema } from '@texink/api-client';
	import {
		Alert,
		AlertDescription,
		Badge,
		Button,
		Dialog,
		DialogContent,
		DialogFooter,
		DialogHeader,
		DialogTitle,
		DropdownMenu,
		DropdownMenuContent,
		DropdownMenuItem,
		DropdownMenuTrigger,
		Input,
		Label,
		Skeleton,
		Tabs,
		TabsList,
		TabsTrigger
	} from '@texink/ui';

	import Invitations from '#lib/dashboard/invitations.svelte';
	import ProjectActions, { type Action } from '#lib/dashboard/project-actions.svelte';
	import TemplateGallery from '#lib/dashboard/template-gallery.svelte';
	import { downloadProject, importZip } from '#lib/files.ts';
	import { formatRelative } from '#lib/format.ts';
	import { message, session } from '#lib/session.svelte.ts';
	import ConfirmDialog from '#lib/ui/confirm-dialog.svelte';
	import NameDialog from '#lib/ui/name-dialog.svelte';
	import Select from '#lib/ui/select.svelte';

	type Project = Schema<'Project'>;
	type View = Schema<'View'>;
	type Sort = Schema<'Sort'>;

	const VIEWS: { value: View; label: string }[] = [
		{ value: 'all', label: 'All' },
		{ value: 'owned', label: 'Owned by me' },
		{ value: 'shared', label: 'Shared with me' },
		{ value: 'archived', label: 'Archived' },
		{ value: 'trash', label: 'Trash' }
	];
	const SORTS: { value: string; label: string }[] = [
		{ value: 'last_activity:desc', label: 'Last activity' },
		{ value: 'name:asc', label: 'Name' },
		{ value: 'created:desc', label: 'Newest' },
		{ value: 'owner:asc', label: 'Owner' }
	];

	const params = $derived(page.url.searchParams);
	const view = $derived((params.get('view') as View | null) ?? 'all');
	const workspace = $derived(params.get('workspace') ?? '');
	const sort = $derived(params.get('sort') ?? 'last_activity:desc');
	let query = $state(page.url.searchParams.get('q') ?? '');

	let projects = $state<Project[] | null>(null);
	let workspaces = $state<Schema<'Workspace'>[]>([]);
	let loadError = $state<string | null>(null);
	let notice = $state<string | null>(null);

	function setParam(key: string, value: string, fallback = '') {
		const url = new URL(page.url.href);
		if (value && value !== fallback) url.searchParams.set(key, value);
		else url.searchParams.delete(key);
		void goto(url, { replace: true, reset: false });
	}

	async function load() {
		const [field, order] = sort.split(':') as [Sort, 'asc' | 'desc'];
		try {
			const { data } = await session.api.GET('/api/v1/projects', {
				params: {
					query: {
						view,
						sort: field,
						order,
						q: params.get('q') || undefined,
						workspace: workspace || undefined
					}
				}
			});
			projects = data ?? [];
			loadError = null;
		} catch (error) {
			loadError = message(error);
		}
	}

	$effect(() => {
		void [view, workspace, sort, params.get('q')];
		void load();
	});

	$effect(() => {
		session.api
			.GET('/api/v1/workspaces')
			.then(({ data }) => (workspaces = data ?? []))
			.catch(() => (workspaces = []));
	});

	// Search as the user types, without a request per key.
	let searchTimer: ReturnType<typeof setTimeout> | undefined;
	function onSearch() {
		clearTimeout(searchTimer);
		searchTimer = setTimeout(() => setParam('q', query.trim()), 250);
	}

	// Dialog state.
	let createOpen = $state(false);
	// `?template=<slug>` (from the landing site) opens the gallery on it.
	const linkedTemplate = page.url.searchParams.get('template');
	let galleryOpen = $state(linkedTemplate !== null);
	let renameTarget = $state<Project | null>(null);
	let renameOpen = $state(false);
	let copyOpen = $state(false);
	let confirm = $state<{ action: Action; project: Project } | null>(null);
	let confirmOpen = $state(false);
	let moveTarget = $state<Project | null>(null);
	let moveOpen = $state(false);
	let moveTo = $state('');
	let importing = $state(false);
	let zipInput = $state<HTMLInputElement | null>(null);

	function open(project: Project) {
		void goto(`/project/${project.id}`);
	}

	async function create(name: string) {
		const { data } = await session.api.POST('/api/v1/projects', {
			body: { name, workspace_id: workspace || null }
		});
		if (data) open(data);
	}

	async function onZipChosen(event: Event) {
		const input = event.currentTarget as HTMLInputElement;
		const file = input.files?.[0];
		input.value = '';
		if (!file) return;
		importing = true;
		notice = null;
		try {
			open(await importZip(session.api, file));
		} catch (error) {
			notice = `The archive could not be imported: ${message(error)}`;
		} finally {
			importing = false;
		}
	}

	async function run(action: Action, project: Project) {
		const path = { params: { path: { id: project.id } } };
		const api = session.api;
		notice = null;
		switch (action) {
			case 'rename':
				renameTarget = project;
				renameOpen = true;
				return;
			case 'copy':
				renameTarget = project;
				copyOpen = true;
				return;
			case 'move':
				moveTarget = project;
				moveTo = workspaces.find((w) => w.id !== project.workspace_id)?.id ?? '';
				moveOpen = true;
				return;
			case 'delete':
			case 'leave':
				confirm = { action, project };
				confirmOpen = true;
				return;
		}
		try {
			if (action === 'download') {
				await downloadProject(api, project.id, project.name);
				return;
			}
			if (action === 'archive') await api.POST('/api/v1/projects/{id}/archive', path);
			if (action === 'unarchive') await api.DELETE('/api/v1/projects/{id}/archive', path);
			if (action === 'trash') await api.POST('/api/v1/projects/{id}/trash', path);
			if (action === 'restore') await api.DELETE('/api/v1/projects/{id}/trash', path);
			await load();
		} catch (error) {
			notice = message(error);
		}
	}

	async function confirmed() {
		if (!confirm) return;
		const path = { params: { path: { id: confirm.project.id } } };
		if (confirm.action === 'delete') await session.api.DELETE('/api/v1/projects/{id}', path);
		if (confirm.action === 'leave') await session.api.POST('/api/v1/projects/{id}/leave', path);
		await load();
	}

	async function move(event: SubmitEvent) {
		event.preventDefault();
		if (!moveTarget || !moveTo) return;
		try {
			await session.api.POST('/api/v1/projects/{id}/move', {
				params: { path: { id: moveTarget.id } },
				body: { workspace_id: moveTo }
			});
			moveOpen = false;
			await load();
		} catch (error) {
			notice = message(error);
			moveOpen = false;
		}
	}

	const emptyText: Record<View, string> = {
		all: 'No projects yet. Create one to start writing.',
		owned: 'You do not own any projects yet.',
		shared: 'Nobody has shared a project with you yet.',
		archived: 'No archived projects.',
		trash: 'The trash is empty.'
	};
</script>

<svelte:head><title>Projects · TexInk</title></svelte:head>

<div class="mx-auto flex max-w-6xl flex-col gap-6 px-4 py-8">
	<div class="flex flex-wrap items-center justify-between gap-4">
		<h1 class="text-2xl font-semibold tracking-tight">Projects</h1>
		<DropdownMenu>
			<DropdownMenuTrigger>
				{#snippet child({ props })}
					<Button {...props} disabled={importing}>
						<PlusIcon />
						{importing ? 'Importing…' : 'New project'}
					</Button>
				{/snippet}
			</DropdownMenuTrigger>
			<DropdownMenuContent align="end" class="w-56">
				<DropdownMenuItem onSelect={() => (createOpen = true)}>
					<FilePlusIcon /> Blank project
				</DropdownMenuItem>
				<DropdownMenuItem onSelect={() => (galleryOpen = true)}>
					<LayoutTemplateIcon /> From a template
				</DropdownMenuItem>
				<DropdownMenuItem onSelect={() => zipInput?.click()}>
					<FolderArchiveIcon /> Upload a zip
				</DropdownMenuItem>
			</DropdownMenuContent>
		</DropdownMenu>
		<input
			bind:this={zipInput}
			type="file"
			accept=".zip,application/zip"
			class="hidden"
			onchange={onZipChosen}
			data-testid="zip-input"
		/>
	</div>

	<Invitations />

	<div class="flex flex-wrap items-center gap-3">
		<Tabs
			value={view}
			onValueChange={(value) => setParam('view', value, 'all')}
			class="no-scrollbar max-w-full overflow-x-auto"
		>
			<TabsList>
				{#each VIEWS as item (item.value)}
					<TabsTrigger value={item.value}>{item.label}</TabsTrigger>
				{/each}
			</TabsList>
		</Tabs>
		<div class="flex w-full flex-wrap items-center gap-2 sm:ml-auto sm:w-auto">
			{#if workspaces.length > 1}
				<Select
					aria-label="Workspace"
					value={workspace}
					onchange={(e) => setParam('workspace', e.currentTarget.value)}
				>
					<option value="">All workspaces</option>
					{#each workspaces as w (w.id)}
						<option value={w.id}>{w.name}</option>
					{/each}
				</Select>
			{/if}
			<Select
				aria-label="Sort by"
				value={sort}
				onchange={(e) => setParam('sort', e.currentTarget.value, 'last_activity:desc')}
			>
				{#each SORTS as item (item.value)}
					<option value={item.value}>{item.label}</option>
				{/each}
			</Select>
			<div class="relative min-w-40 flex-1 sm:flex-none">
				<SearchIcon
					class="text-muted-foreground pointer-events-none absolute top-2.5 left-2.5 size-4"
				/>
				<Input
					type="search"
					placeholder="Search by name"
					aria-label="Search projects by name"
					class="w-full pl-8 sm:w-56"
					bind:value={query}
					oninput={onSearch}
				/>
			</div>
		</div>
	</div>

	{#if notice}
		<Alert variant="destructive"><AlertDescription>{notice}</AlertDescription></Alert>
	{/if}

	{#if loadError}
		<Alert variant="destructive">
			<AlertDescription>Projects could not be loaded: {loadError}</AlertDescription>
		</Alert>
	{:else if projects === null}
		<div class="flex flex-col gap-2" aria-busy="true">
			{#each [1, 2, 3] as row (row)}<Skeleton class="h-12 w-full" />{/each}
		</div>
	{:else if projects.length === 0}
		<p class="text-muted-foreground rounded-lg border border-dashed p-10 text-center text-sm">
			{params.get('q') ? 'No project matches this search.' : emptyText[view]}
		</p>
	{:else}
		<div class="overflow-hidden rounded-lg border">
			<table class="w-full text-sm">
				<thead class="bg-muted/50 text-muted-foreground text-left">
					<tr>
						<th class="px-4 py-2 font-medium">Name</th>
						<th class="hidden px-4 py-2 font-medium sm:table-cell">Owner</th>
						<th class="hidden px-4 py-2 font-medium md:table-cell">Last activity</th>
						<th class="w-12"><span class="sr-only">Actions</span></th>
					</tr>
				</thead>
				<tbody>
					{#each projects as project (project.id)}
						<tr class="hover:bg-muted/30 border-t">
							<td class="px-4 py-2">
								<div class="flex items-center gap-2">
									{#if project.trashed}
										<span class="font-medium">{project.name}</span>
									{:else}
										<a href={`/project/${project.id}`} class="font-medium hover:underline">
											{project.name}
										</a>
									{/if}
									{#if project.role !== 'owner'}
										<Badge variant="secondary">{project.role}</Badge>
									{/if}
								</div>
								<div class="text-muted-foreground text-xs md:hidden">
									{formatRelative(project.last_activity_at)}
								</div>
							</td>
							<td class="text-muted-foreground hidden px-4 py-2 sm:table-cell">
								{project.role === 'owner' ? 'You' : project.owner.display_name}
							</td>
							<td class="text-muted-foreground hidden px-4 py-2 md:table-cell">
								{formatRelative(project.last_activity_at)}
							</td>
							<td class="px-2 py-1 text-right">
								<ProjectActions {project} canMove={workspaces.length > 1} onAction={run} />
							</td>
						</tr>
					{/each}
				</tbody>
			</table>
		</div>
	{/if}
</div>

<TemplateGallery bind:open={galleryOpen} initial={linkedTemplate} {workspace} onCreated={open} />
<NameDialog
	bind:open={createOpen}
	title="New project"
	submitLabel="Create"
	initial="Untitled project"
	onSubmit={create}
/>
<NameDialog
	bind:open={renameOpen}
	title="Rename project"
	submitLabel="Rename"
	initial={renameTarget?.name ?? ''}
	onSubmit={async (name) => {
		if (!renameTarget) return;
		await session.api.PATCH('/api/v1/projects/{id}', {
			params: { path: { id: renameTarget.id } },
			body: { name }
		});
		await load();
	}}
/>
<NameDialog
	bind:open={copyOpen}
	title="Make a copy"
	description="The copy has the same files and settings, and you own it."
	submitLabel="Copy"
	initial={renameTarget ? `${renameTarget.name} (copy)` : ''}
	onSubmit={async (name) => {
		if (!renameTarget) return;
		await session.api.POST('/api/v1/projects/{id}/copy', {
			params: { path: { id: renameTarget.id } },
			body: { name }
		});
		await load();
	}}
/>
<ConfirmDialog
	bind:open={confirmOpen}
	title={confirm?.action === 'delete' ? 'Delete forever?' : 'Leave this project?'}
	description={confirm?.action === 'delete'
		? `“${confirm.project.name}” and its files, history and comments are deleted for every member. This cannot be undone.`
		: `You lose access to “${confirm?.project.name}” until its owner invites you again.`}
	confirmLabel={confirm?.action === 'delete' ? 'Delete forever' : 'Leave'}
	destructive
	onConfirm={confirmed}
/>
<Dialog bind:open={moveOpen}>
	<DialogContent>
		<form class="grid gap-4" onsubmit={move}>
			<DialogHeader><DialogTitle>Move to another workspace</DialogTitle></DialogHeader>
			<div class="grid gap-2">
				<Label for="move-workspace">Workspace</Label>
				<Select id="move-workspace" bind:value={moveTo}>
					{#each workspaces.filter((w) => w.id !== moveTarget?.workspace_id) as w (w.id)}
						<option value={w.id}>{w.name}</option>
					{/each}
				</Select>
			</div>
			<DialogFooter>
				<Button variant="outline" onclick={() => (moveOpen = false)}>Cancel</Button>
				<Button type="submit" disabled={!moveTo}>Move</Button>
			</DialogFooter>
		</form>
	</DialogContent>
</Dialog>
