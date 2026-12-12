<script lang="ts">
	import { Input, Switch, Label } from '@texink/ui';

	import type { Workspace } from './workspace.svelte.ts';

	let { workspace }: { workspace: Workspace } = $props();

	let query = $state('');
	let caseSensitive = $state(false);
	let regex = $state(false);

	interface Hit {
		index: number;
		line: number;
		before: string;
		match: string;
		after: string;
	}

	const MAX_HITS = 500;

	/** Searches every document of the project in the live copy, so results include unsaved text. */
	const results = $derived.by(() => {
		// Read the query first so it is tracked even before the connection exists.
		const q = query;
		const provider = workspace.provider;
		if (!provider || q.length === 0) return { groups: [], error: null, total: 0 };
		let pattern: RegExp;
		try {
			const source = regex ? query : query.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
			pattern = new RegExp(source, caseSensitive ? 'g' : 'gi');
		} catch (e) {
			return { groups: [], error: e instanceof Error ? e.message : String(e), total: 0 };
		}
		let total = 0;
		const groups: { id: string; path: string; hits: Hit[] }[] = [];
		for (const [path, entry] of workspace.paths) {
			if (entry.kind !== 'doc' || total >= MAX_HITS) continue;
			const text = provider.text(entry.id).toString();
			const hits: Hit[] = [];
			for (const m of text.matchAll(pattern)) {
				if (m[0].length === 0) break;
				const lineStart = text.lastIndexOf('\n', m.index - 1) + 1;
				const lineEnd = text.indexOf('\n', m.index);
				const end = lineEnd < 0 ? text.length : lineEnd;
				hits.push({
					index: m.index,
					line: text.slice(0, m.index).split('\n').length,
					before: text.slice(Math.max(lineStart, m.index - 40), m.index),
					match: m[0],
					after: text.slice(m.index + m[0].length, Math.min(end, m.index + m[0].length + 60))
				});
				if (++total >= MAX_HITS) break;
			}
			if (hits.length) groups.push({ id: entry.id, path, hits });
		}
		return { groups, error: null, total };
	});
</script>

<div class="flex h-full min-h-0 flex-col text-sm" data-testid="search-panel">
	<div class="grid gap-2 border-b p-2">
		<Input placeholder="Search in all files" bind:value={query} aria-label="Search in all files" />
		<div class="flex items-center gap-4 text-xs">
			<Label class="flex items-center gap-1.5 text-xs font-normal">
				<Switch bind:checked={caseSensitive} /> Match case
			</Label>
			<Label class="flex items-center gap-1.5 text-xs font-normal">
				<Switch bind:checked={regex} /> Regular expression
			</Label>
		</div>
	</div>
	<div class="min-h-0 flex-1 overflow-auto">
		{#if results.error}
			<p class="text-destructive p-2 text-xs">{results.error}</p>
		{:else if query && results.total === 0}
			<p class="text-muted-foreground p-2 text-xs">No results.</p>
		{:else if results.total >= MAX_HITS}
			<p class="text-muted-foreground p-2 text-xs">Showing the first {MAX_HITS} results.</p>
		{/if}
		{#each results.groups as group (group.id)}
			<div class="text-muted-foreground px-2 pt-2 text-xs font-medium">{group.path}</div>
			{#each group.hits as hit (hit.index)}
				<button
					class="hover:bg-accent block w-full truncate px-3 py-0.5 text-left font-mono text-xs"
					onclick={() => workspace.revealIndex(group.id, hit.index)}
				>
					<span class="text-muted-foreground mr-1">{hit.line}</span>{hit.before.trimStart()}<mark
						class="bg-yellow-300/60 text-inherit"
					>
						{hit.match}
					</mark>{hit.after}
				</button>
			{/each}
		{/each}
	</div>
</div>
