<script lang="ts">
	import DownloadIcon from '@lucide/svelte/icons/download';
	import EllipsisIcon from '@lucide/svelte/icons/ellipsis';
	import PencilIcon from '@lucide/svelte/icons/pencil';
	import RotateCcwIcon from '@lucide/svelte/icons/rotate-ccw';
	import XIcon from '@lucide/svelte/icons/x';
	import {
		Button,
		cn,
		DropdownMenu,
		DropdownMenuContent,
		DropdownMenuItem,
		DropdownMenuTrigger,
		Input
	} from '@texink/ui';

	import { formatDate } from '#lib/format.ts';
	import ConfirmDialog from '#lib/ui/confirm-dialog.svelte';

	import type { Workspace } from './workspace.svelte.ts';

	// One version of the project: what changed, file by file, compared with
	// the version before it or with the project now, and restore buttons.

	let { workspace }: { workspace: Workspace } = $props();
	const history = $derived(workspace.history);
	const version = $derived(history.selected);
	const changes = $derived(history.changes);
	const diff = $derived(history.diff);

	let confirmProject = $state(false);
	let renaming = $state(false);
	let newLabel = $state('');

	const STATUS = {
		added: { letter: 'A', class: 'text-emerald-600 dark:text-emerald-400', text: 'added' },
		removed: { letter: 'D', class: 'text-red-600 dark:text-red-400', text: 'deleted' },
		modified: { letter: 'M', class: 'text-amber-600 dark:text-amber-400', text: 'changed' }
	} as const;

	async function rename(e: SubmitEvent) {
		e.preventDefault();
		if (version && (await history.rename(version, newLabel.trim() || null))) renaming = false;
	}
</script>

{#if version}
	<section
		class="flex h-full min-h-0 flex-col"
		aria-label="Version {version.number}"
		data-testid="history-view"
	>
		<header class="flex h-11 shrink-0 items-center gap-2 border-b pr-1.5 pl-3">
			<div class="flex min-w-0 items-baseline gap-2">
				<h2 class="truncate text-sm font-semibold">
					{version.label ??
						(version.kind === 'import' ? 'Project created' : `Version ${version.number}`)}
				</h2>
				<span class="text-muted-foreground hidden truncate text-xs sm:inline">
					{#if version.label}Version {version.number} ·{/if}
					{formatDate(version.created_at)}
				</span>
			</div>
			<div class="ml-auto flex shrink-0 items-center gap-1">
				<div
					class="bg-muted flex h-8 items-center rounded-md p-0.5 text-xs font-medium"
					role="group"
					aria-label="Compare with"
				>
					{#each [['previous', 'Changes'], ['current', 'Vs. now']] as const as [value, text] (value)}
						<button
							class={cn(
								'h-full rounded-[5px] px-2.5 whitespace-nowrap transition-colors',
								history.against === value
									? 'bg-background text-foreground shadow-xs'
									: 'text-muted-foreground hover:text-foreground'
							)}
							aria-pressed={history.against === value}
							title={value === 'previous'
								? 'What changed since the version before'
								: 'How this version differs from the project now'}
							onclick={() => history.setAgainst(value)}
						>
							{text}
						</button>
					{/each}
				</div>
				<DropdownMenu>
					<DropdownMenuTrigger>
						{#snippet child({ props })}
							<Button {...props} variant="ghost" size="icon-sm" aria-label="Version actions">
								<EllipsisIcon />
							</Button>
						{/snippet}
					</DropdownMenuTrigger>
					<DropdownMenuContent align="end" class="w-60">
						{#if history.canChange}
							<DropdownMenuItem
								onSelect={() => {
									newLabel = version.label ?? '';
									renaming = true;
								}}
							>
								<PencilIcon />
								{version.label ? 'Rename label' : 'Add a label'}
							</DropdownMenuItem>
						{/if}
						<DropdownMenuItem onSelect={() => history.download(version)}>
							<DownloadIcon /> Download as zip
						</DropdownMenuItem>
						{#if history.canChange}
							<DropdownMenuItem onSelect={() => (confirmProject = true)}>
								<RotateCcwIcon /> Restore the whole project
							</DropdownMenuItem>
						{/if}
					</DropdownMenuContent>
				</DropdownMenu>
				<Button
					variant="ghost"
					size="icon-sm"
					aria-label="Close history"
					title="Back to the editor"
					onclick={() => history.close()}
				>
					<XIcon />
				</Button>
			</div>
		</header>
		{#if renaming}
			<form class="flex gap-1.5 border-b px-3 py-2" onsubmit={rename}>
				<Input
					class="h-8 text-sm"
					aria-label="Version label"
					maxlength={200}
					bind:value={newLabel}
				/>
				<Button type="submit" size="sm">Save</Button>
				<Button type="button" size="sm" variant="ghost" onclick={() => (renaming = false)}>
					Cancel
				</Button>
			</form>
		{/if}
		<div class="flex min-h-0 flex-1 flex-col @container md:flex-row">
			<nav
				class="max-h-40 shrink-0 overflow-auto border-b md:max-h-none md:w-56 md:border-r md:border-b-0"
				aria-label="Changed files"
			>
				{#if changes && changes.files.length === 0}
					<p class="text-muted-foreground p-3 text-xs">
						{history.against === 'current'
							? 'The project is the same as this version.'
							: 'Nothing changed in this version.'}
					</p>
				{/if}
				<ul class="p-1.5">
					{#each changes?.files ?? [] as f (f.path)}
						{@const s = STATUS[f.status]}
						<li>
							<button
								class={cn(
									'flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-xs transition-colors',
									history.file === f.path ? 'bg-accent' : 'hover:bg-accent/60'
								)}
								title="{f.path} ({s.text})"
								data-testid="history-file"
								onclick={() => history.openFile(f.path)}
							>
								<span class={cn('w-3 shrink-0 font-mono font-semibold', s.class)}>{s.letter}</span>
								<span class="min-w-0 flex-1 truncate">{f.path}</span>
								{#if f.text && (f.added || f.removed)}
									<span class="shrink-0 font-mono tabular-nums">
										<span class="text-emerald-600 dark:text-emerald-400">+{f.added}</span>
										<span class="text-red-600 dark:text-red-400">−{f.removed}</span>
									</span>
								{/if}
							</button>
						</li>
					{/each}
				</ul>
			</nav>
			<div class="flex min-h-0 min-w-0 flex-1 flex-col">
				{#if diff}
					<div class="flex h-10 shrink-0 items-center gap-2 border-b pr-1.5 pl-3 text-xs">
						<span class="min-w-0 truncate font-medium">{diff.path}</span>
						{#if history.canChange}
							<Button
								variant="outline"
								size="sm"
								class="ml-auto h-7 gap-1 px-2 text-xs"
								disabled={history.busy}
								onclick={() => history.restore(diff.path)}
							>
								<RotateCcwIcon class="size-3.5" />
								Restore this file
							</Button>
						{/if}
					</div>
					<div class="min-h-0 flex-1 overflow-auto" data-testid="history-diff">
						{#if !diff.text}
							<p class="text-muted-foreground p-4 text-sm">
								A binary file (image or PDF): it cannot be compared line by line.
							</p>
						{:else if diff.too_large}
							<p class="text-muted-foreground p-4 text-sm">
								This file is too large to compare here.
							</p>
						{:else if diff.hunks.length === 0}
							<p class="text-muted-foreground p-4 text-sm">No changes in this file.</p>
						{:else}
							<table class="w-full border-collapse font-mono text-xs leading-5">
								{#each diff.hunks as hunk, i (i)}
									{#if i > 0}
										<tbody>
											<tr>
												<td
													colspan="4"
													class="bg-muted/50 text-muted-foreground px-3 py-0.5 text-center"
												>
													⋯
												</td>
											</tr>
										</tbody>
									{/if}
									<tbody>
										{#each hunk.lines as line, j (j)}
											<tr
												class={cn(
													line.op === '+' && 'bg-emerald-500/10',
													line.op === '-' && 'bg-red-500/10'
												)}
											>
												<td
													class="text-muted-foreground w-10 pr-2 text-right align-top select-none tabular-nums"
												>
													{line.old ?? ''}
												</td>
												<td
													class="text-muted-foreground w-10 pr-2 text-right align-top select-none tabular-nums"
												>
													{line.new ?? ''}
												</td>
												<td
													class={cn(
														'w-4 text-center align-top select-none',
														line.op === '+' && 'text-emerald-600 dark:text-emerald-400',
														line.op === '-' && 'text-red-600 dark:text-red-400'
													)}
												>
													{line.op.trim()}
												</td>
												<td class="pr-4 break-all whitespace-pre-wrap">{line.text}</td>
											</tr>
										{/each}
									</tbody>
								{/each}
							</table>
						{/if}
					</div>
				{:else if changes && changes.files.length > 0}
					<p class="text-muted-foreground p-4 text-sm">Choose a file.</p>
				{/if}
			</div>
		</div>
	</section>
	<ConfirmDialog
		bind:open={confirmProject}
		title="Restore version {version.number}?"
		description="The whole project goes back to this version: documents and files it did not have are removed. The project as it is now is saved as a version first, so you can come back to it."
		confirmLabel="Restore project"
		onConfirm={async () => {
			await history.restore(null);
		}}
	/>
{/if}
