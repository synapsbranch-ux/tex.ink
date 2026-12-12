// Formula editor support: finds the formula under the cursor, writes an edited
// formula back, and mounts a MathLive field for visual editing. MathLive loads on
// demand so it stays out of the editor's first download.
import { syntaxTree } from '@codemirror/language';
import { EditorSelection, type EditorState } from '@codemirror/state';
import type { EditorView } from '@codemirror/view';

import { environmentName, matchingEnd } from './lang';

/** Display math environments whose body the formula editor can edit. */
export const MATH_ENVIRONMENTS = new Set([
	'equation',
	'equation*',
	'align',
	'align*',
	'gather',
	'gather*',
	'multline',
	'multline*',
	'displaymath',
	'math'
]);

export interface FormulaTarget {
	/** Whole formula including delimiters. */
	from: number;
	to: number;
	/** The formula's body. */
	bodyFrom: number;
	bodyTo: number;
	latex: string;
	display: boolean;
	/** `$`, `$$`, `\(`, `\[` or the environment name. */
	kind: string;
}

const DELIMS: Record<string, [string, boolean]> = {
	InlineMath: ['$', false],
	DisplayMath: ['$$', true],
	ParenMath: ['\\(', false],
	BracketMath: ['\\[', true]
};

/** The formula that contains `pos` (default: the main cursor), or null. */
export function formulaAt(
	state: EditorState,
	pos = state.selection.main.head
): FormulaTarget | null {
	const tree = syntaxTree(state);
	for (const side of [1, -1] as const) {
		let node: ReturnType<typeof tree.resolveInner> | null = tree.resolveInner(pos, side);
		for (; node; node = node.parent) {
			const delim = DELIMS[node.name];
			if (delim) {
				const [open, display] = delim;
				const close = { $: '$', $$: '$$', '\\(': '\\)', '\\[': '\\]' }[open] ?? open;
				const closed = state.sliceDoc(node.to - close.length, node.to) === close;
				const bodyFrom = node.from + open.length;
				const bodyTo =
					closed && node.to - close.length >= bodyFrom ? node.to - close.length : node.to;
				return {
					from: node.from,
					to: node.to,
					bodyFrom,
					bodyTo,
					latex: state.sliceDoc(bodyFrom, bodyTo),
					display,
					kind: open
				};
			}
		}
	}
	return environmentAt(state, pos);
}

function environmentAt(state: EditorState, pos: number): FormulaTarget | null {
	const tree = syntaxTree(state);
	let best: FormulaTarget | null = null;
	tree.iterate({
		to: pos,
		enter: (ref) => {
			if (ref.name !== 'Begin') return;
			const name = environmentName(state, ref.node);
			if (!name || !MATH_ENVIRONMENTS.has(name)) return false;
			const end = matchingEnd(state, ref.node, tree);
			if (!end || pos < ref.from || pos > end.to) return false;
			const target = {
				from: ref.from,
				to: end.to,
				bodyFrom: ref.to,
				bodyTo: end.from,
				latex: state.sliceDoc(ref.to, end.from).trim(),
				display: true,
				kind: name
			};
			// Innermost wins.
			if (!best || target.from >= best.from) best = target;
			return false;
		}
	});
	return best;
}

/**
 * Writes `latex` into `target`'s body, or inserts a new formula at the selection
 * (`\(…\)` inline, `\[…\]` display) when there is no target.
 */
export function applyFormula(
	view: EditorView,
	target: FormulaTarget | null,
	latex: string,
	display = false
): boolean {
	const { state } = view;
	if (state.readOnly) return false;
	if (target) {
		const env = !(target.kind in { $: 1, $$: 1, '\\(': 1, '\\[': 1 });
		const body = env ? `\n\t${latex.trim()}\n` : latex;
		view.dispatch({
			changes: { from: target.bodyFrom, to: target.bodyTo, insert: body },
			selection: EditorSelection.cursor(target.bodyFrom + body.length),
			userEvent: 'input',
			scrollIntoView: true
		});
		return true;
	}
	const [open, close] = display ? ['\\[', '\\]'] : ['\\(', '\\)'];
	const range = state.selection.main;
	const insert = `${open}${latex}${close}`;
	view.dispatch({
		changes: { from: range.from, to: range.to, insert },
		selection: EditorSelection.cursor(range.from + insert.length),
		userEvent: 'input',
		scrollIntoView: true
	});
	return true;
}

export interface FormulaField {
	/** The current value as LaTeX. */
	value(): string;
	focus(): void;
	destroy(): void;
}

export interface FormulaFieldOptions {
	latex: string;
	onInput?: (latex: string) => void;
	/** Enter. */
	onSubmit?: (latex: string) => void;
	/** Escape. */
	onCancel?: () => void;
}

/** Mounts a MathLive field into `container`. Browser only. */
export async function mountFormulaField(
	container: HTMLElement,
	options: FormulaFieldOptions
): Promise<FormulaField> {
	const { MathfieldElement } = await import('mathlive');
	// Fonts and sounds are served by the app, never from a CDN (CSP).
	MathfieldElement.fontsDirectory = null;
	MathfieldElement.soundsDirectory = null;
	const field = new MathfieldElement();
	field.value = options.latex;
	field.smartMode = false;
	field.addEventListener('input', () => options.onInput?.(field.value));
	field.addEventListener('keydown', (event) => {
		if (event.key === 'Enter' && !event.shiftKey) {
			event.preventDefault();
			options.onSubmit?.(field.value);
		} else if (event.key === 'Escape') {
			event.preventDefault();
			options.onCancel?.();
		}
	});
	container.append(field);
	return {
		value: () => field.value,
		focus: () => field.focus(),
		destroy: () => field.remove()
	};
}
