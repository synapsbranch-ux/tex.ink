<script lang="ts">
	import BookmarkIcon from '@lucide/svelte/icons/bookmark';
	import FilePenIcon from '@lucide/svelte/icons/file-pen';
	import FilePlusIcon from '@lucide/svelte/icons/file-plus';
	import FileXIcon from '@lucide/svelte/icons/file-x';
	import FolderInputIcon from '@lucide/svelte/icons/folder-input';
	import RotateCcwIcon from '@lucide/svelte/icons/rotate-ccw';
	import UploadIcon from '@lucide/svelte/icons/upload';
	import { Button, cn, Input } from '@texink/ui';
	import type { Component } from 'svelte';

	import { formatRelative } from '#lib/format.ts';

	import type { ActivityEvent, VersionInfo } from './history.svelte.ts';
	import PanelHeader from './panel-header.svelte';
	import type { Workspace } from './workspace.svelte.ts';

	// The History side panel: versions, newest first, and the activity feed.

	let {
		workspace,
		onhide,
		onselect,
		compact = false
	}: {
		workspace: Workspace;
		onhide?: () => void;
		/** A version was opened (phones switch to the view). */
		onselect?: () => void;
		compact?: boolean;
	} = $props();
	const history = $derived(workspace.history);

	let tab = $state<'versions' | 'activity'>('versions');
	let labeling = $state(false);
	let label = $state('');

	$effect(() => {
		void history.load();
		void history.loadEvents();
	});

	const time = new Intl.DateTimeFormat(undefined, { hour: '2-digit', minute: '2-digit' });
	const day = new Intl.DateTimeFormat(undefined, {
		weekday: 'long',
		day: 'numeric',
		month: 'long'
	});

	/** Versions grouped by calendar day. */
	const days = $derived.by(() => {
		const groups: { day: string; versions: VersionInfo[] }[] = [];
		for (const v of history.versions) {
			const d = day.format(new Date(v.created_at));
			const last = groups.at(-1);
			if (last?.day === d) last.versions.push(v);
			else groups.push({ day: d, versions: [v] });
		}
		return groups;
	});

	function title(v: VersionInfo) {
		if (v.kind === 'import') return 'Project created';
		return `Version ${v.number}`;
	}

	const people = (v: VersionInfo) =>
		v.authors.length ? v.authors.map((a) => a.name).join(', ') : 'Saved automatically';

	async function saveLabel(e: SubmitEvent) {
		e.preventDefault();
		if (!label.trim()) return;
		if (await history.labelNow(label.trim())) {
			label = '';
			labeling = false;
		}
	}

	const ICONS: Record<string, Component> = {
		'file.created': FilePlusIcon,
		'file.uploaded': UploadIcon,
		'file.renamed': FilePenIcon,
		'file.moved': FolderInputIcon,
		'file.deleted': FileXIcon,
		'version.labeled': BookmarkIcon,
		'version.restored': RotateCcwIcon
	};

	function sentence(e: ActivityEvent): string {
		const d = e.data as Record<string, unknown>;
		const s = (k: string) => String(d[k] ?? '');
		switch (e.kind) {
			case 'file.created':
				return `created ${s('kind') === 'folder' ? 'the folder' : ''} ${s('name')}`;
			case 'file.uploaded':
				return `uploaded ${s('name')}`;
			case 'file.renamed':
				return `renamed ${s('from')} to ${s('to')}`;
			case 'file.moved':
				return `moved ${s('name')}`;
			case 'file.deleted':
				return `deleted ${s('name')}`;
			case 'version.labeled':
				return `labeled version ${s('number')} “${s('label')}”`;
			case 'version.restored':
				return d.path
					? `restored ${s('path')} from version ${s('number')}`
					: `restored version ${s('number')}`;
			default:
				return e.kind;
		}
	}
</script>

<div class="flex h-full min-h-0 flex-col text-sm" data-testid="history-panel">
	<PanelHeader title="History" {onhide} {compact}>
		{#if history.canChange}
			<Button
				variant="ghost"
				size="icon-sm"
				aria-label="Label the current version"
				title="Label the current version"
				onclick={() => (labeling = !labeling)}
			>
				<BookmarkIcon />
			</Button>
		{/if}
	</PanelHeader>
	<div class="border-b p-2">
		<div
			class="bg-muted grid grid-cols-2 gap-0.5 rounded-md p-0.5 text-xs font-medium"
			role="tablist"
		>
			{#each [['versions', 'Versions'], ['activity', 'Activity']] as const as [value, text] (value)}
				<button
					role="tab"
					aria-selected={tab === value}
					class={cn(
						'h-7 rounded-[5px] transition-colors',
						tab === value
							? 'bg-background text-foreground shadow-xs'
							: 'text-muted-foreground hover:text-foreground'
					)}
					onclick={() => (tab = value)}
				>
					{text}
				</button>
			{/each}
		</div>
		{#if labeling}
			<form class="mt-2 flex gap-1.5" onsubmit={saveLabel}>
				<Input
					class="h-8 text-sm"
					placeholder="Label, e.g. Sent to reviewers"
					aria-label="Version label"
					maxlength={200}
					bind:value={label}
				/>
				<Button type="submit" size="sm" disabled={!label.trim()}>Save</Button>
			</form>
		{/if}
	</div>
	{#if history.error}
		<p class="text-destructive border-b px-3 py-2 text-xs" role="alert">{history.error}</p>
	{/if}
	<div class="min-h-0 flex-1 overflow-auto">
		{#if tab === 'versions'}
			{#if history.loaded && history.versions.length === 0}
				<p class="text-muted-foreground p-3 text-xs">
					No versions yet. They are saved automatically while you work.
				</p>
			{/if}
			{#each days as group (group.day)}
				<h3
					class="bg-background/95 text-muted-foreground sticky top-0 z-10 px-3 pt-3 pb-1 text-[11px] font-semibold tracking-wide uppercase backdrop-blur"
				>
					{group.day}
				</h3>
				<ul class="px-1.5">
					{#each group.versions as v (v.id)}
						{@const selected = history.selected?.id === v.id}
						<li>
							<button
								class={cn(
									'w-full rounded-md px-2 py-1.5 text-left transition-colors',
									selected ? 'bg-accent' : 'hover:bg-accent/60'
								)}
								aria-current={selected ? 'true' : undefined}
								data-testid="history-version"
								onclick={() => {
									void history.select(v);
									onselect?.();
								}}
							>
								<span class="flex items-center gap-2">
									<span class="truncate font-medium">{v.label ?? title(v)}</span>
									<span class="text-muted-foreground ml-auto shrink-0 text-xs tabular-nums">
										{time.format(new Date(v.created_at))}
									</span>
								</span>
								<span class="text-muted-foreground flex items-center gap-1.5 text-xs">
									{#if v.label}
										<span class="truncate">{title(v)} · {people(v)}</span>
									{:else}
										<span class="truncate">{people(v)}</span>
									{/if}
								</span>
							</button>
						</li>
					{/each}
				</ul>
			{/each}
			{#if history.next !== null}
				<div class="p-2">
					<Button variant="ghost" size="sm" class="w-full" onclick={() => history.loadMore()}>
						Older versions
					</Button>
				</div>
			{/if}
		{:else}
			{#if history.events.length === 0}
				<p class="text-muted-foreground p-3 text-xs">Nothing has happened yet.</p>
			{/if}
			<ul class="divide-y" data-testid="history-activity">
				{#each history.events as e (e.id)}
					{@const Icon = ICONS[e.kind] ?? BookmarkIcon}
					<li class="flex gap-2.5 px-3 py-2">
						<Icon class="text-muted-foreground mt-0.5 size-4 shrink-0" />
						<div class="min-w-0 text-xs leading-5">
							<p class="break-words">
								<span class="font-medium">{e.user?.name ?? 'Someone'}</span>
								{sentence(e)}
							</p>
							<p class="text-muted-foreground">{formatRelative(e.created_at)}</p>
						</div>
					</li>
				{/each}
			</ul>
			{#if history.eventsNext !== null}
				<div class="p-2">
					<Button variant="ghost" size="sm" class="w-full" onclick={() => history.loadEvents(true)}>
						Older activity
					</Button>
				</div>
			{/if}
		{/if}
		{#if history.historyDays !== null}
			<p class="text-muted-foreground border-t px-3 py-2.5 text-xs">
				Your plan shows the last {history.historyDays} days.
				<a class="underline" href="/account/plan">See plans</a>
			</p>
		{/if}
	</div>
</div>
