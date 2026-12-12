<script lang="ts">
	import NibIcon from '#lib/icons/nib-icon.svelte';
	import type { EditorView } from '@codemirror/view';
	import ArrowLeftIcon from '@lucide/svelte/icons/arrow-left';
	import CommandIcon from '@lucide/svelte/icons/command';
	import PlayIcon from '@lucide/svelte/icons/play';
	import SettingsIcon from '@lucide/svelte/icons/settings';
	import { page } from '$app/state';
	import { DEFAULT_SETTINGS, type EditorSettings } from '@texink/editor';
	import {
		Alert,
		AlertDescription,
		Badge,
		Button,
		mode,
		Skeleton,
		Spinner,
		Tabs,
		TabsContent,
		TabsList,
		TabsTrigger
	} from '@texink/ui';
	import { Pane, PaneGroup, PaneResizer } from 'paneforge';

	import AiDialog from '#lib/editor/ai-dialog.svelte';
	import AssistantPanel from '#lib/editor/assistant-panel.svelte';
	import CodeEditor from '#lib/editor/code-editor.svelte';
	import CommandPalette from '#lib/editor/command-palette.svelte';
	import ConnectionBanner from '#lib/editor/connection-banner.svelte';
	import FilePreview from '#lib/editor/file-preview.svelte';
	import FileTree from '#lib/editor/file-tree.svelte';
	import LogPanel from '#lib/editor/log-panel.svelte';
	import OutlinePanel from '#lib/editor/outline-panel.svelte';
	import PdfViewer from '#lib/editor/pdf-viewer.svelte';
	import PeerList from '#lib/editor/peer-list.svelte';
	import ReviewPanel from '#lib/editor/review-panel.svelte';
	import SearchPanel from '#lib/editor/search-panel.svelte';
	import SettingsDialog from '#lib/editor/settings-dialog.svelte';
	import ToolDialogs from '#lib/editor/tool-dialogs.svelte';
	import Toolbar from '#lib/editor/toolbar.svelte';
	import { Workspace } from '#lib/editor/workspace.svelte.ts';
	import { session } from '#lib/session.svelte.ts';

	// The editor screen: files and outline, the source editor, and the PDF with its log.

	const id = $derived(page.params.id ?? '');
	let workspace = $state<Workspace | null>(null);
	let view = $state<EditorView | null>(null);
	let visual = $state(false);
	let tool = $state<'table' | 'formula' | 'markdown' | 'packages' | null>(null);
	let paletteOpen = $state(false);
	let settingsOpen = $state(false);
	let sideTab = $state('files');
	let assistantOpen = $state(false);
	let prefs = $state<Omit<EditorSettings, 'dark'>>(DEFAULT_SETTINGS);
	let spellcheck = $state(true);

	$effect(() => {
		const ws = new Workspace(id);
		ws.onCommentSelected = () => (sideTab = 'review');
		workspace = ws;
		void ws.start();
		return () => ws.destroy();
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

	// A new comment opens in the Review tab.
	$effect(() => {
		if (workspace?.comments.draft) sideTab = 'review';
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
		{ id: 'screen.files', label: 'Show files', run: () => (sideTab = 'files') },
		{ id: 'screen.outline', label: 'Show outline', run: () => (sideTab = 'outline') },
		{ id: 'screen.search', label: 'Search in all files', run: () => (sideTab = 'search') },
		{ id: 'screen.assistant', label: 'Open the AI assistant', run: () => (assistantOpen = true) },
		{
			id: 'screen.review',
			label: 'Review comments and suggestions',
			run: () => (sideTab = 'review')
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
		{ id: 'screen.formula', label: 'Formula editor', run: () => (tool = 'formula') },
		{ id: 'screen.markdown', label: 'Paste Markdown as LaTeX', run: () => (tool = 'markdown') },
		{ id: 'screen.packages', label: 'Packages', run: () => (tool = 'packages') },
		{ id: 'screen.settings', label: 'Project settings', run: () => (settingsOpen = true) }
	]);
</script>

<svelte:window onkeydown={keydown} />
<svelte:head><title>{workspace?.project?.name ?? 'Project'} · TexInk</title></svelte:head>

{#if workspace}
	{@const ws = workspace}
	<div class="flex h-[calc(100dvh-3.5rem)] min-h-0 flex-col">
		<header class="flex items-center gap-2 border-b px-2 py-1.5">
			<Button variant="ghost" size="icon" href="/projects" aria-label="Back to projects">
				<ArrowLeftIcon />
			</Button>
			{#if ws.project}
				<h1 class="truncate font-semibold">{ws.project.name}</h1>
				<Badge variant="secondary">{ws.project.role}</Badge>
			{:else}
				<Skeleton class="h-6 w-48" />
			{/if}
			<div class="ml-auto flex items-center gap-2">
				<PeerList workspace={ws} />
				<Button
					variant={assistantOpen ? 'secondary' : 'outline'}
					aria-pressed={assistantOpen}
					onclick={() => (assistantOpen = !assistantOpen)}
				>
					<NibIcon class="size-4" /> Assistant
				</Button>
				<Button
					variant="ghost"
					size="icon"
					aria-label="Command palette"
					onclick={() => (paletteOpen = true)}
				>
					<CommandIcon />
				</Button>
				<Button
					variant="ghost"
					size="icon"
					aria-label="Project settings"
					onclick={() => (settingsOpen = true)}
				>
					<SettingsIcon />
				</Button>
				{#if ws.compiling}
					<Button variant="outline" onclick={() => ws.stopCompile()}>
						<Spinner /> Stop
					</Button>
				{:else}
					<Button onclick={() => ws.startCompile()} disabled={!ws.project}>
						<PlayIcon /> Compile
					</Button>
				{/if}
			</div>
		</header>
		<ConnectionBanner workspace={ws} />
		{#if ws.error}
			<Alert variant="destructive" class="rounded-none border-x-0">
				<AlertDescription>{ws.error}</AlertDescription>
			</Alert>
		{/if}
		<PaneGroup direction="horizontal" autoSaveId="texink-editor-columns" class="min-h-0 flex-1">
			<Pane id="side" order={1} defaultSize={18} minSize={10} collapsible>
				<Tabs bind:value={sideTab} class="flex h-full min-h-0 flex-col gap-0">
					<TabsList class="m-1 w-[calc(100%-0.5rem)]">
						<TabsTrigger value="files">Files</TabsTrigger>
						<TabsTrigger value="outline">Outline</TabsTrigger>
						<TabsTrigger value="search">Search</TabsTrigger>
						<TabsTrigger value="review">
							{@const pending = ws.suggestionList.length + ws.comments.open.length}
							Review{#if pending > 0}<span
									class="bg-primary text-primary-foreground ml-1 rounded-full px-1.5 text-[10px]"
									data-testid="review-count"
								>
									{pending}
								</span>{/if}
						</TabsTrigger>
					</TabsList>
					<TabsContent value="files" class="min-h-0 flex-1">
						<FileTree workspace={ws} />
					</TabsContent>
					<TabsContent value="outline" class="min-h-0 flex-1">
						<OutlinePanel workspace={ws} />
					</TabsContent>
					<TabsContent value="search" class="min-h-0 flex-1">
						<SearchPanel workspace={ws} />
					</TabsContent>
					<TabsContent value="review" class="min-h-0 flex-1">
						<ReviewPanel workspace={ws} />
					</TabsContent>
				</Tabs>
			</Pane>
			<PaneResizer class="bg-border hover:bg-primary/40 w-1 transition-colors" />
			<Pane id="source" order={2} defaultSize={44} minSize={20}>
				<div class="flex h-full min-h-0 flex-col">
					{#if open?.kind === 'doc'}
						<Toolbar
							{view}
							disabled={!ws.canType}
							{visual}
							onvisual={(v) => (visual = v)}
							ontool={(t) => (tool = t)}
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
			</Pane>
			<PaneResizer class="bg-border hover:bg-primary/40 w-1 transition-colors" />
			<Pane id="output" order={3} defaultSize={38} minSize={15}>
				<PaneGroup direction="vertical" autoSaveId="texink-editor-output">
					<Pane defaultSize={72} minSize={20}>
						<PdfViewer
							url={ws.shown?.outputs.pdf ?? null}
							highlight={ws.highlight}
							onjump={(p, x, y) => ws.inverseSync(p, x, y)}
						/>
					</Pane>
					<PaneResizer class="bg-border hover:bg-primary/40 h-1 transition-colors" />
					<Pane defaultSize={28} minSize={8} collapsible>
						<LogPanel workspace={ws} />
					</Pane>
				</PaneGroup>
			</Pane>
			{#if assistantOpen}
				<PaneResizer class="bg-border hover:bg-primary/40 w-1 transition-colors" />
				<Pane id="assistant" order={4} defaultSize={24} minSize={16}>
					<AssistantPanel
						workspace={ws}
						{view}
						onreview={() => (sideTab = 'review')}
						onclose={() => (assistantOpen = false)}
					/>
				</Pane>
			{/if}
		</PaneGroup>
	</div>
	<ToolDialogs bind:tool {view} workspace={ws} />
	<AiDialog workspace={ws} />
	<CommandPalette bind:open={paletteOpen} {view} extra={screenCommands} />
	<SettingsDialog bind:open={settingsOpen} workspace={ws} />
{/if}
