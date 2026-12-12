<script lang="ts">
	import ArchiveIcon from '@lucide/svelte/icons/archive';
	import ArchiveRestoreIcon from '@lucide/svelte/icons/archive-restore';
	import CopyIcon from '@lucide/svelte/icons/copy';
	import DownloadIcon from '@lucide/svelte/icons/download';
	import EllipsisIcon from '@lucide/svelte/icons/ellipsis';
	import FolderInputIcon from '@lucide/svelte/icons/folder-input';
	import LogOutIcon from '@lucide/svelte/icons/log-out';
	import PencilIcon from '@lucide/svelte/icons/pencil';
	import RotateCcwIcon from '@lucide/svelte/icons/rotate-ccw';
	import Trash2Icon from '@lucide/svelte/icons/trash-2';
	import type { Schema } from '@texink/api-client';
	import {
		Button,
		DropdownMenu,
		DropdownMenuContent,
		DropdownMenuItem,
		DropdownMenuSeparator,
		DropdownMenuTrigger
	} from '@texink/ui';

	export type Action =
		| 'rename'
		| 'copy'
		| 'download'
		| 'archive'
		| 'unarchive'
		| 'move'
		| 'trash'
		| 'restore'
		| 'delete'
		| 'leave';

	interface Props {
		project: Schema<'Project'>;
		canMove: boolean;
		onAction: (action: Action, project: Schema<'Project'>) => void;
	}

	let { project, canMove, onAction }: Props = $props();

	const owner = $derived(project.role === 'owner');
</script>

<DropdownMenu>
	<DropdownMenuTrigger>
		{#snippet child({ props })}
			<Button {...props} variant="ghost" size="icon" aria-label={`Actions for ${project.name}`}>
				<EllipsisIcon />
			</Button>
		{/snippet}
	</DropdownMenuTrigger>
	<DropdownMenuContent align="end" class="w-52">
		{#if project.trashed}
			<DropdownMenuItem onSelect={() => onAction('restore', project)}>
				<RotateCcwIcon /> Restore
			</DropdownMenuItem>
			{#if owner}
				<DropdownMenuItem variant="destructive" onSelect={() => onAction('delete', project)}>
					<Trash2Icon /> Delete forever
				</DropdownMenuItem>
			{/if}
		{:else}
			{#if owner}
				<DropdownMenuItem onSelect={() => onAction('rename', project)}>
					<PencilIcon /> Rename
				</DropdownMenuItem>
			{/if}
			<DropdownMenuItem onSelect={() => onAction('copy', project)}>
				<CopyIcon /> Make a copy
			</DropdownMenuItem>
			<DropdownMenuItem onSelect={() => onAction('download', project)}>
				<DownloadIcon /> Download as zip
			</DropdownMenuItem>
			{#if owner && canMove}
				<DropdownMenuItem onSelect={() => onAction('move', project)}>
					<FolderInputIcon /> Move to workspace
				</DropdownMenuItem>
			{/if}
			<DropdownMenuSeparator />
			{#if project.archived}
				<DropdownMenuItem onSelect={() => onAction('unarchive', project)}>
					<ArchiveRestoreIcon /> Unarchive
				</DropdownMenuItem>
			{:else}
				<DropdownMenuItem onSelect={() => onAction('archive', project)}>
					<ArchiveIcon /> Archive
				</DropdownMenuItem>
			{/if}
			{#if !owner}
				<DropdownMenuItem onSelect={() => onAction('leave', project)}>
					<LogOutIcon /> Leave project
				</DropdownMenuItem>
			{/if}
			<DropdownMenuItem variant="destructive" onSelect={() => onAction('trash', project)}>
				<Trash2Icon /> Move to trash
			</DropdownMenuItem>
		{/if}
	</DropdownMenuContent>
</DropdownMenu>
