<script lang="ts">
	import MessageCircleIcon from '@lucide/svelte/icons/message-circle';
	import PencilIcon from '@lucide/svelte/icons/pencil';
	import Trash2Icon from '@lucide/svelte/icons/trash-2';
	import { colorFor } from '@texink/collab-client';
	import { Alert, AlertDescription, Button } from '@texink/ui';
	import { tick } from 'svelte';

	import { session } from '#lib/session.svelte.ts';

	import type { ChatMessage } from './chat.svelte.ts';
	import CommentComposer from './comment-composer.svelte';
	import PanelHeader from './panel-header.svelte';
	import type { Workspace } from './workspace.svelte.ts';

	// The project chat: one conversation for everyone in the project, newest
	// at the bottom, with @mentions, a "New messages" line and edit or delete.

	let {
		workspace,
		onhide,
		compact = false
	}: { workspace: Workspace; onhide?: () => void; compact?: boolean } = $props();

	const chat = $derived(workspace.chat);
	const me = $derived(session.me?.id);
	const owner = $derived(workspace.role === 'owner');
	let list = $state<HTMLElement | null>(null);
	let editing = $state<string | null>(null);

	const TIME = new Intl.DateTimeFormat(undefined, { hour: 'numeric', minute: '2-digit' });
	const DAY = new Intl.DateTimeFormat(undefined, {
		weekday: 'long',
		day: 'numeric',
		month: 'long'
	});

	function dayOf(iso: string): string {
		const d = new Date(iso);
		const today = new Date();
		const yesterday = new Date(today.getTime() - 86_400_000);
		if (d.toDateString() === today.toDateString()) return 'Today';
		if (d.toDateString() === yesterday.toDateString()) return 'Yesterday';
		return DAY.format(d);
	}

	/** A message continues the previous one: same author within five minutes. */
	function follows(m: ChatMessage, prev: ChatMessage | undefined): boolean {
		return (
			!!prev &&
			prev.author_id === m.author_id &&
			dayOf(prev.created_at) === dayOf(m.created_at) &&
			new Date(m.created_at).getTime() - new Date(prev.created_at).getTime() < 300_000
		);
	}

	function initials(name: string | null | undefined): string {
		const parts = (name ?? '?').trim().split(/\s+/);
		return ((parts[0]?.[0] ?? '?') + (parts.length > 1 ? (parts.at(-1)?.[0] ?? '') : ''))
			.toUpperCase()
			.slice(0, 2);
	}

	/** Splits a body so mentions of members can be highlighted. */
	function pieces(m: ChatMessage): { text: string; mention?: 'me' | 'other' }[] {
		const names = workspace.comments.members
			.filter((x) => m.mentions.includes(x.user_id))
			.map((x) => ({ at: `@${x.name}`, me: x.user_id === me }));
		if (names.length === 0) return [{ text: m.body }];
		const out: { text: string; mention?: 'me' | 'other' }[] = [];
		let rest = m.body;
		while (rest) {
			let best: { i: number; at: string; me: boolean } | null = null;
			for (const n of names) {
				const i = rest.indexOf(n.at);
				if (i >= 0 && (!best || i < best.i)) best = { i, ...n };
			}
			if (!best) {
				out.push({ text: rest });
				break;
			}
			if (best.i > 0) out.push({ text: rest.slice(0, best.i) });
			out.push({ text: best.at, mention: best.me ? 'me' : 'other' });
			rest = rest.slice(best.i + best.at.length);
		}
		return out;
	}

	/** The first message that was unread when the panel was shown. */
	const firstNew = $derived.by(() => {
		const after = chat.newAfter;
		if (after === null) return null;
		return chat.messages.find((m) => m.seq > after && m.author_id !== me)?.id ?? null;
	});

	function nearBottom(): boolean {
		return !list || list.scrollHeight - list.scrollTop - list.clientHeight < 80;
	}

	async function toBottom() {
		await tick();
		if (list) list.scrollTop = list.scrollHeight;
	}

	// Follow new messages when already at the bottom (or when I sent one).
	let lastSeq = 0;
	$effect(() => {
		const newest = chat.messages.at(-1);
		if (!newest || newest.seq === lastSeq) return;
		const mine = newest.author_id === me;
		const first = lastSeq === 0;
		lastSeq = newest.seq;
		if (first || mine || nearBottom()) void toBottom();
	});

	async function older() {
		const before = list?.scrollHeight ?? 0;
		await chat.loadOlder();
		await tick();
		if (list) list.scrollTop += list.scrollHeight - before;
	}
</script>

<div class="flex h-full min-h-0 flex-col" data-testid="chat-panel">
	{#if onhide || !compact}
		<PanelHeader title="Chat" {onhide} />
	{/if}

	<div bind:this={list} class="min-h-0 flex-1 overflow-y-auto py-2" aria-live="polite">
		{#if chat.more}
			<div class="flex justify-center pb-2">
				<Button variant="ghost" size="sm" onclick={older}>Show earlier messages</Button>
			</div>
		{/if}
		{#if chat.loaded && chat.messages.length === 0}
			<div class="text-muted-foreground flex flex-col items-center gap-2 px-6 py-10 text-center">
				<MessageCircleIcon class="size-6 opacity-60" />
				<p class="text-sm">No messages yet.</p>
				<p class="text-xs">
					Everyone in this project sees what you write here. Type @ to mention someone.
				</p>
			</div>
		{/if}
		<ol class="space-y-px" aria-label="Messages">
			{#each chat.messages as m, i (m.id)}
				{@const prev = chat.messages[i - 1]}
				{@const newDay = !prev || dayOf(prev.created_at) !== dayOf(m.created_at)}
				{@const isNew = m.id === firstNew}
				{@const cont = !newDay && !isNew && follows(m, prev)}
				{#if newDay}
					<li class="text-muted-foreground flex items-center gap-2 px-3 pt-2 pb-1 text-[11px]">
						<span class="h-px flex-1 bg-border"></span>{dayOf(m.created_at)}<span
							class="h-px flex-1 bg-border"
						></span>
					</li>
				{/if}
				{#if isNew}
					<li
						class="flex items-center gap-2 px-3 py-1 text-[11px] font-medium text-red-600 dark:text-red-400"
						data-testid="chat-new-line"
					>
						<span class="h-px flex-1 bg-red-500/60"></span>New messages
					</li>
				{/if}
				<li
					class={[
						'group hover:bg-accent/50 relative flex gap-2 px-3',
						cont ? 'py-0.5' : 'pt-2 pb-0.5'
					]}
					data-testid="chat-message"
					data-seq={m.seq}
				>
					<div class="w-7 shrink-0">
						{#if !cont}
							<span
								class="flex size-7 items-center justify-center rounded-full text-[11px] font-semibold text-white"
								style:background-color={m.author_id ? colorFor(m.author_id) : '#888'}
								aria-hidden="true"
							>
								{initials(m.author_name)}
							</span>
						{/if}
					</div>
					<div class="min-w-0 flex-1">
						{#if !cont}
							<div class="flex items-baseline gap-1.5 text-xs">
								<span class="truncate font-semibold">
									{m.author_name ?? 'Deleted account'}
								</span>
								<time class="text-muted-foreground shrink-0" datetime={m.created_at}>
									{TIME.format(new Date(m.created_at))}
								</time>
							</div>
						{/if}
						{#if editing === m.id}
							<div class="mt-1">
								<CommentComposer
									members={workspace.comments.members}
									label="Edit message"
									submitLabel="Save"
									initial={m.body}
									initialMentions={m.mentions}
									enterSends
									autofocus
									onsubmit={async (body, mentions) => {
										const ok = await chat.edit(m.id, body, mentions);
										if (ok) editing = null;
										return ok;
									}}
									oncancel={() => (editing = null)}
								/>
							</div>
						{:else}
							<p class="text-sm break-words whitespace-pre-wrap" data-testid="chat-body">
								{#each pieces(m) as p, j (j)}{#if p.mention}<span
											class={[
												'rounded px-0.5 font-medium',
												p.mention === 'me'
													? 'bg-amber-200/70 dark:bg-amber-800/60'
													: 'text-primary bg-primary/10'
											]}
										>
											{p.text}
										</span>{:else}{p.text}{/if}{/each}{#if m.edited_at}<span
										class="text-muted-foreground text-[11px]"
									>
										&nbsp;(edited)
									</span>{/if}
							</p>
						{/if}
					</div>
					{#if editing !== m.id && (m.author_id === me || owner)}
						<div
							class="bg-background absolute top-0.5 right-2 hidden rounded-md border shadow-xs group-focus-within:flex group-hover:flex"
						>
							{#if m.author_id === me}
								<button
									class="hover:bg-accent rounded-l-md p-1"
									aria-label="Edit message"
									title="Edit"
									onclick={() => (editing = m.id)}
								>
									<PencilIcon class="size-3.5" />
								</button>
							{/if}
							<button
								class="hover:bg-accent rounded-r-md p-1"
								aria-label="Delete message"
								title="Delete"
								onclick={() => chat.remove(m.id)}
							>
								<Trash2Icon class="size-3.5" />
							</button>
						</div>
					{/if}
				</li>
			{/each}
		</ol>
	</div>

	{#if chat.error}
		<Alert variant="destructive" class="mx-3 mb-2 w-auto py-2">
			<AlertDescription class="text-xs">{chat.error}</AlertDescription>
		</Alert>
	{/if}
	<div class="border-t p-2">
		<CommentComposer
			members={workspace.comments.members}
			label="Message"
			submitLabel="Send"
			placeholder="Message everyone, @ to mention"
			enterSends
			onsubmit={async (body, mentions) => {
				chat.newAfter = null;
				return chat.send(body, mentions);
			}}
		/>
	</div>
</div>
