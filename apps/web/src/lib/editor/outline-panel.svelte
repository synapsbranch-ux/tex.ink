<script lang="ts">
	import { EditorState } from '@codemirror/state';
	import { latex, outline, type OutlineEntry } from '@texink/editor';

	import type { Workspace } from './workspace.svelte.ts';

	let { workspace }: { workspace: Workspace } = $props();

	let entries = $state<OutlineEntry[]>([]);

	// Recompute when the open file changes and, while it is edited, at most every 500 ms.
	$effect(() => {
		const fileId = workspace.openId;
		const provider = workspace.provider;
		const entry = workspace.openEntry;
		if (!fileId || !provider || entry?.kind !== 'doc') {
			entries = [];
			return;
		}
		const text = provider.text(fileId);
		let timer: ReturnType<typeof setTimeout> | null = null;
		const compute = () => {
			timer = null;
			const state = EditorState.create({ doc: text.toString(), extensions: [latex()] });
			entries = outline(state, 200);
		};
		const observer = () => {
			timer ??= setTimeout(compute, 500);
		};
		compute();
		text.observe(observer);
		return () => {
			text.unobserve(observer);
			if (timer) clearTimeout(timer);
		};
	});

	const minLevel = $derived(Math.min(...entries.map((e) => e.level), 9));
</script>

<nav class="h-full overflow-auto py-1 text-sm" aria-label="Outline" data-testid="outline">
	{#if entries.length === 0}
		<p class="text-muted-foreground px-3 py-2 text-xs">No sections in this file.</p>
	{/if}
	{#each entries as entry, i (i)}
		<button
			class="hover:bg-accent block w-full truncate py-1 pr-2 text-left"
			style:padding-left="{0.75 + (entry.level - minLevel) * 0.8}rem"
			onclick={() => workspace.openId && workspace.revealIndex(workspace.openId, entry.from)}
		>
			{entry.title}
		</button>
	{/each}
</nav>
