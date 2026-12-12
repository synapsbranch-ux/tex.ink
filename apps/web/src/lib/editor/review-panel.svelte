<script lang="ts">
	import NibIcon from '#lib/icons/nib-icon.svelte';
	import CheckIcon from '@lucide/svelte/icons/check';
	import MessageSquareIcon from '@lucide/svelte/icons/message-square';
	import XIcon from '@lucide/svelte/icons/x';
	import type { PlacedSuggestion } from '@texink/collab-client';
	import { Button } from '@texink/ui';

	import CommentComposer from './comment-composer.svelte';
	import CommentThread from './comment-thread.svelte';
	import type { Workspace } from './workspace.svelte.ts';

	// Comments and suggested changes in every file: jump to one, discuss it,
	// resolve a comment, accept or reject a suggestion.

	let { workspace }: { workspace: Workspace } = $props();

	const list = $derived(workspace.suggestionList);
	const editor = $derived(workspace.canEdit);
	const me = $derived(workspace.suggestions?.me.id);
	const comments = $derived(workspace.comments);
	const threads = $derived(comments.showResolved ? comments.threads : comments.open);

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

<div class="flex h-full min-h-0 flex-col overflow-auto text-sm" data-testid="review-panel">
	<section aria-label="Comments" data-testid="comments">
		<div class="flex items-center gap-2 border-b px-3 py-1.5">
			<h3 class="text-xs font-semibold tracking-wide uppercase">
				Comments ({comments.open.length})
			</h3>
			{#if comments.resolved.length > 0}
				<label class="text-muted-foreground ml-auto flex items-center gap-1 text-xs">
					<input type="checkbox" bind:checked={comments.showResolved} />
					Show resolved ({comments.resolved.length})
				</label>
			{/if}
		</div>
		{#if comments.error}
			<p class="text-destructive px-3 py-1 text-xs" role="alert">{comments.error}</p>
		{/if}
		{#if comments.draft}
			{@const draft = comments.draft}
			<div class="border-b bg-amber-50 px-3 py-2 dark:bg-amber-950/30" data-testid="comment-draft">
				<p class="mb-1 border-l-2 border-amber-400 pl-2 text-xs italic">{clip(draft.quote, 120)}</p>
				<CommentComposer
					members={comments.members}
					label="New comment"
					autofocus
					onsubmit={(body, mentions) => comments.submitDraft(body, mentions)}
					oncancel={() => (comments.draft = null)}
				/>
			</div>
		{/if}
		<ul>
			{#if threads.length === 0 && !comments.draft}
				<li class="text-muted-foreground px-3 py-2 text-xs">
					No comments. Select text and press the comment button to start one.
				</li>
			{/if}
			{#each threads as thread (thread.id)}
				<CommentThread {workspace} {thread} />
			{/each}
		</ul>
	</section>
	<section aria-label="Suggestions" class="flex min-h-0 flex-col">
		<h3 class="border-b px-3 py-1.5 text-xs font-semibold tracking-wide uppercase">
			Suggestions ({list.length})
		</h3>
		{#if list.length > 0 && editor}
			<div class="flex gap-1 border-b px-3 py-1.5">
				<Button
					size="sm"
					variant="outline"
					class="h-7 px-2 text-xs"
					onclick={() => workspace.suggestions?.acceptAll(list.map((s) => s.id))}
				>
					Accept all
				</Button>
				<Button
					size="sm"
					variant="outline"
					class="h-7 px-2 text-xs"
					onclick={() => workspace.suggestions?.rejectAll(list.map((s) => s.id))}
				>
					Reject all
				</Button>
			</div>
		{/if}
		<ul>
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
							{#if s.origin === 'ai'}<NibIcon class="size-3" />{/if}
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
					<div class="mt-1.5 -ml-1.5 flex flex-wrap gap-0.5">
						{#if editor}
							<Button
								size="sm"
								variant="ghost"
								class="h-7 gap-1 px-1.5 text-xs"
								onclick={() => accept(s)}
							>
								<CheckIcon /> Accept
							</Button>
						{/if}
						{#if workspace.canComment}
							<Button
								size="sm"
								variant="ghost"
								class="h-7 gap-1 px-1.5 text-xs"
								onclick={() => workspace.comments.startSuggestionDraft(s)}
							>
								<MessageSquareIcon /> Comment
							</Button>
						{/if}
						{#if editor || s.author_id === me}
							<Button
								size="sm"
								variant="ghost"
								class="h-7 gap-1 px-1.5 text-xs"
								onclick={() => reject(s)}
							>
								<XIcon />
								{editor ? 'Reject' : 'Withdraw'}
							</Button>
						{/if}
					</div>
				</li>
			{/each}
		</ul>
	</section>
</div>
