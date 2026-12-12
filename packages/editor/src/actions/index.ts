// The action registry: every editing command the toolbar, the command palette and
// the keyboard shortcuts offer is one `Action`, so the three always agree.
import { indentLess, indentMore, toggleLineComment } from '@codemirror/commands';
import { EditorSelection, type EditorState, type Extension } from '@codemirror/state';
import { type Command, type EditorView, keymap } from '@codemirror/view';

export type ActionGroup = 'format' | 'structure' | 'insert' | 'math' | 'edit';

export interface Action {
	id: string;
	label: string;
	group: ActionGroup;
	/** CodeMirror key name, `Mod` is Ctrl or Cmd. */
	shortcut?: string;
	/** Icon name for the toolbar; actions without one live in the palette only. */
	icon?: string;
	run: Command;
	/** Whether the selection sits inside what this action makes (toolbar highlight). */
	active?: (state: EditorState) => boolean;
}

/** Wraps each selection in `before`/`after`, or unwraps it when it is already wrapped. */
export function toggleWrap(before: string, after: string): Command {
	return (view) => {
		const { state } = view;
		if (state.readOnly) return false;
		const wrapped = state.selection.ranges.every((r) =>
			isWrapped(state, r.from, r.to, before, after)
		);
		const tr = state.changeByRange((range) => {
			if (wrapped) {
				return {
					changes: [
						{ from: range.from - before.length, to: range.from },
						{ from: range.to, to: range.to + after.length }
					],
					range: EditorSelection.range(range.anchor - before.length, range.head - before.length)
				};
			}
			return {
				changes: [
					{ from: range.from, insert: before },
					{ from: range.to, insert: after }
				],
				range: EditorSelection.range(range.anchor + before.length, range.head + before.length)
			};
		});
		view.dispatch(state.update(tr, { scrollIntoView: true, userEvent: 'input' }));
		return true;
	};
}

function isWrapped(state: EditorState, from: number, to: number, before: string, after: string) {
	return (
		from >= before.length &&
		state.sliceDoc(from - before.length, from) === before &&
		state.sliceDoc(to, to + after.length) === after
	);
}

function wrapActive(before: string, after: string) {
	return (state: EditorState) => {
		const r = state.selection.main;
		return isWrapped(state, r.from, r.to, before, after);
	};
}

/** Replaces each selection with `text`; `$0` marks where the selected text (or the cursor) goes. */
export function insertTemplate(template: string): Command {
	return (view) => {
		const { state } = view;
		if (state.readOnly) return false;
		const at = template.indexOf('$0');
		const head = at < 0 ? template : template.slice(0, at);
		const tail = at < 0 ? '' : template.slice(at + 2);
		const tr = state.changeByRange((range) => {
			const selected = state.sliceDoc(range.from, range.to);
			const insert = head + selected + tail;
			const start = range.from + head.length;
			return {
				changes: { from: range.from, to: range.to, insert },
				range: EditorSelection.range(start, start + selected.length)
			};
		});
		view.dispatch(state.update(tr, { scrollIntoView: true, userEvent: 'input' }));
		return true;
	};
}

/** Puts the current lines inside `\begin{name}...\end{name}`, prefixing `prefix` on each line. */
export function wrapEnvironment(name: string, prefix = ''): Command {
	return (view) => {
		const { state } = view;
		if (state.readOnly) return false;
		const tr = state.changeByRange((range) => {
			const first = state.doc.lineAt(range.from);
			const last = state.doc.lineAt(range.to);
			const indent = /^\s*/.exec(first.text)?.[0] ?? '';
			const body: string[] = [];
			for (let n = first.number; n <= last.number; n++) {
				const text = state.doc.line(n).text.trim();
				body.push(`${indent}\t${prefix}${text}`);
			}
			const insert = `${indent}\\begin{${name}}\n${body.join('\n')}\n${indent}\\end{${name}}`;
			const cursor = first.from + `${indent}\\begin{${name}}\n`.length + (body[0] ?? '').length;
			return {
				changes: { from: first.from, to: last.to, insert },
				range: EditorSelection.cursor(cursor)
			};
		});
		view.dispatch(state.update(tr, { scrollIntoView: true, userEvent: 'input' }));
		return true;
	};
}

const wrap = (id: string, label: string, command: string, extra: Partial<Action> = {}): Action => ({
	id,
	label,
	group: 'format',
	run: toggleWrap(`\\${command}{`, '}'),
	active: wrapActive(`\\${command}{`, '}'),
	...extra
});

const section = (level: string, label: string, shortcut?: string): Action => ({
	id: `structure.${level}`,
	label,
	group: 'structure',
	shortcut,
	run: insertTemplate(`\\${level}{$0}`)
});

export const ACTIONS: Action[] = [
	wrap('format.bold', 'Bold', 'textbf', { shortcut: 'Mod-b', icon: 'bold' }),
	wrap('format.italic', 'Italic', 'textit', { shortcut: 'Mod-i', icon: 'italic' }),
	wrap('format.underline', 'Underline', 'underline', { shortcut: 'Mod-u', icon: 'underline' }),
	wrap('format.emph', 'Emphasis', 'emph'),
	wrap('format.monospace', 'Monospace', 'texttt', { icon: 'code' }),
	wrap('format.smallcaps', 'Small capitals', 'textsc'),
	section('chapter', 'Chapter'),
	section('section', 'Section', 'Mod-Alt-1'),
	section('subsection', 'Subsection', 'Mod-Alt-2'),
	section('subsubsection', 'Subsubsection', 'Mod-Alt-3'),
	section('paragraph', 'Paragraph'),
	{
		id: 'structure.itemize',
		label: 'Bulleted list',
		group: 'structure',
		icon: 'list',
		run: wrapEnvironment('itemize', '\\item ')
	},
	{
		id: 'structure.enumerate',
		label: 'Numbered list',
		group: 'structure',
		icon: 'list-ordered',
		run: wrapEnvironment('enumerate', '\\item ')
	},
	{
		id: 'math.inline',
		label: 'Inline math',
		group: 'math',
		shortcut: 'Mod-m',
		icon: 'sigma',
		run: toggleWrap('\\(', '\\)'),
		active: wrapActive('\\(', '\\)')
	},
	{
		id: 'math.display',
		label: 'Display math',
		group: 'math',
		shortcut: 'Mod-Shift-m',
		run: toggleWrap('\\[', '\\]'),
		active: wrapActive('\\[', '\\]')
	},
	{
		id: 'math.equation',
		label: 'Numbered equation',
		group: 'math',
		run: insertTemplate('\\begin{equation}\n\t$0\n\\end{equation}')
	},
	{
		id: 'insert.link',
		label: 'Link',
		group: 'insert',
		shortcut: 'Mod-k',
		icon: 'link',
		run: insertTemplate('\\href{}{$0}')
	},
	{
		id: 'insert.ref',
		label: 'Cross-reference',
		group: 'insert',
		icon: 'ref',
		run: insertTemplate('\\ref{$0}')
	},
	{
		id: 'insert.cite',
		label: 'Citation',
		group: 'insert',
		icon: 'quote',
		run: insertTemplate('\\cite{$0}')
	},
	{
		id: 'insert.footnote',
		label: 'Footnote',
		group: 'insert',
		run: insertTemplate('\\footnote{$0}')
	},
	{
		id: 'insert.figure',
		label: 'Figure',
		group: 'insert',
		icon: 'image',
		run: insertTemplate(
			'\\begin{figure}[htbp]\n\t\\centering\n\t\\includegraphics[width=0.8\\linewidth]{$0}\n\t\\caption{}\n\t\\label{fig:}\n\\end{figure}'
		)
	},
	{
		id: 'insert.table',
		label: 'Table',
		group: 'insert',
		icon: 'table',
		run: insertTemplate(
			'\\begin{table}[htbp]\n\t\\centering\n\t\\begin{tabular}{ll}\n\t\t$0 & \\\\\n\t\t & \\\\\n\t\\end{tabular}\n\t\\caption{}\n\t\\label{tab:}\n\\end{table}'
		)
	},
	{
		id: 'edit.comment',
		label: 'Toggle comment',
		group: 'edit',
		shortcut: 'Mod-/',
		run: toggleLineComment
	},
	{ id: 'edit.indent', label: 'Indent', group: 'edit', shortcut: 'Mod-]', run: indentMore },
	{ id: 'edit.outdent', label: 'Outdent', group: 'edit', shortcut: 'Mod-[', run: indentLess }
];

/** Keyboard bindings for every action that has a shortcut. */
export function actionKeymap(actions: readonly Action[] = ACTIONS): Extension {
	return keymap.of(
		actions
			.filter((a): a is Action & { shortcut: string } => a.shortcut !== undefined)
			.map((a) => ({ key: a.shortcut, run: a.run, preventDefault: true }))
	);
}

/** Runs the action `id` against `view`; false when unknown or not applicable. */
export function runAction(view: EditorView, id: string, actions: readonly Action[] = ACTIONS) {
	const action = actions.find((a) => a.id === id);
	return action ? action.run(view) : false;
}

/** Formats a CodeMirror key name for display, such as `Mod-Shift-m` → `Ctrl+Shift+M`. */
export function shortcutLabel(key: string, mac = false): string {
	return key
		.split('-')
		.map((part) => {
			if (part === 'Mod') return mac ? '⌘' : 'Ctrl';
			if (part === 'Alt') return mac ? '⌥' : 'Alt';
			if (part === 'Shift') return mac ? '⇧' : 'Shift';
			return part.length === 1 ? part.toUpperCase() : part;
		})
		.join(mac ? '' : '+');
}

/**
 * Command palette search: every query word must appear in the label or id, in order of
 * how early the first word matches. An empty query returns all actions.
 */
export function searchActions(query: string, actions: readonly Action[] = ACTIONS): Action[] {
	const words = query.toLowerCase().split(/\s+/).filter(Boolean);
	if (words.length === 0) return [...actions];
	const scored: [number, Action][] = [];
	for (const action of actions) {
		const hay = `${action.label} ${action.id}`.toLowerCase();
		if (!words.every((w) => hay.includes(w))) continue;
		const first = words[0] ?? '';
		const at = hay.indexOf(first);
		const wordStart = at === 0 || hay[at - 1] === ' ' || hay[at - 1] === '.';
		scored.push([at + (wordStart ? 0 : 100), action]);
	}
	return scored.sort((a, b) => a[0] - b[0]).map(([, a]) => a);
}
