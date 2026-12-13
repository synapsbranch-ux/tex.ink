<script lang="ts">
	import NibIcon from '#lib/icons/nib-icon.svelte';
	import type { EditorView } from '@codemirror/view';
	import CodeXmlIcon from '@lucide/svelte/icons/code-xml';
	import CommandIcon from '@lucide/svelte/icons/command';
	import EllipsisVerticalIcon from '@lucide/svelte/icons/ellipsis-vertical';
	import FileTextIcon from '@lucide/svelte/icons/file-text';
	import FilesIcon from '@lucide/svelte/icons/files';
	import GitBranchIcon from '@lucide/svelte/icons/git-branch';
	import HistoryIcon from '@lucide/svelte/icons/history';
	import ListTreeIcon from '@lucide/svelte/icons/list-tree';
	import MessageCircleIcon from '@lucide/svelte/icons/message-circle';
	import MessagesSquareIcon from '@lucide/svelte/icons/messages-square';
	import PanelLeftIcon from '@lucide/svelte/icons/panel-left';
	import PlayIcon from '@lucide/svelte/icons/play';
	import PrinterIcon from '@lucide/svelte/icons/printer';
	import ScrollTextIcon from '@lucide/svelte/icons/scroll-text';
	import SearchIcon from '@lucide/svelte/icons/search';
	import SettingsIcon from '@lucide/svelte/icons/settings';
	import UserPlusIcon from '@lucide/svelte/icons/user-plus';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { MediaQuery } from 'svelte/reactivity';
	import { DEFAULT_SETTINGS, type EditorSettings } from '@texink/editor';
	import { untrack } from 'svelte';
	import {
		Alert,
		AlertDescription,
		Badge,
		Button,
		cn,
		DropdownMenu,
		DropdownMenuContent,
		DropdownMenuItem,
		DropdownMenuTrigger,
		mode,
		Skeleton,
		Spinner
	} from '@texink/ui';
	import { Pane, PaneGroup, PaneResizer } from 'paneforge';

	import AiDialog from '#lib/editor/ai-dialog.svelte';
	import FigureDialog from '#lib/editor/figure-dialog.svelte';
	import AssistantPanel from '#lib/editor/assistant-panel.svelte';
	import ChatPanel from '#lib/editor/chat-panel.svelte';
	import CodeEditor from '#lib/editor/code-editor.svelte';
	import AccountMenu from '#lib/account-menu.svelte';
	import NotificationBell from '#lib/notifications/notification-bell.svelte';
	import SystemBanners from '#lib/notifications/system-banners.svelte';
	import CommandPalette from '#lib/editor/command-palette.svelte';
	import ConnectionBanner from '#lib/editor/connection-banner.svelte';
	import FilePreview from '#lib/editor/file-preview.svelte';
	import FileTree from '#lib/editor/file-tree.svelte';
	import GitPanel from '#lib/editor/git-panel.svelte';
	import HistoryPanel from '#lib/editor/history-panel.svelte';
	import HistoryView from '#lib/editor/history-view.svelte';
	import EditorTabs from '#lib/editor/editor-tabs.svelte';
	import LogPanel from '#lib/editor/log-panel.svelte';
	import StatusBar from '#lib/editor/status-bar.svelte';
	import OutlinePanel from '#lib/editor/outline-panel.svelte';
	import PanelHeader from '#lib/editor/panel-header.svelte';
	import PdfViewer from '#lib/editor/pdf-viewer.svelte';
	import PeerList from '#lib/editor/peer-list.svelte';
	import ReviewPanel from '#lib/editor/review-panel.svelte';
	import SearchPanel from '#lib/editor/search-panel.svelte';
	import SettingsDialog from '#lib/editor/settings-dialog.svelte';
	import ShareDialog from '#lib/sharing/share-dialog.svelte';
	import ToolDialogs from '#lib/editor/tool-dialogs.svelte';
	import CiteDialog from '#lib/editor/cite-dialog.svelte';
	import Toolbar from '#lib/editor/toolbar.svelte';
	import { Workspace } from '#lib/editor/workspace.svelte.ts';
	import { session } from '#lib/session.svelte.ts';
	import PrintDialog from '#lib/print/print-dialog.svelte';
	import { PrintOrderDraft } from '#lib/print/print.svelte.ts';

	// The editor screen: files and outline, the source editor, and the PDF with its log.
	// Wide screens show resizable, collapsible columns next to an activity bar; phones and
	// small tablets show one panel at a time with a bottom bar to switch.

	const id = $derived(page.params.id ?? '');
	let workspace = $state<Workspace | null>(null);
	let view = $state<EditorView | null>(null);
	let visual = $state(false);
	let tool = $state<'table' | 'formula' | 'markdown' | 'packages' | null>(null);
	// Back from zotero.org (?tool=cite): the citation dialog opens again.
	let citeOpen = $state(page.url.searchParams.get('tool') === 'cite');
	let paletteOpen = $state(false);
	let settingsOpen = $state(false);
	let shareOpen = $state(false);
	type SideTab = 'files' | 'outline' | 'search' | 'review' | 'chat' | 'history' | 'git';
	// Coming back from GitHub's sign-in opens the GitHub panel.
	let sideTab = $state<SideTab>(page.url.searchParams.get('panel') === 'github' ? 'git' : 'files');
	let assistantOpen = $state(false);
	let prefs = $state<Omit<EditorSettings, 'dark'>>(DEFAULT_SETTINGS);
	let spellcheck = $state(true);

	const narrow = new MediaQuery('max-width: 1023px');
	/** The one panel shown on narrow screens. */
	let screen = $state<'side' | 'source' | 'output' | 'assistant'>('source');

	type PaneApi = { collapse: () => void; expand: () => void; isCollapsed: () => boolean };
	let sidePane = $state<PaneApi | null>(null);
	let outputPane = $state<PaneApi | null>(null);
	let logPane = $state<PaneApi | null>(null);
	let sideOpen = $state(true);
	let outputOpen = $state(true);
	let logOpen = $state(true);

	function showSide(tab: SideTab) {
		if (narrow.current) {
			sideTab = tab;
			screen = 'side';
			return;
		}
		if (sideTab === tab && sideOpen) sidePane?.collapse();
		else {
			sideTab = tab;
			sidePane?.expand();
		}
	}
	const toggle = (pane: PaneApi | null, open: boolean) =>
		open ? pane?.collapse() : pane?.expand();
	function toggleAssistant() {
		if (narrow.current) {
			assistantOpen = true;
			screen = screen === 'assistant' ? 'source' : 'assistant';
		} else assistantOpen = !assistantOpen;
	}

	// Printed copies; back from a canceled payment (?print=1) it opens again.
	const printDraft = $derived(
		new PrintOrderDraft(
			id,
			() => ({
				title: workspace?.project?.name ?? '',
				author: session.me?.display_name ?? '',
				email: session.me?.email ?? ''
			}),
			() => workspace
		)
	);
	function openPrint() {
		void printDraft.show();
	}
	let printFromUrl = page.url.searchParams.get('print') === '1';
	$effect(() => {
		if (printFromUrl && workspace?.project) {
			printFromUrl = false;
			untrack(() => openPrint());
		}
	});

	$effect(() => {
		const ws = new Workspace(id);
		ws.onCommentSelected = () => showReview();
		workspace = ws;
		void ws.start();
		return () => ws.destroy();
	});

	// Links from notifications open a panel (?panel=chat|review|history|github)
	// and select a comment thread (&thread=<id>).
	$effect(() => {
		const panel = page.url.searchParams.get('panel');
		const thread = page.url.searchParams.get('thread');
		const ws = workspace;
		untrack(() => {
			const tabs: Record<string, SideTab> = {
				chat: 'chat',
				review: 'review',
				history: 'history',
				github: 'git'
			};
			const tab = panel ? tabs[panel] : undefined;
			if (tab) {
				sideTab = tab;
				if (narrow.current) screen = 'side';
				else sidePane?.expand();
			}
			if (thread && ws) ws.comments.selected = thread;
		});
	});

	// Chat messages count as read only while the chat is on screen.
	let pageVisible = $state(true);
	$effect(() => {
		const update = () => (pageVisible = document.visibilityState === 'visible');
		update();
		document.addEventListener('visibilitychange', update);
		return () => document.removeEventListener('visibilitychange', update);
	});
	$effect(() => {
		const shown =
			sideTab === 'chat' && pageVisible && (narrow.current ? screen === 'side' : sideOpen);
		workspace?.chat.setVisible(shown);
	});

	$effect(() => {
		session.api
			.GET('/api/v1/me/preferences')
			.then(({ data }) => {
				if (!data) return;
				prefs = {
					font_family: data.font_family as EditorSettings['font_family'],
					font_size: data.font_size,
					line_height: data.line_height,
					syntax_theme: data.syntax_theme as EditorSettings['syntax_theme'],
					keymap: data.keymap as EditorSettings['keymap'],
					line_wrapping: data.line_wrapping
				};
				visual = data.default_mode === 'visual';
				spellcheck = data.spellcheck;
			})
			.catch(() => {
				// Defaults are fine.
			});
	});

	function showReview() {
		sideTab = 'review';
		if (narrow.current) screen = 'side';
		else sidePane?.expand();
	}

	// A new comment opens in the Review tab.
	$effect(() => {
		if (workspace?.comments.draft) untrack(showReview);
	});

	const settings = $derived<EditorSettings>({ ...prefs, dark: mode.current === 'dark' });
	const open = $derived(workspace?.openEntry ?? null);

	function keydown(event: KeyboardEvent) {
		const mod = event.ctrlKey || event.metaKey;
		if ((mod && event.key === 'Enter') || (mod && event.key.toLowerCase() === 's')) {
			event.preventDefault();
			void workspace?.startCompile();
		} else if (mod && event.altKey && event.code === 'KeyM') {
			event.preventDefault();
			if (view) workspace?.comments.startFromView(view);
		} else if ((mod && event.shiftKey && event.key.toLowerCase() === 'p') || event.key === 'F1') {
			event.preventDefault();
			paletteOpen = true;
		}
	}

	const screenCommands = $derived([
		{
			id: 'screen.compile',
			label: 'Compile',
			shortcut: 'Mod-Enter',
			run: () => workspace?.startCompile()
		},
		{
			id: 'screen.clean',
			label: 'Compile from scratch (clear cached files)',
			run: () => workspace?.startCompile({ clean: true })
		},
		{ id: 'screen.files', label: 'Show files', run: () => showSide('files') },
		{ id: 'screen.outline', label: 'Show outline', run: () => showSide('outline') },
		{ id: 'screen.search', label: 'Search in all files', run: () => showSide('search') },
		{ id: 'screen.assistant', label: 'Open the assistant', run: toggleAssistant },
		{ id: 'screen.review', label: 'Review comments and suggestions', run: showReview },
		{ id: 'screen.chat', label: 'Show project chat', run: () => showSide('chat') },
		{ id: 'screen.history', label: 'Show history', run: () => showSide('history') },
		{ id: 'screen.github', label: 'Show GitHub sync', run: () => showSide('git') },
		{
			id: 'screen.side',
			label: 'Show or hide the side panel',
			run: () => toggle(sidePane, sideOpen)
		},
		{ id: 'screen.pdf', label: 'Show or hide the PDF', run: () => toggle(outputPane, outputOpen) },
		{
			id: 'screen.log',
			label: 'Show or hide the compile log',
			run: () => toggle(logPane, logOpen)
		},
		{
			id: 'screen.comment',
			label: 'Add a comment',
			shortcut: 'Mod-Alt-m',
			run: () => view && workspace?.comments.startFromView(view)
		},
		{
			id: 'screen.suggest',
			label: 'Suggest changes (track changes)',
			run: () => workspace && (workspace.suggestMode = true)
		},
		{
			id: 'screen.edit',
			label: 'Edit directly',
			run: () => workspace && (workspace.suggestMode = false)
		},
		{ id: 'screen.visual', label: 'Switch to visual mode', run: () => (visual = true) },
		{ id: 'screen.code', label: 'Switch to code mode', run: () => (visual = false) },
		{ id: 'screen.table', label: 'Insert a table', run: () => (tool = 'table') },
		{
			id: 'screen.figure',
			label: 'Draw a figure with AI',
			run: () => workspace?.figures.start('figure', view)
		},
		{
			id: 'screen.image',
			label: 'Generate an image with AI',
			run: () => workspace?.figures.start('image', view)
		},
		{ id: 'screen.formula', label: 'Formula editor', run: () => (tool = 'formula') },
		{ id: 'screen.markdown', label: 'Paste Markdown as LaTeX', run: () => (tool = 'markdown') },
		{ id: 'screen.packages', label: 'Packages', run: () => (tool = 'packages') },
		{
			id: 'screen.cite',
			label: 'Cite from the bibliography or Zotero',
			run: () => (citeOpen = true)
		},
		{ id: 'screen.settings', label: 'Project settings', run: () => (settingsOpen = true) },
		{ id: 'screen.share', label: 'Share the project', run: () => (shareOpen = true) },
		{ id: 'screen.print', label: 'Order printed copies', run: openPrint }
	]);
</script>

<svelte:window onkeydown={keydown} />
<svelte:head><title>{workspace?.project?.name ?? 'Project'} · TexInk</title></svelte:head>

{#if workspace}
	{@const ws = workspace}
	{@const pending = ws.suggestionList.length + ws.comments.open.length}
	{@const sideTabs = [
		{ value: 'files', label: 'Files', icon: FilesIcon },
		{ value: 'outline', label: 'Outline', icon: ListTreeIcon },
		{ value: 'search', label: 'Search', icon: SearchIcon },
		{ value: 'review', label: 'Review', icon: MessagesSquareIcon },
		{ value: 'chat', label: 'Chat', icon: MessageCircleIcon },
		{ value: 'history', label: 'History', icon: HistoryIcon },
		{ value: 'git', label: 'GitHub', icon: GitBranchIcon }
	] as const}

	{#snippet sideTabList(vertical: boolean)}
		<div
			role="tablist"
			aria-label="Side panel"
			aria-orientation={vertical ? 'vertical' : 'horizontal'}
			class={vertical
				? 'flex flex-col items-center gap-1'
				: 'bg-muted grid grid-cols-7 gap-0.5 rounded-lg p-0.5'}
		>
			{#each sideTabs as tab (tab.value)}
				{@const selected = sideTab === tab.value && (narrow.current || sideOpen)}
				<button
					role="tab"
					id={`side-tab-${tab.value}`}
					aria-selected={selected}
					aria-controls="side-panel"
					aria-label={tab.label}
					title={tab.label}
					class={cn(
						'relative flex items-center justify-center transition-colors',
						vertical
							? 'text-muted-foreground hover:text-foreground size-9 rounded-md'
							: 'text-muted-foreground h-8 gap-1.5 rounded-md text-xs font-medium',
						vertical && selected && 'bg-accent text-foreground',
						!vertical && sideTab === tab.value && 'bg-background text-foreground shadow-xs'
					)}
					onclick={() => showSide(tab.value)}
				>
					<tab.icon class="size-[18px]" />
					{#if !vertical}<span class="hidden sm:inline">{tab.label}</span>{/if}
					{#if tab.value === 'review' && pending > 0}
						<span
							class={cn(
								'bg-primary text-primary-foreground rounded-full px-1 text-[10px] leading-4 font-semibold tabular-nums',
								vertical && 'absolute -top-0.5 -right-0.5 min-w-4'
							)}
							data-testid="review-count"
						>
							{pending}
						</span>
					{/if}
					{#if tab.value === 'chat' && ws.chat.unread > 0 && !selected}
						<span
							class={cn(
								'rounded-full px-1 text-[10px] leading-4 font-semibold text-white tabular-nums',
								ws.chat.mentions > 0 ? 'bg-amber-600' : 'bg-red-600',
								vertical && 'absolute -top-0.5 -right-0.5 min-w-4'
							)}
							data-testid="chat-unread"
							aria-label="{ws.chat.unread} unread"
						>
							{ws.chat.unread >= 100 ? '99+' : ws.chat.unread}
						</span>
					{/if}
				</button>
			{/each}
		</div>
	{/snippet}

	{#snippet sidePanel()}
		{@const hide = narrow.current ? undefined : () => sidePane?.collapse()}
		<div
			id="side-panel"
			role="tabpanel"
			aria-labelledby={`side-tab-${sideTab}`}
			class="flex h-full min-h-0 flex-col"
		>
			{#if sideTab === 'files'}
				<FileTree workspace={ws} onhide={hide} compact={narrow.current} />
			{:else if sideTab === 'outline'}
				{#if hide}<PanelHeader title="Outline" onhide={hide} />{/if}
				<div class="min-h-0 flex-1"><OutlinePanel workspace={ws} /></div>
			{:else if sideTab === 'search'}
				{#if hide}<PanelHeader title="Search" onhide={hide} />{/if}
				<div class="min-h-0 flex-1"><SearchPanel workspace={ws} /></div>
			{:else if sideTab === 'chat'}
				<ChatPanel workspace={ws} onhide={hide} compact={narrow.current} />
			{:else if sideTab === 'git'}
				<GitPanel workspace={ws} onhide={hide} compact={narrow.current} />
			{:else if sideTab === 'history'}
				<HistoryPanel
					workspace={ws}
					onhide={hide}
					compact={narrow.current}
					onselect={() => {
						if (narrow.current) screen = 'source';
					}}
				/>
			{:else}
				{#if hide}<PanelHeader title="Review" onhide={hide} />{/if}
				<div class="min-h-0 flex-1"><ReviewPanel workspace={ws} /></div>
			{/if}
		</div>
	{/snippet}

	{#snippet sourcePanel()}
		<div class="relative flex h-full min-h-0 flex-col">
			{#if ws.history.selected}
				<div class="bg-background absolute inset-0 z-10">
					<HistoryView workspace={ws} />
				</div>
			{/if}
			<EditorTabs workspace={ws} />
			{#if open?.kind === 'doc'}
				<Toolbar
					{view}
					disabled={!ws.canType}
					{visual}
					onvisual={(v) => (visual = v)}
					ontool={(t) => (t === 'cite' ? (citeOpen = true) : (tool = t))}
					workspace={ws}
				/>
				<div class="min-h-0 flex-1">
					{#key open.id}
						<CodeEditor
							workspace={ws}
							fileId={open.id}
							{settings}
							{visual}
							{spellcheck}
							onview={(v) => (view = v)}
						/>
					{/key}
				</div>
			{:else if open}
				<FilePreview projectId={ws.id} entry={open} />
			{:else if ws.project}
				<p class="text-muted-foreground p-6 text-sm">Choose a file to edit.</p>
			{/if}
		</div>
	{/snippet}

	{#snippet pdf()}
		<PdfViewer
			url={ws.shown?.outputs.pdf ?? null}
			highlight={ws.highlight}
			onjump={(p, x, y) => {
				if (narrow.current) screen = 'source';
				return ws.inverseSync(p, x, y);
			}}
		/>
	{/snippet}

	{#snippet assistant()}
		<AssistantPanel
			workspace={ws}
			{view}
			onreview={showReview}
			onclose={() => {
				assistantOpen = false;
				if (narrow.current) screen = 'source';
			}}
		/>
	{/snippet}

	{#snippet compileButton(iconOnly: boolean)}
		{#if ws.compiling}
			<Button
				variant="outline"
				size={iconOnly ? 'icon-sm' : 'sm'}
				aria-label="Stop compiling"
				onclick={() => ws.stopCompile()}
			>
				<Spinner />{#if !iconOnly}Stop{/if}
			</Button>
		{:else}
			<Button
				size={iconOnly ? 'icon-sm' : 'sm'}
				aria-label="Compile"
				title="Compile (Ctrl+Enter)"
				onclick={() => ws.startCompile()}
				disabled={!ws.project}
			>
				<PlayIcon />{#if !iconOnly}Compile{/if}
			</Button>
		{/if}
	{/snippet}

	<div class="flex h-dvh min-h-0 flex-col">
		<SystemBanners />
		<header class="flex h-12 shrink-0 items-center gap-1 border-b pr-2 pl-1.5 sm:gap-2">
			<a
				href="/projects"
				class="hover:bg-accent flex size-8 shrink-0 items-center justify-center rounded-md"
				aria-label="Back to projects"
				title="Back to projects"
			>
				<img src="/favicon.svg" alt="" class="size-6" />
			</a>
			{#if ws.project}
				<h1 class="min-w-0 truncate text-sm font-semibold">{ws.project.name}</h1>
				<Badge variant="secondary" class="hidden sm:inline-flex">{ws.project.role}</Badge>
			{:else}
				<Skeleton class="h-5 w-40" />
			{/if}
			<div class="ml-auto flex shrink-0 items-center gap-1">
				<div class="hidden md:block"><PeerList workspace={ws} /></div>
				{#if !narrow.current}
					<Button
						variant="ghost"
						size="sm"
						onclick={() => (shareOpen = true)}
						disabled={!ws.project}
					>
						<UserPlusIcon class="size-4" /> Share
					</Button>
					<Button
						variant="ghost"
						size="sm"
						onclick={openPrint}
						disabled={!ws.project}
						title="Order printed copies"
					>
						<PrinterIcon class="size-4" /> Print
					</Button>
					<Button
						variant={assistantOpen ? 'secondary' : 'ghost'}
						size="sm"
						aria-pressed={assistantOpen}
						onclick={toggleAssistant}
					>
						<NibIcon class="size-4" /> Assistant
					</Button>
					<Button
						variant="ghost"
						size="icon-sm"
						aria-label="Command palette"
						title="Command palette (Ctrl+Shift+P)"
						onclick={() => (paletteOpen = true)}
					>
						<CommandIcon />
					</Button>
					<Button
						variant="ghost"
						size="icon-sm"
						aria-label="Project settings"
						title="Project settings"
						onclick={() => (settingsOpen = true)}
					>
						<SettingsIcon />
					</Button>
					<span class="bg-border mx-1 h-5 w-px" aria-hidden="true"></span>
					{@render compileButton(false)}
				{:else}
					{@render compileButton(true)}
					<DropdownMenu>
						<DropdownMenuTrigger>
							{#snippet child({ props })}
								<Button {...props} variant="ghost" size="icon-sm" aria-label="More actions">
									<EllipsisVerticalIcon />
								</Button>
							{/snippet}
						</DropdownMenuTrigger>
						<DropdownMenuContent align="end" class="w-52">
							<DropdownMenuItem onSelect={() => (shareOpen = true)}>
								<UserPlusIcon /> Share
							</DropdownMenuItem>
							<DropdownMenuItem onSelect={openPrint}>
								<PrinterIcon /> Order printed copies
							</DropdownMenuItem>
							<DropdownMenuItem onSelect={() => (paletteOpen = true)}>
								<CommandIcon /> Command palette
							</DropdownMenuItem>
							<DropdownMenuItem onSelect={() => (settingsOpen = true)}>
								<SettingsIcon /> Project settings
							</DropdownMenuItem>
						</DropdownMenuContent>
					</DropdownMenu>
				{/if}
				<NotificationBell size="icon-sm" />
				<AccountMenu theme size="icon-sm" />
			</div>
		</header>
		<ConnectionBanner workspace={ws} />
		{#if ws.error}
			<Alert variant="destructive" class="rounded-none border-x-0">
				<AlertDescription>{ws.error}</AlertDescription>
			</Alert>
		{/if}

		{#if narrow.current}
			<div class="relative min-h-0 flex-1">
				<div class={cn('absolute inset-0 flex flex-col', screen !== 'side' && 'hidden')}>
					<div class="border-b p-1.5">{@render sideTabList(false)}</div>
					<div class="min-h-0 flex-1">{@render sidePanel()}</div>
				</div>
				<div class={cn('absolute inset-0', screen !== 'source' && 'hidden')}>
					{@render sourcePanel()}
				</div>
				<div class={cn('absolute inset-0', screen !== 'output' && 'hidden')}>
					<PaneGroup direction="vertical" autoSaveId="texink-editor-output-narrow">
						<Pane defaultSize={70} minSize={20}>{@render pdf()}</Pane>
						<PaneResizer class="resizer-h" />
						<Pane defaultSize={30} minSize={10} collapsible>
							<LogPanel workspace={ws} />
						</Pane>
					</PaneGroup>
				</div>
				{#if assistantOpen}
					<div class={cn('absolute inset-0', screen !== 'assistant' && 'hidden')}>
						{@render assistant()}
					</div>
				{/if}
			</div>
			<nav
				class="bg-background grid shrink-0 grid-cols-4 border-t pb-[env(safe-area-inset-bottom)]"
				aria-label="Panels"
			>
				{#each [{ id: 'side', label: 'Files', icon: FilesIcon }, { id: 'source', label: 'Write', icon: CodeXmlIcon }, { id: 'output', label: 'PDF', icon: FileTextIcon }, { id: 'assistant', label: 'Assistant', icon: NibIcon }] as const as item (item.id)}
					<button
						class={cn(
							'relative flex h-14 flex-col items-center justify-center gap-1 text-[11px] font-medium transition-colors',
							screen === item.id ? 'text-foreground' : 'text-muted-foreground'
						)}
						aria-current={screen === item.id ? 'page' : undefined}
						onclick={() => {
							if (item.id === 'assistant') assistantOpen = true;
							screen = item.id;
						}}
					>
						<item.icon class="size-5" />
						{item.label}
						{#if item.id === 'side' && ws.chat.unread > 0 && !(screen === 'side' && sideTab === 'chat')}
							<span
								class="absolute top-1.5 left-1/2 ml-2 rounded-full bg-red-600 px-1 text-[10px] leading-4 font-semibold text-white tabular-nums"
								data-testid="chat-unread-nav"
							>
								{ws.chat.unread >= 100 ? '99+' : ws.chat.unread}
							</span>
						{:else if item.id === 'side' && pending > 0}
							<span class="bg-primary absolute top-2 left-1/2 ml-2 size-2 rounded-full"></span>
						{/if}
						{#if item.id === 'output' && ws.compiling}
							<span
								class="bg-primary absolute top-2 left-1/2 ml-2 size-2 animate-pulse rounded-full"
							></span>
						{/if}
					</button>
				{/each}
			</nav>
		{:else}
			<div class="flex min-h-0 flex-1">
				<nav
					class="bg-muted/30 flex w-12 shrink-0 flex-col items-center gap-1 border-r py-2"
					aria-label="Activity"
				>
					{@render sideTabList(true)}
					<div class="mt-auto flex flex-col items-center gap-1">
						{#each [{ label: 'side panel', icon: PanelLeftIcon, open: sideOpen, pane: () => sidePane }, { label: 'PDF', icon: FileTextIcon, open: outputOpen, pane: () => outputPane }, { label: 'compile log', icon: ScrollTextIcon, open: logOpen, pane: () => logPane }] as const as t (t.label)}
							<button
								class={cn(
									'hover:text-foreground flex size-9 items-center justify-center rounded-md transition-colors',
									t.open ? 'text-foreground' : 'text-muted-foreground/70'
								)}
								aria-pressed={t.open}
								aria-label={`${t.open ? 'Hide' : 'Show'} ${t.label}`}
								title={`${t.open ? 'Hide' : 'Show'} ${t.label}`}
								onclick={() => toggle(t.pane(), t.open)}
							>
								<t.icon class="size-[18px]" />
							</button>
						{/each}
					</div>
				</nav>
				<PaneGroup direction="horizontal" autoSaveId="texink-editor-layout" class="min-h-0 flex-1">
					<Pane
						id="side"
						order={1}
						defaultSize={17}
						minSize={12}
						collapsible
						collapsedSize={0}
						bind:this={sidePane}
						onCollapse={() => (sideOpen = false)}
						onExpand={() => (sideOpen = true)}
					>
						{@render sidePanel()}
					</Pane>
					<PaneResizer class="resizer-v" />
					<Pane id="source" order={2} defaultSize={45} minSize={20}>
						{@render sourcePanel()}
					</Pane>
					<PaneResizer class="resizer-v" />
					<Pane
						id="output"
						order={3}
						defaultSize={38}
						minSize={15}
						collapsible
						collapsedSize={0}
						bind:this={outputPane}
						onCollapse={() => (outputOpen = false)}
						onExpand={() => (outputOpen = true)}
					>
						<PaneGroup direction="vertical" autoSaveId="texink-editor-output">
							<Pane defaultSize={72} minSize={20}>{@render pdf()}</Pane>
							<PaneResizer class="resizer-h" />
							<Pane
								defaultSize={28}
								minSize={10}
								collapsible
								collapsedSize={0}
								bind:this={logPane}
								onCollapse={() => (logOpen = false)}
								onExpand={() => (logOpen = true)}
							>
								<LogPanel workspace={ws} />
							</Pane>
						</PaneGroup>
					</Pane>
					{#if assistantOpen}
						<PaneResizer class="resizer-v" />
						<Pane id="assistant" order={4} defaultSize={25} minSize={18}>
							{@render assistant()}
						</Pane>
					{/if}
				</PaneGroup>
			</div>
			<StatusBar
				workspace={ws}
				{view}
				onlog={() => {
					outputPane?.expand();
					logPane?.expand();
				}}
				ongit={() => showSide('git')}
			/>
		{/if}
	</div>
	<ToolDialogs bind:tool {view} workspace={ws} />
	<CiteDialog bind:open={citeOpen} {view} workspace={ws} />
	<AiDialog workspace={ws} />
	<FigureDialog workspace={ws} />
	<PrintDialog draft={printDraft} pages={ws.compile?.pages ?? null} />
	<CommandPalette bind:open={paletteOpen} {view} extra={screenCommands} />
	<SettingsDialog bind:open={settingsOpen} workspace={ws} />
	{#if ws.project}
		<ShareDialog
			bind:open={shareOpen}
			projectId={ws.id}
			projectName={ws.project.name}
			onLeft={() => goto('/projects')}
		/>
	{/if}
{/if}
