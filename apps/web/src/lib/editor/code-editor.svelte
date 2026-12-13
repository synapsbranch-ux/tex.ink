<script lang="ts">
	import {
		autocompletion,
		closeBrackets,
		closeBracketsKeymap,
		completionKeymap
	} from '@codemirror/autocomplete';
	import { defaultKeymap, history, historyKeymap } from '@codemirror/commands';
	import { bracketMatching, foldGutter, foldKeymap, indentOnInput } from '@codemirror/language';
	import { highlightSelectionMatches, search, searchKeymap } from '@codemirror/search';
	import { Compartment, EditorSelection, EditorState } from '@codemirror/state';
	import {
		drawSelection,
		EditorView,
		highlightActiveLine,
		highlightActiveLineGutter,
		keymap,
		lineNumbers
	} from '@codemirror/view';
	import {
		collabExtension,
		commentExtension,
		suggestionExtension,
		yUndoManagerKeymap
	} from '@texink/collab-client';
	import {
		actionKeymap,
		type EditorSettings,
		EditorSettingsController,
		EMPTY_INDEX,
		latex,
		latexCompletions,
		packageCatalog,
		projectIndex,
		type ProjectIndex,
		scanBib,
		scanLatex,
		spellcheck as spellcheckExtension,
		visualMode
	} from '@texink/editor';
	import { onDestroy, untrack } from 'svelte';

	import { searchPackageCatalog } from './package-catalog.ts';
	import { spellChecker } from './spell.ts';
	import type { Workspace } from './workspace.svelte.ts';

	interface Props {
		workspace: Workspace;
		fileId: string;
		settings: EditorSettings;
		visual: boolean;
		/** The member's spellcheck preference. */
		spellcheck?: boolean;
		/** Receives the view so toolbars and dialogs can run actions on it. */
		onview?: (view: EditorView | null) => void;
	}

	let { workspace, fileId, settings, visual, spellcheck = true, onview }: Props = $props();

	let host: HTMLDivElement;
	let view: EditorView | null = null;
	const controller = new EditorSettingsController();
	const mode = new Compartment();
	const editable = new Compartment();
	const spell = new Compartment();

	/** Spellchecking for the project's language, unless turned off. */
	function spellFor(on: boolean, lang: string | undefined) {
		return on && lang && lang !== 'none' ? spellcheckExtension(spellChecker(lang)) : [];
	}

	/** Labels, citations and macros from every document, for completion. */
	function buildIndex(): ProjectIndex {
		const provider = workspace.provider;
		if (!provider) return EMPTY_INDEX;
		const index: ProjectIndex = {
			labels: [],
			citations: [],
			commands: [],
			environments: [],
			files: [...workspace.paths.keys()]
		};
		for (const entry of workspace.files) {
			if (entry.kind !== 'doc') continue;
			const text = provider.text(entry.id).toString();
			if (entry.name.endsWith('.bib')) {
				index.citations.push(...scanBib(text));
			} else {
				const found = scanLatex(text);
				index.labels.push(...found.labels);
				index.commands.push(...found.commands);
				index.environments.push(...found.environments);
			}
		}
		return index;
	}

	let cachedIndex: ProjectIndex | null = null;
	let indexAt = 0;
	const currentIndex = () => {
		// Scanning every document per keystroke is wasteful; refresh every 2 s at most.
		if (!cachedIndex || Date.now() - indexAt > 2000) {
			cachedIndex = buildIndex();
			indexAt = Date.now();
		}
		return cachedIndex;
	};

	function mount(id: string) {
		view?.destroy();
		const provider = workspace.provider;
		if (!provider) return;
		const text = provider.text(id);
		const state = EditorState.create({
			doc: text.toString(),
			extensions: [
				controller.extension(settings),
				lineNumbers(),
				highlightActiveLineGutter(),
				foldGutter(),
				drawSelection(),
				indentOnInput(),
				bracketMatching(),
				closeBrackets(),
				highlightActiveLine(),
				highlightSelectionMatches(),
				search({ top: true }),
				history(),
				latex(),
				projectIndex.of(currentIndex),
				packageCatalog.of(searchPackageCatalog),
				autocompletion({ override: [latexCompletions] }),
				actionKeymap(),
				keymap.of([
					...closeBracketsKeymap,
					...yUndoManagerKeymap,
					...defaultKeymap,
					...searchKeymap,
					...historyKeymap,
					...foldKeymap,
					...completionKeymap
				]),
				collabExtension(provider, id),
				workspace.suggestions
					? suggestionExtension(workspace.suggestions, id, {
							suggesting: () => workspace.suggesting
						})
					: [],
				commentExtension(workspace.comments, id),
				mode.of(visual ? visualMode() : []),
				spell.of(spellFor(spellcheck, workspace.project?.spellcheck_language)),
				editable.of([
					EditorState.readOnly.of(!workspace.canType),
					EditorView.contentAttributes.of({ 'aria-readonly': String(!workspace.canType) })
				]),
				EditorView.domEventHandlers({
					// Ctrl/Cmd+click or double-click with Alt: show this line in the PDF.
					click(event, v) {
						if (!(event.ctrlKey || event.metaKey)) return false;
						const pos = v.posAtCoords({ x: event.clientX, y: event.clientY });
						if (pos === null) return false;
						void workspace.forwardSync(v.state.doc.lineAt(pos).number);
						return true;
					}
				}),
				EditorView.contentAttributes.of({ 'aria-label': 'Document source', spellcheck: 'false' })
			]
		});
		view = new EditorView({ state, parent: host });
		onview?.(view);
	}

	$effect(() => {
		// Remount when another file opens.
		const id = fileId;
		// Only the file and the connection remount the editor: state read while
		// building extensions (comments, suggestions) must not.
		if (workspace.provider) untrack(() => mount(id));
	});

	$effect(() => {
		const s = settings;
		if (view) controller.update(view, s);
	});

	$effect(() => {
		const ext = spellFor(spellcheck, workspace.project?.spellcheck_language);
		view?.dispatch({ effects: spell.reconfigure(ext) });
	});

	$effect(() => {
		const v = visual;
		view?.dispatch({ effects: mode.reconfigure(v ? visualMode() : []) });
	});

	$effect(() => {
		const ro = !workspace.canType;
		view?.dispatch({
			effects: editable.reconfigure([
				EditorState.readOnly.of(ro),
				// Screen readers (and tests) learn when typing is not accepted yet.
				EditorView.contentAttributes.of({ 'aria-readonly': String(ro) })
			])
		});
	});

	$effect(() => {
		const r = workspace.reveal;
		if (!r || !view || r.file !== fileId) return;
		const doc = view.state.doc;
		let pos = r.index ?? 0;
		if (r.line !== undefined) pos = doc.line(Math.min(Math.max(1, r.line), doc.lines)).from;
		pos = Math.min(pos, doc.length);
		view.dispatch({
			selection: EditorSelection.cursor(pos),
			effects: EditorView.scrollIntoView(pos, { y: 'center' })
		});
		view.focus();
	});

	onDestroy(() => {
		view?.destroy();
		view = null;
		onview?.(null);
	});
</script>

<div class="h-full min-h-0 overflow-hidden" bind:this={host} data-testid="code-editor"></div>

<style>
	div :global(.cm-editor) {
		height: 100%;
	}
	div :global(.cm-editor.cm-focused) {
		outline: none;
	}
</style>
