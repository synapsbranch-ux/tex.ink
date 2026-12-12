<script lang="ts">
	import type { EditorView } from '@codemirror/view';
	import CheckIcon from '@lucide/svelte/icons/check';
	import PlusIcon from '@lucide/svelte/icons/plus';
	import SendIcon from '@lucide/svelte/icons/send';
	import SparklesIcon from '@lucide/svelte/icons/sparkles';
	import TrashIcon from '@lucide/svelte/icons/trash-2';
	import XIcon from '@lucide/svelte/icons/x';
	import { Alert, AlertDescription, Button, Spinner, Textarea } from '@texink/ui';

	import { credits } from './ai.svelte.ts';
	import type { Workspace } from './workspace.svelte.ts';

	// The AI assistant: a chat with the agent that reads the project, edits a
	// working copy, compiles it and fixes errors. Its changes arrive as
	// suggestions in the Review tab.

	interface Props {
		workspace: Workspace;
		view: EditorView | null;
		onreview: () => void;
		onclose: () => void;
	}

	let { workspace, view, onreview, onclose }: Props = $props();
	const assistant = $derived(workspace.assistant);
	let draft = $state('');
	let log: HTMLDivElement | undefined = $state();

	$effect(() => {
		void workspace.assistant.loadList();
		if (!workspace.ai.status) void workspace.ai.refresh();
	});

	// Follow the answer as it streams.
	$effect(() => {
		const last = assistant.messages.at(-1);
		void last?.content;
		void last?.steps.length;
		if (log) log.scrollTop = log.scrollHeight;
	});

	function send() {
		const text = draft;
		if (!text.trim() || assistant.running) return;
		draft = '';
		const file = workspace.openId ? workspace.pathOf(workspace.openId) : null;
		let selection: string | null = null;
		if (view) {
			const { from, to } = view.state.selection.main;
			if (to > from) selection = view.state.doc.sliceString(from, to);
		}
		void assistant.send(text, file, selection);
	}

	function keydown(event: KeyboardEvent) {
		if (event.key === 'Enter' && !event.shiftKey) {
			event.preventDefault();
			send();
		}
	}

	const examples = [
		'Fix the compile errors',
		'Add a table comparing the three methods',
		'Check my document for LaTeX mistakes'
	];
</script>

<section
	class="flex h-full min-h-0 flex-col text-sm"
	data-testid="assistant"
	aria-label="AI assistant"
>
	<header class="flex items-center gap-1 border-b px-2 py-1.5">
		<SparklesIcon class="text-primary size-4" />
		<select
			class="bg-background min-w-0 flex-1 truncate rounded border px-1 py-0.5 text-xs"
			aria-label="Conversation"
			value={assistant.conversationId ?? ''}
			onchange={(e) => {
				const id = e.currentTarget.value;
				if (id) void assistant.open(id);
				else assistant.newChat();
			}}
		>
			<option value="">New conversation</option>
			{#each assistant.conversations as c (c.id)}
				<option value={c.id}>{c.title}</option>
			{/each}
		</select>
		<Button
			variant="ghost"
			size="icon"
			aria-label="New conversation"
			onclick={() => assistant.newChat()}
		>
			<PlusIcon />
		</Button>
		{#if assistant.conversationId}
			<Button
				variant="ghost"
				size="icon"
				aria-label="Delete conversation"
				onclick={() => assistant.conversationId && assistant.remove(assistant.conversationId)}
			>
				<TrashIcon />
			</Button>
		{/if}
		<Button variant="ghost" size="icon" aria-label="Close assistant" onclick={onclose}>
			<XIcon />
		</Button>
	</header>

	<div
		class="min-h-0 flex-1 space-y-3 overflow-auto p-3"
		bind:this={log}
		data-testid="assistant-log"
	>
		{#if assistant.messages.length === 0}
			<div class="text-muted-foreground space-y-2 text-xs">
				<p>
					Ask the assistant to write, fix or explain LaTeX. It can read your files, compile and look
					up packages. Its changes arrive as suggestions you accept or reject.
				</p>
				{#each examples as example (example)}
					<button
						class="hover:bg-accent block w-full rounded border px-2 py-1 text-left"
						onclick={() => (draft = example)}
					>
						{example}
					</button>
				{/each}
			</div>
		{/if}
		{#each assistant.messages as m (m.id)}
			{#if m.role === 'user'}
				<div
					class="bg-primary text-primary-foreground ml-6 rounded-lg px-3 py-2 whitespace-pre-wrap"
				>
					{m.content}
				</div>
			{:else}
				<div class="mr-2 space-y-1.5" data-testid="assistant-answer">
					{#if m.steps.length > 0}
						<ul class="text-muted-foreground space-y-0.5 text-xs" data-testid="assistant-steps">
							{#each m.steps as step, i (i)}
								<li class="flex items-center gap-1.5">
									{#if step.ok === undefined}
										<Spinner class="size-3" />
									{:else if step.ok}
										<CheckIcon class="size-3 text-green-600" />
									{:else}
										<XIcon class="size-3 text-red-600" />
									{/if}
									<span class="truncate">{step.summary}</span>
								</li>
							{/each}
						</ul>
					{/if}
					{#if m.content}
						<div class="whitespace-pre-wrap" data-testid="assistant-text">{m.content}</div>
					{:else if assistant.running && m === assistant.messages.at(-1)}
						<Spinner class="size-4" />
					{/if}
				</div>
			{/if}
		{/each}
		{#if assistant.suggested > 0 && !assistant.running}
			<Button size="sm" variant="outline" onclick={onreview}>
				Review {assistant.suggested} suggestion{assistant.suggested === 1 ? '' : 's'}
			</Button>
		{/if}
		{#if assistant.error}
			<Alert variant="destructive"><AlertDescription>{assistant.error}</AlertDescription></Alert>
		{/if}
	</div>

	<form
		class="space-y-1 border-t p-2"
		onsubmit={(e) => {
			e.preventDefault();
			send();
		}}
	>
		<Textarea
			bind:value={draft}
			rows={3}
			placeholder="Ask the assistant…"
			aria-label="Message to the assistant"
			onkeydown={keydown}
			disabled={!workspace.ai.available}
		/>
		<div class="flex items-center justify-between gap-2">
			<span class="text-muted-foreground text-xs" data-testid="assistant-credits">
				{#if !workspace.ai.available && workspace.ai.status}
					AI is not available here.
				{:else if assistant.spent != null}
					Used {credits(assistant.spent)} credits.
				{/if}
			</span>
			{#if assistant.running}
				<Button size="sm" variant="outline" type="button" onclick={() => assistant.stop()}>
					Stop
				</Button>
			{:else}
				<Button size="sm" type="submit" disabled={!draft.trim() || !workspace.ai.available}>
					<SendIcon /> Send
				</Button>
			{/if}
		</div>
	</form>
</section>
