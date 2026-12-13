<script lang="ts">
	import type { EditorView } from '@codemirror/view';
	import CircleAlertIcon from '@lucide/svelte/icons/circle-alert';
	import CircleCheckIcon from '@lucide/svelte/icons/circle-check';
	import CloudOffIcon from '@lucide/svelte/icons/cloud-off';
	import GitBranchIcon from '@lucide/svelte/icons/git-branch';
	import KeyRoundIcon from '@lucide/svelte/icons/key-round';
	import LoaderIcon from '@lucide/svelte/icons/loader-circle';
	import RadioIcon from '@lucide/svelte/icons/radio';
	import TriangleAlertIcon from '@lucide/svelte/icons/triangle-alert';
	import UsersIcon from '@lucide/svelte/icons/users';
	import { cn } from '@texink/ui';

	import { credits } from './ai.svelte.ts';
	import type { Workspace } from './workspace.svelte.ts';

	// The thin bar at the bottom, like VS Code's: sync and compile state on
	// the left (click the problems to open the log), cursor and mode on the right.

	let {
		workspace,
		view,
		onlog,
		ongit
	}: {
		workspace: Workspace;
		view: EditorView | null;
		onlog: () => void;
		ongit: () => void;
	} = $props();

	let cursor = $state<{ line: number; col: number; selected: number } | null>(null);

	// CodeMirror keeps a native selection, so selection changes reach the document.
	$effect(() => {
		const v = view;
		if (!v) {
			cursor = null;
			return;
		}
		const read = () => {
			const range = v.state.selection.main;
			const line = v.state.doc.lineAt(range.head);
			cursor = {
				line: line.number,
				col: range.head - line.from + 1,
				selected: range.to - range.from
			};
		};
		read();
		const events = ['keyup', 'mouseup', 'input', 'focus'] as const;
		events.forEach((e) => v.dom.addEventListener(e, read));
		document.addEventListener('selectionchange', read);
		return () => {
			events.forEach((e) => v.dom.removeEventListener(e, read));
			document.removeEventListener('selectionchange', read);
		};
	});

	// The branch shows when the project is linked to GitHub.
	$effect(() => {
		if (workspace.project && !workspace.git.info) void workspace.git.load();
	});

	const compile = $derived(workspace.compile);
	const errors = $derived(compile?.entries.filter((e) => e.level === 'error').length ?? 0);
	const warnings = $derived(compile?.entries.filter((e) => e.level === 'warning').length ?? 0);
	const link = $derived(workspace.git.linked);
	const ai = $derived(workspace.ai.status);
	const people = $derived(
		new Set(workspace.peers.map((p) => p.user.id ?? String(p.clientId))).size
	);
	const item =
		'hover:bg-foreground/10 flex h-full shrink-0 items-center gap-1 rounded-sm px-1.5 transition-colors';
</script>

<footer
	class="bg-muted/50 text-muted-foreground flex h-6 shrink-0 items-center gap-0.5 border-t px-1 text-[11px] leading-none"
	aria-label="Status"
	data-testid="status-bar"
>
	{#if workspace.status === 'offline'}
		<span class={cn(item, 'text-amber-600 dark:text-amber-400')}>
			<CloudOffIcon class="size-3" /> Offline, saving locally
		</span>
	{:else if workspace.status === 'connected'}
		<span class={item} title="Changes are saved as you type">
			<RadioIcon class="size-3" /> Live
		</span>
	{:else}
		<span class={item}><LoaderIcon class="size-3 animate-spin" /> Connecting</span>
	{/if}
	{#if link}
		<button
			class={item}
			onclick={ongit}
			title={`${link.owner}/${link.repo}`}
			data-testid="status-branch"
		>
			<GitBranchIcon class="size-3" />
			{link.branch}{#if link.behind}<span aria-label="changes to pull">↓</span>{/if}
		</button>
	{/if}
	<button class={item} onclick={onlog} title="Show the compile log" data-testid="status-problems">
		{#if workspace.compiling}
			<LoaderIcon class="size-3 animate-spin" /> Compiling
		{:else if !compile}
			No compile yet
		{:else}
			{#if errors === 0 && compile.status === 'succeeded'}
				<CircleCheckIcon class="size-3 text-emerald-600 dark:text-emerald-400" />
			{:else}
				<CircleAlertIcon class={cn('size-3', errors && 'text-destructive')} />
			{/if}
			{errors}
			<TriangleAlertIcon class={cn('ml-1 size-3', warnings && 'text-amber-500')} />
			{warnings}
		{/if}
	</button>
	{#if people}
		<span
			class={item}
			title={`You and ${[...new Set(workspace.peers.map((p) => p.user.name))].join(', ')}`}
		>
			<UsersIcon class="size-3" />
			{people + 1}
		</span>
	{/if}

	<span class="ml-auto"></span>
	{#if cursor}
		<span class={item} data-testid="status-cursor">
			Ln {cursor.line}, Col {cursor.col}{#if cursor.selected}&nbsp;({cursor.selected} selected){/if}
		</span>
	{/if}
	{#if workspace.openEntry?.kind === 'doc'}
		<span class={cn(item, 'hidden sm:flex')}>LaTeX</span>
	{/if}
	{#if workspace.project}
		<span class={cn(item, 'hidden sm:flex')}>
			{workspace.suggesting ? 'Suggesting' : workspace.canEdit ? 'Editing' : 'Read only'}
		</span>
	{/if}
	{#if ai?.available}
		<a class={cn(item, 'hidden md:flex')} href={ai.own_key ? '/account/ai' : '/account/plan'}>
			{#if ai.own_key}
				<KeyRoundIcon class="size-3" /> Own AI key
			{:else}
				AI: {credits(ai.credits.remaining_millicredits)} credits
			{/if}
		</a>
	{/if}
</footer>
