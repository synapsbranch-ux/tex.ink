import { EditorSelection, EditorState } from '@codemirror/state';
import { EditorView } from '@codemirror/view';
import { afterEach, describe, expect, it } from 'vitest';

import { latex } from '../lang';
import { ACTIONS, runAction, searchActions, shortcutLabel } from './index';

const views: EditorView[] = [];
afterEach(() => views.splice(0).forEach((v) => v.destroy()));

/** `[` and `]` mark the selection, `|` a cursor. */
function view(doc: string): EditorView {
	let text = doc;
	let selection: EditorSelection;
	if (text.includes('|')) {
		const at = text.indexOf('|');
		text = text.replace('|', '');
		selection = EditorSelection.single(at);
	} else {
		const from = text.indexOf('[');
		text = text.replace('[', '');
		const to = text.indexOf(']');
		text = text.replace(']', '');
		selection = EditorSelection.single(from, to);
	}
	const v = new EditorView({
		state: EditorState.create({ doc: text, selection, extensions: [latex()] })
	});
	views.push(v);
	return v;
}

function show(v: EditorView): string {
	const { from, to } = v.state.selection.main;
	const doc = v.state.doc.toString();
	if (from === to) return doc.slice(0, from) + '|' + doc.slice(from);
	return doc.slice(0, from) + '[' + doc.slice(from, to) + ']' + doc.slice(to);
}

describe('actions', () => {
	it('wraps and unwraps formatting', () => {
		const v = view('a [word] here');
		expect(runAction(v, 'format.bold')).toBe(true);
		expect(show(v)).toBe('a \\textbf{[word]} here');
		expect(ACTIONS.find((a) => a.id === 'format.bold')?.active?.(v.state)).toBe(true);
		runAction(v, 'format.bold');
		expect(show(v)).toBe('a [word] here');
	});

	it('puts the cursor inside an empty wrap', () => {
		const v = view('x | y');
		runAction(v, 'math.inline');
		expect(show(v)).toBe('x \\(|\\) y');
	});

	it('inserts templates around the selection', () => {
		const v = view('see [intro]');
		runAction(v, 'insert.ref');
		expect(show(v)).toBe('see \\ref{[intro]}');
		const s = view('|');
		runAction(s, 'structure.section');
		expect(show(s)).toBe('\\section{|}');
	});

	it('turns lines into a list', () => {
		const v = view('[one\ntwo]');
		runAction(v, 'structure.itemize');
		expect(v.state.doc.toString()).toBe(
			'\\begin{itemize}\n\t\\item one\n\t\\item two\n\\end{itemize}'
		);
	});

	it('toggles line comments with %', () => {
		const v = view('a|b');
		runAction(v, 'edit.comment');
		expect(v.state.doc.toString()).toBe('% ab');
		runAction(v, 'edit.comment');
		expect(v.state.doc.toString()).toBe('ab');
	});

	it('refuses to edit a read-only document', () => {
		const v = view('[x]');
		const ro = new EditorView({
			state: EditorState.create({ doc: 'x', extensions: [EditorState.readOnly.of(true)] })
		});
		views.push(ro);
		expect(runAction(ro, 'format.bold')).toBe(false);
		expect(ro.state.doc.toString()).toBe('x');
		expect(runAction(v, 'no.such')).toBe(false);
	});

	it('has unique ids and shortcuts', () => {
		const ids = ACTIONS.map((a) => a.id);
		expect(new Set(ids).size).toBe(ids.length);
		const keys = ACTIONS.flatMap((a) => (a.shortcut ? [a.shortcut] : []));
		expect(new Set(keys).size).toBe(keys.length);
	});

	it('searches the palette', () => {
		expect(searchActions('bold')[0]?.id).toBe('format.bold');
		expect(searchActions('math')[0]?.group).toBe('math');
		expect(searchActions('numbered list').map((a) => a.id)).toEqual(['structure.enumerate']);
		expect(searchActions('zzz')).toEqual([]);
		expect(searchActions('')).toHaveLength(ACTIONS.length);
	});

	it('formats shortcuts', () => {
		expect(shortcutLabel('Mod-Shift-m')).toBe('Ctrl+Shift+M');
		expect(shortcutLabel('Mod-b', true)).toBe('⌘B');
	});
});
