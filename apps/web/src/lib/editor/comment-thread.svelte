<script lang="ts">
	import CheckIcon from '@lucide/svelte/icons/check';
	import PencilIcon from '@lucide/svelte/icons/pencil';
	import RotateCcwIcon from '@lucide/svelte/icons/rotate-ccw';
	import Trash2Icon from '@lucide/svelte/icons/trash-2';
	import { Button } from '@texink/ui';

	import { formatRelative } from '#lib/format.ts';
	import { session } from '#lib/session.svelte.ts';

	import CommentComposer from './comment-composer.svelte';
	import type { CommentThread } from './comments.svelte.ts';
	import type { Workspace } from './workspace.svelte.ts';

	// One comment thread: the commented text, the comments, a reply box,
	// resolve or reopen, assignment, and edit or delete.

	let { workspace, thread }: { workspace: Workspace; thread: CommentThread } = $props();

	const comments = $derived(workspace.comments);
	const me = $derived(session.me?.id);
	const owner = $derived(workspace.role === 'owner');
	const can = $derived(workspace.canComment);
	const selected = $derived(comments.selected === thread.id);
	const resolved = $derived(!!thread.resolved_at);
	let editing = $state<string | null>(null);

	function show() {
		void comments.version;
		const placed = comments.place(thread);
		comments.selected = thread.id;
		comments.touch();
		if (placed.from !== null) workspace.revealIndex(thread.file_id, placed.from);
	}

	function clip(text: string, max = 120) {
		const flat = text.replace(/\s+/g, ' ').trim();
		return flat.length > max ? `${flat.slice(0, max - 1)}…` : flat;
	}

	const gone = $derived.by(() => {
		void comments.version;
		return comments.place(thread).from === null;
	});
</script>

<li
	class={['border-b px-3 py-2', selected && 'bg-amber-50 dark:bg-amber-950/30']}
	data-testid="comment-thread"
	data-thread={thread.id}
	aria-label="Comment thread on {clip(thread.quote, 40)}"
>
	<button class="block w-full text-left" onclick={show} title="Show in the editor">
		<span class="text-muted-foreground block text-xs">
			{workspace.pathOf(thread.file_id)}{#if thread.suggestion_id}
				· about a suggestion{/if}{#if gone}
				· text removed{/if}
		</span>
		<span class="block border-l-2 border-amber-400 pl-2 text-xs italic">{clip(thread.quote)}</span>
	</button>

	{#if resolved}
		<p class="text-muted-foreground mt-1 text-xs" data-testid="resolved-by">
			Resolved by {thread.resolved_by_name ?? 'someone'}
		</p>
	{/if}

	<ul class="mt-1 space-y-2">
		{#each thread.comments as c (c.id)}
			<li data-testid="comment">
				<div class="flex items-center gap-1 text-xs">
					<span class="font-medium">{c.author_name ?? 'Deleted account'}</span>
					<span class="text-muted-foreground">
						{formatRelative(c.created_at)}{c.edited_at ? ' · edited' : ''}
					</span>
					<span class="ml-auto flex">
						{#if can && c.author_id === me && !resolved}
							<button
								class="hover:bg-accent rounded p-0.5"
								aria-label="Edit comment"
								title="Edit"
								onclick={() => (editing = c.id)}
							>
								<PencilIcon class="size-3" />
							</button>
						{/if}
						{#if can && (c.author_id === me || owner)}
							<button
								class="hover:bg-accent rounded p-0.5"
								aria-label="Delete comment"
								title="Delete"
								onclick={() => comments.removeComment(thread.id, c.id)}
							>
								<Trash2Icon class="size-3" />
							</button>
						{/if}
					</span>
				</div>
				{#if editing === c.id}
					<CommentComposer
						members={comments.members}
						label="Edit comment"
						submitLabel="Save"
						initial={c.body}
						initialMentions={c.mentions}
						autofocus
						onsubmit={async (body, mentions) => {
							const ok = await comments.edit(thread.id, c.id, body, mentions);
							if (ok) editing = null;
							return ok;
						}}
						oncancel={() => (editing = null)}
					/>
				{:else}
					<p class="text-sm break-words whitespace-pre-wrap" data-testid="comment-body">{c.body}</p>
				{/if}
			</li>
		{/each}
	</ul>

	{#if can}
		<div class="mt-2 flex flex-wrap items-center gap-1">
			<select
				class="bg-background h-7 max-w-36 rounded border px-1 text-xs"
				aria-label="Assign to"
				value={thread.assignee_id ?? ''}
				onchange={(e) => comments.update(thread.id, { assignee_id: e.currentTarget.value || null })}
			>
				<option value="">Unassigned</option>
				{#each comments.members as m (m.user_id)}
					<option value={m.user_id}>{m.name}</option>
				{/each}
			</select>
			{#if resolved}
				<Button
					size="sm"
					variant="ghost"
					onclick={() => comments.update(thread.id, { resolved: false })}
				>
					<RotateCcwIcon /> Reopen
				</Button>
			{:else}
				<Button
					size="sm"
					variant="ghost"
					onclick={() => comments.update(thread.id, { resolved: true })}
				>
					<CheckIcon /> Resolve
				</Button>
			{/if}
			{#if thread.author_id === me || owner}
				<Button
					size="sm"
					variant="ghost"
					aria-label="Delete thread"
					title="Delete the whole thread"
					onclick={() => comments.removeThread(thread.id)}
				>
					<Trash2Icon />
				</Button>
			{/if}
		</div>
		{#if !resolved}
			<div class="mt-1">
				<CommentComposer
					members={comments.members}
					label="Reply"
					submitLabel="Reply"
					onsubmit={(body, mentions) => comments.reply(thread.id, body, mentions)}
				/>
			</div>
		{/if}
	{:else if thread.assignee_name}
		<p class="text-muted-foreground mt-1 text-xs">Assigned to {thread.assignee_name}</p>
	{/if}
</li>
