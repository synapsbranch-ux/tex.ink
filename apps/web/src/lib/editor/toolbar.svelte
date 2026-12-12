<script lang="ts">
	import BoldIcon from '@lucide/svelte/icons/bold';
	import CodeIcon from '@lucide/svelte/icons/code';
	import ImageIcon from '@lucide/svelte/icons/image';
	import ItalicIcon from '@lucide/svelte/icons/italic';
	import LinkIcon from '@lucide/svelte/icons/link';
	import ListIcon from '@lucide/svelte/icons/list';
	import ListOrderedIcon from '@lucide/svelte/icons/list-ordered';
	import MessageSquarePlusIcon from '@lucide/svelte/icons/message-square-plus';
	import PackageIcon from '@lucide/svelte/icons/package';
	import QuoteIcon from '@lucide/svelte/icons/quote';
	import RadicalIcon from '@lucide/svelte/icons/radical';
	import SigmaIcon from '@lucide/svelte/icons/sigma';
	import TableIcon from '@lucide/svelte/icons/table';
	import TagIcon from '@lucide/svelte/icons/tag';
	import UnderlineIcon from '@lucide/svelte/icons/underline';
	import FileDownIcon from '@lucide/svelte/icons/file-down';
	import type { EditorView } from '@codemirror/view';
	import { ACTIONS, type Action, shortcutLabel } from '@texink/editor';
	import { Separator } from '@texink/ui';
	import type { Component } from 'svelte';

	import AiMenu from './ai-menu.svelte';
	import type { Workspace } from './workspace.svelte.ts';

	interface Props {
		view: EditorView | null;
		disabled: boolean;
		visual: boolean;
		onvisual: (visual: boolean) => void;
		ontool: (tool: 'table' | 'formula' | 'markdown' | 'packages') => void;
		workspace: Workspace;
	}

	let { view, disabled, visual, onvisual, ontool, workspace }: Props = $props();

	const ICONS: Record<string, Component> = {
		bold: BoldIcon,
		italic: ItalicIcon,
		underline: UnderlineIcon,
		code: CodeIcon,
		list: ListIcon,
		'list-ordered': ListOrderedIcon,
		sigma: SigmaIcon,
		link: LinkIcon,
		ref: TagIcon,
		quote: QuoteIcon,
		image: ImageIcon
	};

	const mac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform);
	const groups = ['format', 'structure', 'math', 'insert'] as const;
	const buttons = (group: string) =>
		ACTIONS.filter((a) => a.group === group && a.icon && a.icon !== 'table');

	let tick = $state(0);
	// Re-evaluate active states when the selection moves.
	$effect(() => {
		if (!view) return;
		const dom = view.dom;
		const bump = () => tick++;
		dom.addEventListener('keyup', bump);
		dom.addEventListener('mouseup', bump);
		return () => {
			dom.removeEventListener('keyup', bump);
			dom.removeEventListener('mouseup', bump);
		};
	});

	function active(action: Action): boolean {
		void tick;
		return !!view && !!action.active?.(view.state);
	}

	function run(action: Action) {
		if (!view) return;
		action.run(view);
		view.focus();
	}

	const title = (a: Action) =>
		a.shortcut ? `${a.label} (${shortcutLabel(a.shortcut, mac)})` : a.label;
</script>

<div
	class="flex items-center gap-0.5 overflow-x-auto border-b px-2 py-1"
	role="toolbar"
	aria-label="Formatting"
>
	<div class="bg-muted mr-2 flex rounded-md p-0.5 text-xs" role="group" aria-label="Editor mode">
		<button
			class={['rounded px-2 py-0.5', !visual && 'bg-background shadow-sm']}
			aria-pressed={!visual}
			onclick={() => onvisual(false)}
		>
			Code
		</button>
		<button
			class={['rounded px-2 py-0.5', visual && 'bg-background shadow-sm']}
			aria-pressed={visual}
			onclick={() => onvisual(true)}
		>
			Visual
		</button>
	</div>
	{#if workspace.canSuggest}
		<div
			class="bg-muted mr-2 flex rounded-md p-0.5 text-xs"
			role="group"
			aria-label="Track changes"
		>
			<button
				class={[
					'rounded px-2 py-0.5 disabled:opacity-50',
					!workspace.suggesting && 'bg-background shadow-sm'
				]}
				aria-pressed={!workspace.suggesting}
				disabled={workspace.readOnly}
				title={workspace.readOnly ? 'Reviewers can only suggest changes' : 'Edit the text directly'}
				onclick={() => (workspace.suggestMode = false)}
			>
				Editing
			</button>
			<button
				class={['rounded px-2 py-0.5', workspace.suggesting && 'bg-background shadow-sm']}
				aria-pressed={workspace.suggesting}
				title="Typing becomes suggestions that an editor accepts or rejects"
				onclick={() => (workspace.suggestMode = true)}
			>
				Suggesting
			</button>
		</div>
	{/if}
	<AiMenu {view} {workspace} />
	{#if workspace.canComment}
		<button
			class="hover:bg-accent rounded p-1.5 disabled:opacity-40"
			title="Comment on the selection (Ctrl+Alt+M)"
			aria-label="Add comment"
			disabled={!view || workspace.status !== 'connected'}
			onclick={() => view && workspace.comments.startFromView(view)}
		>
			<MessageSquarePlusIcon class="size-4" />
		</button>
	{/if}
	<Separator orientation="vertical" class="mx-1 h-5" />
	{#each groups as group, gi (group)}
		{#if gi > 0}<Separator orientation="vertical" class="mx-1 h-5" />{/if}
		{#each buttons(group) as action (action.id)}
			{@const Icon = ICONS[action.icon ?? '']}
			<button
				class={[
					'hover:bg-accent rounded p-1.5 disabled:opacity-40',
					active(action) && 'bg-accent text-accent-foreground'
				]}
				title={title(action)}
				aria-label={action.label}
				aria-pressed={action.active ? active(action) : undefined}
				{disabled}
				onclick={() => run(action)}
			>
				{#if Icon}<Icon class="size-4" />{/if}
			</button>
		{/each}
	{/each}
	<Separator orientation="vertical" class="mx-1 h-5" />
	<button
		class="hover:bg-accent rounded p-1.5 disabled:opacity-40"
		title="Formula editor"
		aria-label="Formula editor"
		{disabled}
		onclick={() => ontool('formula')}
	>
		<RadicalIcon class="size-4" />
	</button>
	<button
		class="hover:bg-accent rounded p-1.5 disabled:opacity-40"
		title="Insert a table"
		aria-label="Insert a table"
		{disabled}
		onclick={() => ontool('table')}
	>
		<TableIcon class="size-4" />
	</button>
	<button
		class="hover:bg-accent rounded p-1.5 disabled:opacity-40"
		title="Paste Markdown as LaTeX"
		aria-label="Paste Markdown as LaTeX"
		{disabled}
		onclick={() => ontool('markdown')}
	>
		<FileDownIcon class="size-4" />
	</button>
	<button
		class="hover:bg-accent rounded p-1.5 disabled:opacity-40"
		title="Packages"
		aria-label="Packages"
		onclick={() => ontool('packages')}
	>
		<PackageIcon class="size-4" />
	</button>
</div>
