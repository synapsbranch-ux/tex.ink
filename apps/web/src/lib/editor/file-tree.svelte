<script lang="ts">
	import PanelHeader from './panel-header.svelte';
	import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
	import EllipsisIcon from '@lucide/svelte/icons/ellipsis';
	import FileIcon from '@lucide/svelte/icons/file';
	import FilePlusIcon from '@lucide/svelte/icons/file-plus';
	import FileTextIcon from '@lucide/svelte/icons/file-text';
	import FolderIcon from '@lucide/svelte/icons/folder';
	import FolderPlusIcon from '@lucide/svelte/icons/folder-plus';
	import UploadIcon from '@lucide/svelte/icons/upload';
	import {
		Button,
		DropdownMenu,
		DropdownMenuContent,
		DropdownMenuItem,
		DropdownMenuSeparator,
		DropdownMenuTrigger
	} from '@texink/ui';
	import { SvelteSet } from 'svelte/reactivity';

	import ConfirmDialog from '#lib/ui/confirm-dialog.svelte';
	import NameDialog from '#lib/ui/name-dialog.svelte';

	import { buildTree, type FileEntry, isInside, targetFolder, visibleNodes } from './tree.ts';
	import type { Workspace } from './workspace.svelte.ts';

	let {
		workspace,
		onhide,
		compact = false
	}: { workspace: Workspace; onhide?: () => void; compact?: boolean } = $props();

	const expanded = new SvelteSet<string>();
	const tree = $derived(buildTree(workspace.files));
	const rows = $derived(visibleNodes(tree, expanded));
	const editable = $derived(workspace.role !== 'viewer' && workspace.role !== 'reviewer');

	let creating = $state<'doc' | 'folder' | null>(null);
	let renaming = $state<FileEntry | null>(null);
	let deleting = $state<FileEntry | null>(null);
	let dropTarget = $state<string | null | undefined>(undefined);
	let dragged: string | null = null;
	let uploadInput = $state<HTMLInputElement | null>(null);

	// Open the folders that hold the open file.
	$effect(() => {
		let cur = workspace.openEntry?.parent_id;
		while (cur) {
			if (!expanded.has(cur)) expanded.add(cur);
			cur = workspace.files.find((f) => f.id === cur)?.parent_id;
		}
	});

	function click(entry: FileEntry) {
		if (entry.kind === 'folder') {
			if (expanded.has(entry.id)) expanded.delete(entry.id);
			else expanded.add(entry.id);
		}
		workspace.open(entry.id);
	}

	function keydown(event: KeyboardEvent, index: number) {
		const row = rows[index];
		if (!row) return;
		const focus = (i: number) =>
			document
				.querySelector<HTMLElement>(
					`[data-tree-row="${Math.max(0, Math.min(rows.length - 1, i))}"]`
				)
				?.focus();
		if (event.key === 'ArrowDown') focus(index + 1);
		else if (event.key === 'ArrowUp') focus(index - 1);
		else if (event.key === 'ArrowRight' && row.entry.kind === 'folder') expanded.add(row.entry.id);
		else if (event.key === 'ArrowLeft' && row.entry.kind === 'folder')
			expanded.delete(row.entry.id);
		else if (event.key === 'Enter') click(row.entry);
		else if (event.key === 'F2' && editable) renaming = row.entry;
		else if (event.key === 'Delete' && editable) deleting = row.entry;
		else return;
		event.preventDefault();
	}

	function dragStart(event: DragEvent, entry: FileEntry) {
		dragged = entry.id;
		event.dataTransfer?.setData('application/x-texink-entry', entry.id);
		if (event.dataTransfer) event.dataTransfer.effectAllowed = 'move';
	}

	function canDrop(folder: string | null): boolean {
		if (!dragged) return true; // Files from the desktop.
		const entry = workspace.files.find((f) => f.id === dragged);
		if (!entry || (entry.parent_id ?? null) === folder) return false;
		return !(
			entry.kind === 'folder' &&
			folder !== null &&
			isInside(workspace.files, folder, entry.id)
		);
	}

	function dragOver(event: DragEvent, folder: string | null) {
		if (!editable || !canDrop(folder)) return;
		event.preventDefault();
		event.stopPropagation();
		dropTarget = folder;
	}

	async function drop(event: DragEvent, folder: string | null) {
		event.preventDefault();
		event.stopPropagation();
		dropTarget = undefined;
		const id = event.dataTransfer?.getData('application/x-texink-entry');
		dragged = null;
		if (!editable) return;
		if (id) {
			if (canDropId(id, folder)) await workspace.move(id, folder);
		} else if (event.dataTransfer?.files.length) {
			await workspace.upload(event.dataTransfer.files, folder);
		}
		if (folder) expanded.add(folder);
	}

	function canDropId(id: string, folder: string | null) {
		dragged = id;
		const ok = canDrop(folder);
		dragged = null;
		return ok;
	}

	const folderOf = (entry: FileEntry) =>
		entry.kind === 'folder' ? entry.id : (entry.parent_id ?? null);
</script>

<div class="flex h-full min-h-0 flex-col" data-testid="file-tree">
	<PanelHeader title="Files" {onhide} {compact}>
		{#if editable}
			<Button
				variant="ghost"
				size="icon-sm"
				aria-label="New file"
				onclick={() => (creating = 'doc')}
			>
				<FilePlusIcon />
			</Button>
			<Button
				variant="ghost"
				size="icon-sm"
				aria-label="New folder"
				onclick={() => (creating = 'folder')}
			>
				<FolderPlusIcon />
			</Button>
			<Button
				variant="ghost"
				size="icon-sm"
				aria-label="Upload files"
				onclick={() => uploadInput?.click()}
			>
				<UploadIcon />
			</Button>
			<input
				bind:this={uploadInput}
				type="file"
				multiple
				hidden
				onchange={async (e) => {
					const list = e.currentTarget.files;
					if (list)
						await workspace.upload(list, targetFolder(workspace.files, workspace.selectedId));
					e.currentTarget.value = '';
				}}
			/>
		{/if}
	</PanelHeader>
	<div
		class={['min-h-0 flex-1 overflow-auto py-1 text-sm', dropTarget === null && 'bg-accent/50']}
		role="tree"
		aria-label="Project files"
		tabindex="-1"
		ondragover={(e) => dragOver(e, null)}
		ondragleave={() => (dropTarget = undefined)}
		ondrop={(e) => drop(e, null)}
	>
		{#each rows as row, index (row.entry.id)}
			{@const entry = row.entry}
			<div
				class={[
					'group flex items-center gap-1 pr-1',
					workspace.selectedId === entry.id
						? 'bg-accent text-accent-foreground'
						: 'hover:bg-accent/60',
					dropTarget === entry.id && 'ring-primary ring-1 ring-inset'
				]}
				style:padding-left="{0.5 + row.depth * 0.9}rem"
				role="treeitem"
				aria-selected={workspace.selectedId === entry.id}
				aria-expanded={entry.kind === 'folder' ? expanded.has(entry.id) : undefined}
				tabindex="0"
				data-tree-row={index}
				draggable={editable}
				ondragstart={(e) => dragStart(e, entry)}
				ondragend={() => {
					dragged = null;
					dropTarget = undefined;
				}}
				ondragover={(e) => dragOver(e, folderOf(entry))}
				ondrop={(e) => drop(e, folderOf(entry))}
				onclick={() => click(entry)}
				onkeydown={(e) => keydown(e, index)}
			>
				{#if entry.kind === 'folder'}
					<ChevronRightIcon
						class={[
							'size-3.5 shrink-0 transition-transform',
							expanded.has(entry.id) && 'rotate-90'
						]}
					/>
					<FolderIcon class="text-muted-foreground size-4 shrink-0" />
				{:else if entry.kind === 'doc'}
					<span class="w-3.5"></span>
					<FileTextIcon class="text-muted-foreground size-4 shrink-0" />
				{:else}
					<span class="w-3.5"></span>
					<FileIcon class="text-muted-foreground size-4 shrink-0" />
				{/if}
				<span class="truncate py-1">{entry.name}</span>
				{#if workspace.project?.main_document_id === entry.id}
					<span class="text-muted-foreground text-[10px] uppercase">main</span>
				{/if}
				{#if editable}
					<DropdownMenu>
						<DropdownMenuTrigger>
							{#snippet child({ props })}
								<button
									{...props}
									class="hover:bg-background ml-auto rounded p-0.5 opacity-0 group-hover:opacity-100 focus:opacity-100"
									aria-label={`Actions for ${entry.name}`}
									onclick={(e) => e.stopPropagation()}
								>
									<EllipsisIcon class="size-4" />
								</button>
							{/snippet}
						</DropdownMenuTrigger>
						<DropdownMenuContent align="end" class="w-44">
							<DropdownMenuItem onSelect={() => (renaming = entry)}>Rename</DropdownMenuItem>
							{#if entry.parent_id}
								<DropdownMenuItem onSelect={() => workspace.move(entry.id, null)}>
									Move to top level
								</DropdownMenuItem>
							{/if}
							<DropdownMenuSeparator />
							<DropdownMenuItem variant="destructive" onSelect={() => (deleting = entry)}>
								Delete
							</DropdownMenuItem>
						</DropdownMenuContent>
					</DropdownMenu>
				{/if}
			</div>
		{/each}
	</div>
</div>

<NameDialog
	title={creating === 'folder' ? 'New folder' : 'New file'}
	label="Name"
	initial={creating === 'folder' ? '' : '.tex'}
	submitLabel="Create"
	onSubmit={async (name) => {
		const kind = creating ?? 'doc';
		const parent = targetFolder(workspace.files, workspace.selectedId);
		const entry = await workspace.create(kind, name, parent);
		if (!entry) throw new Error(workspace.error ?? 'The file could not be created.');
		if (parent) expanded.add(parent);
		creating = null;
	}}
	bind:open={() => creating !== null, (v) => !v && (creating = null)}
/>

<NameDialog
	title="Rename"
	initial={renaming?.name ?? ''}
	submitLabel="Rename"
	onSubmit={async (name) => {
		if (renaming) await workspace.rename(renaming.id, name);
		if (workspace.error) throw new Error(workspace.error);
		renaming = null;
	}}
	bind:open={() => renaming !== null, (v) => !v && (renaming = null)}
/>

<ConfirmDialog
	title={`Delete ${deleting?.name ?? ''}?`}
	description={deleting?.kind === 'folder'
		? 'The folder and everything in it will be deleted.'
		: 'The file will be deleted.'}
	confirmLabel="Delete"
	destructive
	onConfirm={async () => {
		if (deleting) await workspace.remove(deleting.id);
		deleting = null;
	}}
	bind:open={() => deleting !== null, (v) => !v && (deleting = null)}
/>

<svelte:window ondragend={() => (dropTarget = undefined)} />
