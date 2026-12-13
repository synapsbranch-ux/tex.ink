<script lang="ts">
	import type { EditorView } from '@codemirror/view';
	import ArrowUpIcon from '@lucide/svelte/icons/arrow-up';
	import AtSignIcon from '@lucide/svelte/icons/at-sign';
	import CheckIcon from '@lucide/svelte/icons/check';
	import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
	import EyeIcon from '@lucide/svelte/icons/eye';
	import FileTextIcon from '@lucide/svelte/icons/file-text';
	import GitPullRequestArrowIcon from '@lucide/svelte/icons/git-pull-request-arrow';
	import HistoryIcon from '@lucide/svelte/icons/history';
	import MessageCircleQuestionIcon from '@lucide/svelte/icons/message-circle-question';
	import PenLineIcon from '@lucide/svelte/icons/pen-line';
	import PlusIcon from '@lucide/svelte/icons/plus';
	import SquareIcon from '@lucide/svelte/icons/square';
	import TextSelectIcon from '@lucide/svelte/icons/text-select';
	import TrashIcon from '@lucide/svelte/icons/trash-2';
	import Undo2Icon from '@lucide/svelte/icons/undo-2';
	import XIcon from '@lucide/svelte/icons/x';
	import {
		DropdownMenu,
		DropdownMenuContent,
		DropdownMenuItem,
		DropdownMenuTrigger
	} from '@texink/ui';
	import type { Component } from 'svelte';
	import Markdown from 'svelte-exmarkdown';

	import { formatRelative } from '#lib/format.ts';
	import ModelPicker from '#lib/ai/model-picker.svelte';
	import { aiModels } from '#lib/ai/models.svelte.ts';
	import NibIcon from '#lib/icons/nib-icon.svelte';

	import { credits } from './ai.svelte.ts';
	import AssistantStep from './assistant-step.svelte';
	import type { AssistantMode, EditorContext } from './assistant.svelte.ts';
	import type { Workspace } from './workspace.svelte.ts';

	// The assistant, laid out like an AI pair programmer beside the editor:
	// the conversation as a timeline of text and compact step rows, and a
	// prompt box that shows what it will see (the open file, the selection)
	// and where its changes go (the mode).

	interface Props {
		workspace: Workspace;
		view: EditorView | null;
		onreview: () => void;
		onclose: () => void;
	}

	let { workspace, view, onreview, onclose }: Props = $props();
	const assistant = $derived(workspace.assistant);
	const chat = $derived(assistant.chat);
	let draft = $state('');
	let showHistory = $state(false);
	let log: HTMLDivElement | undefined = $state();
	let box: HTMLTextAreaElement | undefined = $state();
	let selectedLines = $state(0);
	let excludeSelection = $state(false);
	/** Files pointed at with `@`, shown as chips. */
	let mentions = $state<string[]>([]);
	/** The `@word` being typed before the caret, while the file list is open. */
	let mention = $state<{ query: string; start: number } | null>(null);
	let mentionIndex = $state(0);

	const MAX_MENTIONS = 10;
	const allPaths = $derived(
		workspace.files
			.filter((f) => f.kind !== 'folder')
			.map((f) => workspace.pathOf(f.id))
			.filter((p): p is string => !!p)
	);
	const matches = $derived.by(() => {
		if (!mention) return [];
		const q = mention.query.toLowerCase();
		return allPaths
			.filter((p) => !mentions.includes(p) && p.toLowerCase().includes(q))
			.sort((a, b) => {
				const an = a.toLowerCase().split('/').pop()!.startsWith(q) ? 0 : 1;
				const bn = b.toLowerCase().split('/').pop()!.startsWith(q) ? 0 : 1;
				return an - bn || a.localeCompare(b);
			})
			.slice(0, 8);
	});

	/** Opens the file list when the caret follows `@word`. */
	function trackMention() {
		if (!box) return;
		const caret = box.selectionStart ?? draft.length;
		const m = /(^|\s)@([^\s@]*)$/.exec(draft.slice(0, caret));
		if (m && mentions.length < MAX_MENTIONS) {
			const start = caret - m[2]!.length - 1;
			if (mention?.query !== m[2]) mentionIndex = 0;
			mention = { query: m[2]!, start };
		} else {
			mention = null;
		}
	}

	function pick(path: string) {
		if (!mention || !box) return;
		const caret = box.selectionStart ?? draft.length;
		const before = draft.slice(0, mention.start);
		const after = draft.slice(caret);
		draft = `${before}@${path} ${after.replace(/^ /, '')}`;
		if (!mentions.includes(path)) mentions = [...mentions, path];
		mention = null;
		const at = before.length + path.length + 2;
		requestAnimationFrame(() => {
			box?.focus();
			box?.setSelectionRange(at, at);
		});
	}

	/** The @ button: starts a mention at the caret. */
	function startMention() {
		if (!box) return;
		const caret = box.selectionStart ?? draft.length;
		const needsSpace = caret > 0 && !/\s/.test(draft[caret - 1] ?? '');
		draft = `${draft.slice(0, caret)}${needsSpace ? ' ' : ''}@${draft.slice(caret)}`;
		const at = caret + (needsSpace ? 2 : 1);
		requestAnimationFrame(() => {
			box?.focus();
			box?.setSelectionRange(at, at);
			trackMention();
		});
	}

	const MODES: { id: AssistantMode; label: string; hint: string; icon: Component }[] = [
		{
			id: 'agent',
			label: 'Agent',
			hint: 'Writes in your document as you watch',
			icon: PenLineIcon
		},
		{
			id: 'suggest',
			label: 'Suggest',
			hint: 'Proposes changes you accept or reject',
			icon: GitPullRequestArrowIcon
		},
		{
			id: 'ask',
			label: 'Ask',
			hint: 'Answers without changing anything',
			icon: MessageCircleQuestionIcon
		}
	];
	const mode = $derived(MODES.find((m) => m.id === assistant.effectiveMode) ?? MODES[0]!);

	$effect(() => {
		void aiModels.load();
	});

	$effect(() => {
		void workspace.assistant.loadList();
		if (!workspace.ai.status) void workspace.ai.refresh();
	});

	// The selection chip follows the editor; a new selection is included again.
	$effect(() => {
		const v = view;
		if (!v) {
			selectedLines = 0;
			return;
		}
		const update = () => {
			const { from, to } = v.state.selection.main;
			const lines =
				to > from ? v.state.doc.lineAt(to).number - v.state.doc.lineAt(from).number + 1 : 0;
			if (lines !== selectedLines) excludeSelection = false;
			selectedLines = lines;
		};
		update();
		v.dom.addEventListener('keyup', update);
		v.dom.addEventListener('mouseup', update);
		return () => {
			v.dom.removeEventListener('keyup', update);
			v.dom.removeEventListener('mouseup', update);
		};
	});

	// Keep the newest output in view while it streams.
	$effect(() => {
		const last = chat.messages.at(-1);
		void last?.parts.length;
		void JSON.stringify(last?.parts.at(-1) ?? null).length;
		if (log) log.scrollTop = log.scrollHeight;
	});

	// The box grows with its text, up to a limit.
	$effect(() => {
		void draft;
		if (!box) return;
		box.style.height = 'auto';
		box.style.height = `${Math.min(box.scrollHeight, 200)}px`;
	});

	const openFile = $derived(workspace.openId ? workspace.pathOf(workspace.openId) : null);

	function context(): EditorContext {
		let selection: string | null = null;
		let lines = 0;
		if (view && !excludeSelection) {
			const { from, to } = view.state.selection.main;
			if (to > from) {
				selection = view.state.doc.sliceString(from, to);
				lines = selectedLines;
			}
		}
		return { file: openFile, selection, lines, files: [...mentions] };
	}

	function send() {
		const text = draft.trim();
		if (!text || !workspace.ai.available) return;
		const ctx = context();
		draft = '';
		mentions = [];
		mention = null;
		showHistory = false;
		void assistant.send(text, ctx);
	}

	function keydown(event: KeyboardEvent) {
		if (mention && matches.length) {
			if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
				event.preventDefault();
				const step = event.key === 'ArrowDown' ? 1 : -1;
				mentionIndex = (mentionIndex + step + matches.length) % matches.length;
				return;
			}
			if ((event.key === 'Enter' || event.key === 'Tab') && !event.isComposing) {
				event.preventDefault();
				pick(matches[mentionIndex] ?? matches[0]!);
				return;
			}
		}
		if (mention && event.key === 'Escape') {
			event.preventDefault();
			mention = null;
			return;
		}
		if (event.key === 'Enter' && !event.shiftKey && !event.isComposing) {
			event.preventDefault();
			send();
		}
	}

	const examples = [
		'Fix the compile errors',
		'Write an introduction from my notes',
		'Add a table comparing the three methods',
		'Check this section for LaTeX mistakes'
	];

	const spent = $derived(
		chat.messages.findLast((m) => m.role === 'assistant')?.metadata?.millicredits
	);
</script>

<section
	class="bg-background @container flex h-full min-h-0 min-w-0 flex-col text-sm"
	data-testid="assistant"
	aria-label="AI assistant"
>
	<header class="flex h-11 shrink-0 items-center gap-0.5 border-b pr-1.5 pl-3">
		<NibIcon class="text-foreground size-4 shrink-0" />
		<h2 class="min-w-0 flex-1 truncate text-[13px] font-medium">
			{showHistory
				? 'Conversations'
				: (assistant.conversations.find((c) => c.id === assistant.conversationId)?.title ??
					'Assistant')}
		</h2>
		<button
			class={[
				'text-muted-foreground hover:bg-accent hover:text-foreground grid size-7 place-items-center rounded-md',
				showHistory && 'bg-accent text-foreground'
			]}
			aria-label="Conversation history"
			aria-pressed={showHistory}
			title="Conversation history"
			onclick={() => (showHistory = !showHistory)}
		>
			<HistoryIcon class="size-4" />
		</button>
		<button
			class="text-muted-foreground hover:bg-accent hover:text-foreground grid size-7 place-items-center rounded-md"
			aria-label="New conversation"
			title="New conversation"
			onclick={() => {
				assistant.newChat();
				showHistory = false;
				box?.focus();
			}}
		>
			<PlusIcon class="size-4" />
		</button>
		<button
			class="text-muted-foreground hover:bg-accent hover:text-foreground grid size-7 place-items-center rounded-md"
			aria-label="Close assistant"
			title="Close"
			onclick={onclose}
		>
			<XIcon class="size-4" />
		</button>
	</header>

	{#if showHistory}
		<ul class="min-h-0 flex-1 overflow-auto p-1.5" aria-label="Past conversations">
			{#if assistant.conversations.length === 0}
				<li class="text-muted-foreground px-2 py-3 text-xs">No conversations yet.</li>
			{/if}
			{#each assistant.conversations as c (c.id)}
				<li class="group flex items-center rounded-md hover:bg-accent">
					<button
						class="min-w-0 flex-1 px-2 py-1.5 text-left"
						onclick={() => {
							void assistant.open(c.id);
							showHistory = false;
						}}
					>
						<span class="block truncate text-[13px]">{c.title}</span>
						<span class="text-muted-foreground block text-[11px]">
							{formatRelative(c.updated_at)}
						</span>
					</button>
					<button
						class="text-muted-foreground hover:text-foreground mr-1 grid size-7 shrink-0 place-items-center rounded-md opacity-0 group-hover:opacity-100 focus-visible:opacity-100"
						aria-label="Delete conversation {c.title}"
						title="Delete"
						onclick={() => assistant.remove(c.id)}
					>
						<TrashIcon class="size-3.5" />
					</button>
				</li>
			{/each}
		</ul>
	{:else}
		<div class="min-h-0 flex-1 overflow-auto px-3 py-3" bind:this={log} data-testid="assistant-log">
			{#if chat.messages.length === 0}
				<div class="flex h-full flex-col justify-end gap-3 pb-2">
					<div>
						<p class="text-[13px] font-medium">What should we work on?</p>
						<p class="text-muted-foreground mt-1 text-xs leading-relaxed">
							{mode.hint}. It reads your files, compiles and checks packages on its own.
						</p>
					</div>
					<div class="flex flex-col gap-1">
						{#each examples as example (example)}
							<button
								class="hover:bg-accent text-muted-foreground hover:text-foreground rounded-md border px-2.5 py-1.5 text-left text-xs"
								onclick={() => {
									draft = example;
									box?.focus();
								}}
							>
								{example}
							</button>
						{/each}
					</div>
				</div>
			{/if}
			<div class="space-y-4">
				{#each chat.messages as m, mi (m.id)}
					{#if m.role === 'user'}
						<div class="bg-muted/60 rounded-lg border px-3 py-2" data-testid="assistant-question">
							{#if m.metadata?.file || m.metadata?.lines}
								<div class="mb-1.5 flex flex-wrap gap-1">
									{#if m.metadata?.file}
										<span
											class="bg-background text-muted-foreground inline-flex h-5 items-center gap-1 rounded border px-1.5 text-[11px]"
										>
											<FileTextIcon class="size-3" />{m.metadata.file.split('/').pop()}
										</span>
									{/if}
									{#if m.metadata?.lines}
										<span
											class="bg-background text-muted-foreground inline-flex h-5 items-center gap-1 rounded border px-1.5 text-[11px]"
										>
											<TextSelectIcon class="size-3" />{m.metadata.lines} line{m.metadata.lines ===
											1
												? ''
												: 's'}
										</span>
									{/if}
								</div>
							{/if}
							{#each m.parts as p, i (i)}
								{#if p.type === 'text'}<p class="text-[13px] whitespace-pre-wrap">{p.text}</p>{/if}
							{/each}
						</div>
					{:else}
						<div class="space-y-2" data-testid="assistant-answer">
							<ul class="space-y-0.5 empty:hidden" data-testid="assistant-steps">
								{#each m.parts as p, i (i)}
									{#if p.type === 'dynamic-tool'}
										<AssistantStep part={p} {workspace} />
									{/if}
								{/each}
							</ul>
							{#each m.parts as p, i (i)}
								{#if p.type === 'text' && p.text.trim()}
									<div
										class="assistant-md text-[13px] leading-relaxed"
										data-testid="assistant-text"
									>
										<Markdown md={p.text} />
									</div>
								{:else if p.type === 'data-suggestions'}
									<div class="flex items-center gap-2 rounded-md border px-2.5 py-1.5 text-xs">
										<GitPullRequestArrowIcon class="text-muted-foreground size-3.5" />
										<span class="flex-1">
											Suggested {p.data.count} change{p.data.count === 1 ? '' : 's'} in {p.data.files.join(
												', '
											)}
										</span>
										<button class="font-medium hover:underline" onclick={onreview}>
											Review {p.data.count} suggestion{p.data.count === 1 ? '' : 's'}
										</button>
									</div>
								{:else if p.type === 'data-undo'}
									<div
										class="flex items-center gap-2 rounded-md border px-2.5 py-1.5 text-xs"
										data-testid="assistant-changes"
									>
										<CheckIcon class="size-3.5 text-emerald-600" />
										<span class="text-muted-foreground flex-1">
											{p.data.undone
												? 'Changes undone'
												: `Changed ${p.data.files.length ? p.data.files.join(', ') : 'your document'}`}
										</span>
										{#if !p.data.undone && workspace.canEdit}
											<button
												class="inline-flex items-center gap-1 font-medium hover:underline"
												onclick={() => assistant.undo(p.data.message_id)}
											>
												<Undo2Icon class="size-3.5" /> Undo
											</button>
										{/if}
									</div>
								{/if}
							{/each}
							{#if assistant.running && mi === chat.messages.length - 1}
								<div class="text-muted-foreground flex items-center gap-2 text-xs" role="status">
									<span class="size-1.5 animate-pulse rounded-full bg-amber-500"></span>
									Working…
								</div>
							{/if}
						</div>
					{/if}
				{/each}
				{#if chat.status === 'submitted' && chat.messages.at(-1)?.role === 'user'}
					<div class="text-muted-foreground flex items-center gap-2 text-xs" role="status">
						<span class="size-1.5 animate-pulse rounded-full bg-amber-500"></span>
						Thinking…
					</div>
				{/if}
				{#if assistant.error}
					<p
						class="border-destructive/30 bg-destructive/5 text-destructive rounded-md border px-2.5 py-2 text-xs"
						role="alert"
					>
						{assistant.error}
					</p>
				{/if}
			</div>
		</div>
	{/if}

	<form
		class="shrink-0 p-2 pt-0"
		onsubmit={(e) => {
			e.preventDefault();
			send();
		}}
	>
		<div
			class="bg-background focus-within:border-ring focus-within:ring-ring/30 relative rounded-lg border shadow-xs focus-within:ring-2"
		>
			{#if mention && matches.length}
				<ul
					class="bg-popover text-popover-foreground absolute right-0 bottom-full left-0 z-20 mb-1 max-h-56 overflow-auto rounded-md border p-1 shadow-md"
					role="listbox"
					aria-label="Files"
					data-testid="mention-list"
				>
					{#each matches as path, i (path)}
						<li role="option" aria-selected={i === mentionIndex}>
							<button
								type="button"
								class={[
									'flex w-full min-w-0 items-center gap-1.5 rounded px-2 py-1 text-left text-[12px]',
									i === mentionIndex ? 'bg-accent text-accent-foreground' : 'hover:bg-accent'
								]}
								onmousedown={(e) => {
									e.preventDefault();
									pick(path);
								}}
							>
								<FileTextIcon class="text-muted-foreground size-3.5 shrink-0" />
								<span class="truncate">{path}</span>
							</button>
						</li>
					{/each}
				</ul>
			{/if}
			<textarea
				bind:this={box}
				bind:value={draft}
				rows="2"
				class="placeholder:text-muted-foreground block max-h-[200px] w-full resize-none bg-transparent px-3 pt-2.5 pb-1 text-[13px] outline-none disabled:opacity-50"
				placeholder={assistant.running ? 'Queue another message…' : 'Ask or describe a change…'}
				aria-label="Message to the assistant"
				onkeydown={keydown}
				oninput={trackMention}
				onclick={trackMention}
				onblur={() => (mention = null)}
				disabled={!workspace.ai.available}></textarea>
			<div class="flex min-w-0 items-center gap-1 px-1.5 pb-1.5">
				{#if openFile}
					<span
						class="text-muted-foreground inline-flex h-6 max-w-28 min-w-0 items-center gap-1 rounded-md px-1.5 text-[11px] whitespace-nowrap"
						title="The assistant sees the open file"
					>
						<FileTextIcon class="size-3 shrink-0" /><span class="truncate">
							{openFile.split('/').pop()}
						</span>
					</span>
				{/if}
				{#each mentions as path (path)}
					<span
						class="bg-muted text-muted-foreground inline-flex h-6 max-w-32 min-w-0 items-center gap-1 rounded-md pr-0.5 pl-1.5 text-[11px] whitespace-nowrap"
						title={path}
						data-testid="assistant-mention"
					>
						<AtSignIcon class="size-3 shrink-0" /><span class="truncate">
							{path.split('/').pop()}
						</span>
						<button
							type="button"
							class="hover:text-foreground grid size-4 shrink-0 place-items-center rounded"
							aria-label="Leave {path} out"
							onclick={() => (mentions = mentions.filter((p) => p !== path))}
						>
							<XIcon class="size-3" />
						</button>
					</span>
				{/each}
				{#if selectedLines > 0 && !excludeSelection}
					<span
						class="bg-muted text-muted-foreground inline-flex h-6 shrink-0 items-center gap-1 rounded-md pr-0.5 pl-1.5 text-[11px] whitespace-nowrap"
						data-testid="assistant-selection"
					>
						<TextSelectIcon class="size-3" />{selectedLines} line{selectedLines === 1 ? '' : 's'}
						<button
							type="button"
							class="hover:text-foreground grid size-4 place-items-center rounded"
							aria-label="Leave the selection out"
							onclick={() => (excludeSelection = true)}
						>
							<XIcon class="size-3" />
						</button>
					</span>
				{/if}
				<span class="flex-1"></span>
				<button
					type="button"
					class="text-muted-foreground hover:bg-accent hover:text-foreground grid size-6 shrink-0 place-items-center rounded-md disabled:opacity-50"
					aria-label="Point at a file"
					title="Point at a file (@)"
					disabled={!workspace.ai.available || mentions.length >= MAX_MENTIONS}
					onclick={startMention}
				>
					<AtSignIcon class="size-3.5" />
				</button>
				<ModelPicker slot="agent" kind="text" label="Model" compact />
				<DropdownMenu>
					<DropdownMenuTrigger>
						{#snippet child({ props })}
							<button
								{...props}
								type="button"
								class="text-muted-foreground hover:bg-accent hover:text-foreground inline-flex h-6 shrink-0 items-center gap-1 rounded-md px-1.5 text-[11px] whitespace-nowrap"
								aria-label="Mode: {mode.label}"
								title={mode.hint}
							>
								<mode.icon class="size-3.5" /><span class="hidden @[18rem]:inline">
									{mode.label}
								</span><ChevronDownIcon class="size-3" />
							</button>
						{/snippet}
					</DropdownMenuTrigger>
					<DropdownMenuContent align="end" class="w-64">
						{#each MODES as m (m.id)}
							<DropdownMenuItem
								disabled={(m.id !== 'ask' && !workspace.canSuggest) ||
									(m.id === 'agent' && !workspace.canEdit)}
								onSelect={() => (assistant.mode = m.id)}
							>
								<m.icon class="size-4" />
								<span class="flex flex-col">
									<span class="text-[13px]">{m.label}</span>
									<span class="text-muted-foreground text-[11px]">{m.hint}</span>
								</span>
								{#if m.id === mode.id}<CheckIcon class="ml-auto size-4" />{/if}
							</DropdownMenuItem>
						{/each}
						<DropdownMenuItem onSelect={() => (assistant.follow = !assistant.follow)}>
							<EyeIcon class="size-4" />
							<span class="text-[13px]">Follow edits in the editor</span>
							{#if assistant.follow}<CheckIcon class="ml-auto size-4" />{/if}
						</DropdownMenuItem>
					</DropdownMenuContent>
				</DropdownMenu>
				{#if assistant.running && !draft.trim()}
					<button
						type="button"
						class="bg-foreground text-background grid size-7 shrink-0 place-items-center rounded-md hover:opacity-90"
						aria-label="Stop"
						title="Stop"
						onclick={() => assistant.stop()}
					>
						<SquareIcon class="size-3 fill-current" />
					</button>
				{:else}
					<button
						type="submit"
						class="bg-primary text-primary-foreground grid size-7 shrink-0 place-items-center rounded-md hover:opacity-90 disabled:opacity-40"
						aria-label="Send"
						title="Send (Enter)"
						disabled={!draft.trim() || !workspace.ai.available}
					>
						<ArrowUpIcon class="size-4" />
					</button>
				{/if}
			</div>
		</div>
		<p class="text-muted-foreground mt-1 h-4 px-1 text-[11px]" data-testid="assistant-credits">
			{#if workspace.ai.status && !workspace.ai.available}
				AI is not available here.
			{:else if workspace.ai.status?.own_key}
				Paid with your OpenRouter key.
			{:else if spent != null}
				Used {credits(spent)} credits.
			{/if}
		</p>
	</form>
</section>

<style>
	.assistant-md :global(p) {
		margin: 0 0 0.5rem;
	}
	.assistant-md :global(p:last-child) {
		margin-bottom: 0;
	}
	.assistant-md :global(ul),
	.assistant-md :global(ol) {
		margin: 0 0 0.5rem;
		padding-left: 1.25rem;
	}
	.assistant-md :global(ul) {
		list-style: disc;
	}
	.assistant-md :global(ol) {
		list-style: decimal;
	}
	.assistant-md :global(code) {
		font-family: var(--font-mono, ui-monospace, monospace);
		font-size: 0.85em;
		background: var(--color-muted);
		border-radius: 0.25rem;
		padding: 0.05rem 0.3rem;
	}
	.assistant-md :global(pre) {
		background: var(--color-muted);
		border: 1px solid var(--color-border);
		border-radius: 0.375rem;
		padding: 0.5rem 0.625rem;
		overflow-x: auto;
		margin: 0 0 0.5rem;
		font-size: 12px;
		line-height: 1.45;
	}
	.assistant-md :global(pre code) {
		background: none;
		padding: 0;
	}
	.assistant-md :global(h1),
	.assistant-md :global(h2),
	.assistant-md :global(h3) {
		font-weight: 600;
		margin: 0.75rem 0 0.25rem;
		font-size: 13px;
	}
	.assistant-md :global(a) {
		text-decoration: underline;
	}
</style>
