<script lang="ts">
	import NibIcon from '#lib/icons/nib-icon.svelte';
	import type { EditorView } from '@codemirror/view';
	import {
		Button,
		DropdownMenu,
		DropdownMenuContent,
		DropdownMenuItem,
		DropdownMenuSeparator,
		DropdownMenuTrigger
	} from '@texink/ui';

	import { credits, type QuickRequest, selectionRequest } from './ai.svelte.ts';
	import type { Workspace } from './workspace.svelte.ts';

	// The AI menu in the editor toolbar: quick actions on the selection or at the cursor.

	let { view, workspace }: { view: EditorView | null; workspace: Workspace } = $props();
	const ai = $derived(workspace.ai);

	$effect(() => {
		void ai.refresh();
	});

	const REASONS: Record<string, string> = {
		not_configured: 'AI is not set up on this server. Add your own key under Account, AI.',
		disabled_by_user: 'AI is turned off in your preferences.',
		disabled_by_team: 'AI is turned off for this team.',
		no_credits: 'No AI credits left this month.'
	};

	type Simple = 'rephrase' | 'shorten' | 'complete' | 'table' | 'translate' | 'ask';

	function start(action: Simple) {
		const fileId = workspace.openId;
		if (!view || !fileId) return;
		const sel = selectionRequest(view, fileId);
		const base: QuickRequest = {
			action,
			selection: sel.selection,
			before: sel.before,
			after: sel.after,
			file: workspace.pathOf(fileId),
			question: null,
			language: null,
			error: null
		};
		const hasSelection = sel.selection.trim().length > 0;
		switch (action) {
			case 'rephrase':
				return ai.run(base, 'Rephrase', sel.target);
			case 'shorten':
				return ai.run(base, 'Shorten', sel.target);
			case 'translate':
				return ai.ask(base, 'Translate', sel.target, 'language', 'Into which language?', 'French');
			case 'complete':
				// Continue from the cursor: insert, replacing nothing.
				return ai.run({ ...base, selection: '' }, 'Continue writing', {
					...sel.target,
					to: sel.target.from,
					original: ''
				});
			case 'table': {
				const target = { ...sel.target, block: true };
				if (hasSelection) return ai.run(base, 'Make a table', target);
				return ai.ask(
					base,
					'Make a table',
					{ ...target, original: '', to: target.from },
					'question',
					'Describe the table',
					'Three columns: method, accuracy, time; four rows'
				);
			}
			case 'ask':
				return ai.ask(
					base,
					'Ask about this',
					null,
					'question',
					hasSelection ? 'Your question about the selected text' : 'Your question',
					'What does this paragraph claim?'
				);
		}
	}

	const needsSelection = (action: Simple) =>
		['rephrase', 'shorten', 'translate'].includes(action) &&
		!(view && !view.state.selection.main.empty);
	const editing = (action: Simple) => action !== 'ask';

	const items: { action: Simple; label: string }[] = [
		{ action: 'ask', label: 'Ask about this…' },
		{ action: 'rephrase', label: 'Rephrase selection' },
		{ action: 'shorten', label: 'Shorten selection' },
		{ action: 'translate', label: 'Translate selection…' },
		{ action: 'complete', label: 'Continue writing' },
		{ action: 'table', label: 'Make a table…' }
	];
</script>

<DropdownMenu>
	<DropdownMenuTrigger>
		{#snippet child({ props })}
			<Button {...props} variant="ghost" size="sm" class="gap-1.5 px-2" aria-label="AI">
				<NibIcon class="size-4" /> AI
			</Button>
		{/snippet}
	</DropdownMenuTrigger>
	<DropdownMenuContent align="start" class="w-64">
		<div class="text-muted-foreground px-2 py-1.5 text-xs" data-testid="ai-menu-status">
			{#if !ai.status}
				Checking AI…
			{:else if !ai.available}
				{REASONS[ai.status.reason ?? ''] ?? 'AI is not available.'}
				{#if ai.status.reason === 'no_credits'}
					<a class="underline" href="/account/plan">See plans</a> or
					<a class="underline" href="/account/ai">use your own key</a>
				{/if}
			{:else if ai.status.own_key}
				Paid with your OpenRouter key
			{:else}
				{credits(ai.status.credits.remaining_millicredits)} credits left{ai.status.team_pool
					? ' (team)'
					: ''}
			{/if}
		</div>
		<DropdownMenuSeparator />
		{#each items as item (item.action)}
			<DropdownMenuItem
				disabled={!ai.available ||
					!view ||
					needsSelection(item.action) ||
					(editing(item.action) && !workspace.canType)}
				onSelect={() => start(item.action)}
			>
				{item.label}
			</DropdownMenuItem>
		{/each}
		<DropdownMenuSeparator />
		<DropdownMenuItem
			disabled={!ai.available || !workspace.canType}
			onSelect={() => workspace.figures.start('figure', view)}
		>
			Draw a figure…
		</DropdownMenuItem>
		<DropdownMenuItem
			disabled={!ai.available ||
				!workspace.canEdit ||
				!['editor', 'owner'].includes(workspace.role)}
			onSelect={() => workspace.figures.start('image', view)}
		>
			Generate an image…
		</DropdownMenuItem>
	</DropdownMenuContent>
</DropdownMenu>
