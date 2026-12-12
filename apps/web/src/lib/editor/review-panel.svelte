<script lang="ts">
	import CheckIcon from '@lucide/svelte/icons/check';
	import SparklesIcon from '@lucide/svelte/icons/sparkles';
	import XIcon from '@lucide/svelte/icons/x';
	import type { PlacedSuggestion } from '@texink/collab-client';
	import { Button } from '@texink/ui';

	import type { Workspace } from './workspace.svelte.ts';

	// Suggested changes in every file: jump to one, accept or reject it.

	let { workspace }: { workspace: Workspace } = $props();

	const list = $derived(workspace.suggestionList);
	const editor = $derived(workspace.canEdit);
	const me = $derived(workspace.suggestions?.me.id);

	function clip(text: string, max = 80) {
		const flat = text.replace(/\s+/g, ' ').trim();
		return flat.length > max ? `${flat.slice(0, max - 1)}…` : flat;
	}

	function accept(s: PlacedSuggestion) {
		workspace.suggestions?.accept(s.id);
	}

	function reject(s: PlacedSuggestion) {
		const store = workspace.suggestions;
		if (!store) return;
		if (editor) store.rejectAll([s.id]);
		else store.remove(s.id);
	}
</script>

<div class="flex h-full min-h-0 flex-col text-sm" data-testid="review-panel">
	{#if list.length > 0 && editor}
		<div class="flex gap-1 border-b px-2 py-1.5">
			<Button
				size="sm"
				variant="outline"
				onclick={() => workspace.suggestions?.acceptAll(list.map((s) => s.id))}
			>
				Accept all
			</Button>
			<Button
				size="sm"
				variant="outline"
				onclick={() => workspace.suggestions?.rejectAll(list.map((s) => s.id))}
			>
				Reject all
			</Button>
		</div>
	{/if}
	<ul class="min-h-0 flex-1 overflow-auto">
		{#if list.length === 0}
			<li class="text-muted-foreground px-3 py-2 text-xs">
				No suggestions. Switch to Suggesting to propose changes.
			</li>
		{/if}
		{#each list as s (s.id)}
			<li class="border-b px-3 py-2" data-testid="suggestion" data-suggestion={s.id}>
				<button
					class="block w-full text-left"
					onclick={() => workspace.revealIndex(s.file, s.from)}
					title="Show in the editor"
				>
					<span class="text-muted-foreground flex items-center gap-1 text-xs">
						{#if s.origin === 'ai'}<SparklesIcon class="size-3" />{/if}
						{s.author_name} · {workspace.pathOf(s.file)}
					</span>
					{#if s.original}
						<span class="block text-red-700 line-through dark:text-red-400">
							{clip(s.original)}
						</span>
					{/if}
					{#if s.insert}
						<span class="block text-green-700 dark:text-green-400">{clip(s.insert)}</span>
					{/if}
				</button>
				<div class="mt-1 flex gap-1">
					{#if editor}
						<Button size="sm" variant="ghost" onclick={() => accept(s)}>
							<CheckIcon /> Accept
						</Button>
					{/if}
					{#if editor || s.author_id === me}
						<Button size="sm" variant="ghost" onclick={() => reject(s)}>
							<XIcon />
							{editor ? 'Reject' : 'Withdraw'}
						</Button>
					{/if}
				</div>
			</li>
		{/each}
	</ul>
</div>
