<script lang="ts">
	import BoldIcon from '@lucide/svelte/icons/bold';
	import CheckIcon from '@lucide/svelte/icons/check';
	import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
	import CodeIcon from '@lucide/svelte/icons/code';
	import EllipsisIcon from '@lucide/svelte/icons/ellipsis';
	import FileDownIcon from '@lucide/svelte/icons/file-down';
	import ImageIcon from '@lucide/svelte/icons/image';
	import ItalicIcon from '@lucide/svelte/icons/italic';
	import LinkIcon from '@lucide/svelte/icons/link';
	import ListIcon from '@lucide/svelte/icons/list';
	import ListOrderedIcon from '@lucide/svelte/icons/list-ordered';
	import MessageSquarePlusIcon from '@lucide/svelte/icons/message-square-plus';
	import PackageIcon from '@lucide/svelte/icons/package';
	import PencilIcon from '@lucide/svelte/icons/pencil';
	import PencilLineIcon from '@lucide/svelte/icons/pencil-line';
	import QuoteIcon from '@lucide/svelte/icons/quote';
	import RadicalIcon from '@lucide/svelte/icons/radical';
	import SigmaIcon from '@lucide/svelte/icons/sigma';
	import TableIcon from '@lucide/svelte/icons/table';
	import TagIcon from '@lucide/svelte/icons/tag';
	import UnderlineIcon from '@lucide/svelte/icons/underline';
	import type { EditorView } from '@codemirror/view';
	import { ACTIONS, type Action, shortcutLabel } from '@texink/editor';
	import {
		Button,
		DropdownMenu,
		DropdownMenuContent,
		DropdownMenuItem,
		DropdownMenuLabel,
		DropdownMenuSeparator,
		DropdownMenuTrigger
	} from '@texink/ui';
	import type { Component } from 'svelte';

	import AiMenu from './ai-menu.svelte';
	import type { Workspace } from './workspace.svelte.ts';

	// The editor toolbar. Buttons that do not fit the pane's width move, in order from
	// the end, into the "More" menu, so nothing is ever clipped or scrolled away.

	interface Props {
		view: EditorView | null;
		disabled: boolean;
		visual: boolean;
		onvisual: (visual: boolean) => void;
		ontool: (tool: 'table' | 'formula' | 'markdown' | 'packages' | 'cite') => void;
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

	const GROUP_LABELS: Record<string, string> = {
		format: 'Text',
		structure: 'Lists',
		math: 'Math',
		insert: 'Insert',
		tools: 'Tools'
	};

	const mac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform);

	interface Item {
		id: string;
		label: string;
		title: string;
		group: string;
		icon: Component;
		action?: Action;
		/** Tools open a dialog and stay usable while the document is read-only. */
		always?: boolean;
		run: () => void;
	}

	function runAction(action: Action) {
		if (!view) return;
		action.run(view);
		view.focus();
	}

	const items: Item[] = [
		...(['format', 'structure', 'math', 'insert'] as const).flatMap((group) =>
			ACTIONS.filter((a) => a.group === group && a.icon && a.icon !== 'table').map((a) => ({
				id: a.id,
				label: a.label,
				title: a.shortcut ? `${a.label} (${shortcutLabel(a.shortcut, mac)})` : a.label,
				group,
				icon: ICONS[a.icon ?? ''] ?? CodeIcon,
				action: a,
				// Citations open the search over the bibliography and Zotero.
				run: a.id === 'insert.cite' ? () => ontool('cite') : () => runAction(a)
			}))
		),
		{
			id: 'tool.formula',
			label: 'Formula editor',
			title: 'Formula editor',
			group: 'math',
			icon: RadicalIcon,
			run: () => ontool('formula')
		},
		{
			id: 'tool.table',
			label: 'Insert a table',
			title: 'Insert a table',
			group: 'insert',
			icon: TableIcon,
			run: () => ontool('table')
		},
		{
			id: 'tool.markdown',
			label: 'Paste Markdown as LaTeX',
			title: 'Paste Markdown as LaTeX',
			group: 'tools',
			icon: FileDownIcon,
			run: () => ontool('markdown')
		},
		{
			id: 'tool.packages',
			label: 'Packages',
			title: 'Packages',
			group: 'tools',
			icon: PackageIcon,
			always: true,
			run: () => ontool('packages')
		}
	];
	// Groups keep their order; items are listed group by group.
	const ordered = ['format', 'structure', 'math', 'insert', 'tools'].flatMap((g) =>
		items.filter((i) => i.group === g)
	);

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

	function active(item: Item): boolean {
		void tick;
		return !!view && !!item.action?.active?.(view.state);
	}

	// Width bookkeeping: every icon button is 32px plus a 2px gap; a group divider is 9px.
	const BUTTON = 34;
	const DIVIDER = 11;
	let width = $state(0);
	let leftWidth = $state(0);
	let rightWidth = $state(0);
	const fixedWidth = $derived(leftWidth + rightWidth);
	const visibleCount = $derived.by(() => {
		const room = width - fixedWidth - 28;
		const cost = (n: number) => {
			let total = 0;
			for (let i = 0; i < n; i++) {
				total += BUTTON;
				if (i > 0 && ordered[i]?.group !== ordered[i - 1]?.group) total += DIVIDER;
			}
			return total;
		};
		if (cost(ordered.length) <= room) return ordered.length;
		let n = ordered.length;
		// Leave room for the More button.
		while (n > 0 && cost(n) + DIVIDER + BUTTON > room) n--;
		return n;
	});
	const shown = $derived(ordered.slice(0, visibleCount));
	const hidden = $derived(ordered.slice(visibleCount));
	const compact = $derived(width > 0 && width < 420);
</script>

{#snippet modeSwitch()}
	<div
		class="bg-muted flex h-8 items-center rounded-md p-0.5 text-xs font-medium"
		role="group"
		aria-label="Editor mode"
	>
		<button
			class={[
				'h-full rounded-[5px] px-2.5 transition-colors',
				!visual
					? 'bg-background text-foreground shadow-xs'
					: 'text-muted-foreground hover:text-foreground'
			]}
			aria-pressed={!visual}
			onclick={() => onvisual(false)}
		>
			Code
		</button>
		<button
			class={[
				'h-full rounded-[5px] px-2.5 transition-colors',
				visual
					? 'bg-background text-foreground shadow-xs'
					: 'text-muted-foreground hover:text-foreground'
			]}
			aria-pressed={visual}
			onclick={() => onvisual(true)}
		>
			Visual
		</button>
	</div>
{/snippet}

{#snippet editMode()}
	{@const label = workspace.suggesting ? 'Suggesting' : 'Editing'}
	<DropdownMenu>
		<DropdownMenuTrigger>
			{#snippet child({ props })}
				<Button
					{...props}
					variant="ghost"
					size="sm"
					class={[
						'gap-1.5 px-2',
						workspace.suggesting && 'text-primary bg-primary/10 hover:bg-primary/15'
					]}
					aria-label={`Editing mode: ${label}`}
				>
					{#if workspace.suggesting}<PencilLineIcon />{:else}<PencilIcon />{/if}
					{#if !compact}<span>{label}</span>{/if}
					<ChevronDownIcon class="text-muted-foreground size-3.5" />
				</Button>
			{/snippet}
		</DropdownMenuTrigger>
		<DropdownMenuContent align="start" class="w-72">
			<DropdownMenuItem
				disabled={workspace.readOnly}
				onSelect={() => (workspace.suggestMode = false)}
				class="items-start"
			>
				<PencilIcon class="mt-0.5" />
				<div class="flex-1">
					<div>Editing</div>
					<div class="text-muted-foreground text-xs">
						{workspace.readOnly ? 'Reviewers can only suggest changes' : 'Edit the text directly'}
					</div>
				</div>
				{#if !workspace.suggesting}<CheckIcon class="mt-0.5" />{/if}
			</DropdownMenuItem>
			<DropdownMenuItem onSelect={() => (workspace.suggestMode = true)} class="items-start">
				<PencilLineIcon class="mt-0.5" />
				<div class="flex-1">
					<div>Suggesting</div>
					<div class="text-muted-foreground text-xs">
						Typing becomes suggestions that an editor accepts or rejects
					</div>
				</div>
				{#if workspace.suggesting}<CheckIcon class="mt-0.5" />{/if}
			</DropdownMenuItem>
		</DropdownMenuContent>
	</DropdownMenu>
{/snippet}

<div
	class="flex h-11 shrink-0 items-center gap-0.5 border-b px-2"
	role="toolbar"
	aria-label="Formatting"
	bind:clientWidth={width}
>
	<div class="flex shrink-0 items-center gap-1 pr-1.5" bind:clientWidth={leftWidth}>
		{@render modeSwitch()}
		{#if workspace.canSuggest}{@render editMode()}{/if}
	</div>
	<div class="flex min-w-0 flex-1 items-center gap-0.5 overflow-hidden">
		{#each shown as item, i (item.id)}
			{#if i === 0 || item.group !== shown[i - 1]?.group}
				<span class="bg-border mx-1 h-5 w-px shrink-0" aria-hidden="true"></span>
			{/if}
			<Button
				variant="ghost"
				size="icon-sm"
				class={[active(item) && 'bg-accent text-accent-foreground']}
				title={item.title}
				aria-label={item.label}
				aria-pressed={item.action?.active ? active(item) : undefined}
				disabled={disabled && !item.always}
				onclick={item.run}
			>
				<item.icon />
			</Button>
		{/each}
		{#if hidden.length > 0}
			<span class="bg-border mx-1 h-5 w-px shrink-0" aria-hidden="true"></span>
			<DropdownMenu>
				<DropdownMenuTrigger>
					{#snippet child({ props })}
						<Button
							{...props}
							variant="ghost"
							size="icon-sm"
							aria-label="More tools"
							title="More tools"
						>
							<EllipsisIcon />
						</Button>
					{/snippet}
				</DropdownMenuTrigger>
				<DropdownMenuContent align="start" class="max-h-96 w-60 overflow-y-auto">
					{#each hidden as item, i (item.id)}
						{#if i === 0 || item.group !== hidden[i - 1]?.group}
							{#if i > 0}<DropdownMenuSeparator />{/if}
							<DropdownMenuLabel class="text-muted-foreground text-xs font-normal">
								{GROUP_LABELS[item.group]}
							</DropdownMenuLabel>
						{/if}
						<DropdownMenuItem disabled={disabled && !item.always} onSelect={item.run}>
							<item.icon />
							<span class="flex-1">{item.label}</span>
							{#if item.action?.shortcut}
								<span class="text-muted-foreground text-xs">
									{shortcutLabel(item.action.shortcut, mac)}
								</span>
							{/if}
						</DropdownMenuItem>
					{/each}
				</DropdownMenuContent>
			</DropdownMenu>
		{/if}
	</div>
	<div class="flex shrink-0 items-center gap-0.5 pl-1" bind:clientWidth={rightWidth}>
		{#if workspace.canComment}
			<Button
				variant="ghost"
				size="icon-sm"
				title="Comment on the selection (Ctrl+Alt+M)"
				aria-label="Add comment"
				disabled={!view || workspace.status !== 'connected'}
				onclick={() => view && workspace.comments.startFromView(view)}
			>
				<MessageSquarePlusIcon />
			</Button>
		{/if}
		<AiMenu {view} {workspace} />
	</div>
</div>
