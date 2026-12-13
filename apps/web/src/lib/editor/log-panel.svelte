<script lang="ts">
	import CircleAlertIcon from '@lucide/svelte/icons/circle-alert';
	import InfoIcon from '@lucide/svelte/icons/info';
	import LightbulbIcon from '@lucide/svelte/icons/lightbulb';
	import WrenchIcon from '@lucide/svelte/icons/wrench';
	import TriangleAlertIcon from '@lucide/svelte/icons/triangle-alert';
	import { Button } from '@texink/ui';

	import MissingFileHint from './missing-file-hint.svelte';
	import type { CompileInfo, Workspace } from './workspace.svelte.ts';

	let { workspace }: { workspace: Workspace } = $props();

	let filter = $state<'all' | 'error' | 'warning' | 'typesetting'>('all');
	let raw = $state<string | null>(null);
	let showRaw = $state(false);

	const compile = $derived<CompileInfo | null>(workspace.compile);
	const entries = $derived(compile?.entries ?? []);
	const counts = $derived({
		error: entries.filter((e) => e.level === 'error').length,
		warning: entries.filter((e) => e.level === 'warning').length,
		typesetting: entries.filter((e) => e.level === 'typesetting').length
	});
	const shown = $derived(filter === 'all' ? entries : entries.filter((e) => e.level === filter));

	const STATUS: Record<string, string> = {
		queued: 'Waiting for a compiler',
		running: 'Compiling',
		succeeded: 'Compiled',
		failed: 'Compiled with errors',
		timed_out: 'Took too long and was stopped',
		stopped: 'Stopped',
		errored: 'The compiler had a problem; try again',
		replaced: 'Replaced by a newer compile'
	};

	async function loadRaw() {
		showRaw = !showRaw;
		const url = compile?.outputs.log;
		if (!showRaw || !url) return;
		try {
			const response = await fetch(url);
			raw = response.ok ? await response.text() : `HTTP ${response.status}`;
		} catch (e) {
			raw = e instanceof Error ? e.message : String(e);
		}
	}

	// A fresh compile drops the old raw log.
	$effect(() => {
		void compile?.id;
		raw = null;
		showRaw = false;
	});
</script>

<div class="@container flex h-full min-h-0 flex-col text-sm" data-testid="log-panel">
	<div class="flex h-10 shrink-0 items-center gap-2 border-b pr-1.5 pl-3">
		{#if compile}
			<span class="min-w-0 truncate font-medium whitespace-nowrap" data-testid="compile-status">
				{STATUS[compile.status] ?? compile.status}
			</span>
			{#if compile.duration_ms != null}
				<span class="text-muted-foreground hidden shrink-0 text-xs @sm:inline">
					{(compile.duration_ms / 1000).toFixed(1)} s
				</span>
			{/if}
			{#if compile.queue_position}
				<span class="text-muted-foreground">{compile.queue_position} ahead</span>
			{/if}
		{:else}
			<span class="text-muted-foreground whitespace-nowrap">No compile yet</span>
		{/if}
		<div class="no-scrollbar ml-auto flex min-w-0 items-center gap-0.5 overflow-x-auto">
			{#each [['all', 'All', entries.length, null], ['error', 'Errors', counts.error, CircleAlertIcon], ['warning', 'Warnings', counts.warning, TriangleAlertIcon], ['typesetting', 'Layout', counts.typesetting, InfoIcon]] as const as [key, label, n, Icon] (key)}
				<button
					class={[
						'flex h-7 shrink-0 items-center gap-1.5 rounded-md px-2 text-xs font-medium transition-colors',
						filter === key
							? 'bg-secondary text-foreground'
							: 'text-muted-foreground hover:bg-accent hover:text-foreground'
					]}
					aria-pressed={filter === key}
					title={label}
					onclick={() => (filter = key)}
				>
					{#if Icon}
						<Icon
							class={[
								'size-3.5 @lg:hidden',
								key === 'error' && n && 'text-destructive',
								key === 'warning' && n && 'text-amber-500'
							]}
						/>
					{/if}
					<span class={Icon ? 'sr-only @lg:not-sr-only' : ''}>{label}</span>
					<span class="text-muted-foreground tabular-nums">{n}</span>
				</button>
			{/each}
		</div>
		{#if compile?.outputs.log}
			<Button size="sm" variant="ghost" class="h-7 shrink-0 px-2 text-xs" onclick={loadRaw}>
				{showRaw ? 'Hide' : 'Raw'} log
			</Button>
		{/if}
	</div>
	<div class="min-h-0 flex-1 overflow-auto">
		{#if showRaw}
			<pre class="p-2 font-mono text-xs whitespace-pre-wrap">{raw ?? 'Loading…'}</pre>
		{:else if shown.length === 0 && compile && !workspace.compiling}
			<p class="text-muted-foreground p-3">Nothing to report.</p>
		{:else}
			<ul class="divide-y">
				{#each shown as entry, i (i)}
					<li>
						<button
							class="hover:bg-accent flex w-full gap-2 px-2 py-1.5 text-left disabled:cursor-default"
							disabled={!entry.file || entry.line == null}
							onclick={() =>
								entry.file && workspace.revealPath(entry.file, entry.line ?? undefined)}
						>
							{#if entry.level === 'error'}
								<CircleAlertIcon class="text-destructive mt-0.5 size-4 shrink-0" />
							{:else if entry.level === 'warning'}
								<TriangleAlertIcon class="mt-0.5 size-4 shrink-0 text-amber-500" />
							{:else}
								<InfoIcon class="text-muted-foreground mt-0.5 size-4 shrink-0" />
							{/if}
							<span class="min-w-0">
								<span class="block">{entry.message}</span>
								{#if entry.file}
									<span class="text-muted-foreground text-xs">
										{entry.file}{entry.line != null ? `, line ${entry.line}` : ''}
									</span>
								{/if}
								{#if entry.context}
									<pre
										class="text-muted-foreground mt-1 font-mono text-xs whitespace-pre-wrap">{entry.context}</pre>
								{/if}
							</span>
						</button>
						{#if entry.level === 'error' && workspace.ai.available}
							<div class="flex gap-1 px-8 pb-2">
								<Button
									size="sm"
									variant="outline"
									class="h-6 px-2 text-xs"
									onclick={() => workspace.ai.runForError(entry, 'explain_error')}
								>
									<LightbulbIcon class="size-3" /> Explain
								</Button>
								{#if workspace.canType && entry.file && entry.line != null}
									<Button
										size="sm"
										variant="outline"
										class="h-6 px-2 text-xs"
										onclick={() => workspace.ai.runForError(entry, 'fix_error')}
									>
										<WrenchIcon class="size-3" /> Fix with AI
									</Button>
								{/if}
							</div>
						{/if}
						{#if entry.missing_file}
							<div class="px-8 pb-2">
								<MissingFileHint {workspace} file={entry.missing_file} />
							</div>
						{/if}
					</li>
				{/each}
			</ul>
		{/if}
	</div>
</div>
