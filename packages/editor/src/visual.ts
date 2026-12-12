// Visual mode: the same LaTeX source, drawn closer to the output. Markup around
// headings, bold, italic and the like is hidden, lists get bullets and formulas are
// typeset with MathLive. Wherever the selection touches, the raw source shows, so
// every edit is still a plain text edit (and collaborative editing is unchanged).
import { syntaxTree } from '@codemirror/language';
import { type EditorState, type Extension, StateField } from '@codemirror/state';
import { Decoration, type DecorationSet, EditorView, WidgetType } from '@codemirror/view';
import type { SyntaxNode } from '@lezer/common';
import { convertLatexToMarkup } from 'mathlive/ssr';

import { formulaAt } from './formula';
import { argumentGroup, environmentName, matchingEnd, SECTION_LEVELS } from './lang';

const STYLES: Record<string, string> = {
	'\\textbf': 'cm-visual-bold',
	'\\textit': 'cm-visual-italic',
	'\\emph': 'cm-visual-italic',
	'\\underline': 'cm-visual-underline',
	'\\texttt': 'cm-visual-mono',
	'\\textsc': 'cm-visual-smallcaps'
};

class MathWidget extends WidgetType {
	constructor(
		readonly latex: string,
		readonly display: boolean
	) {
		super();
	}
	override eq(other: MathWidget) {
		return other.latex === this.latex && other.display === this.display;
	}
	toDOM() {
		const el = document.createElement(this.display ? 'div' : 'span');
		el.className = this.display ? 'cm-visual-math cm-visual-math-display' : 'cm-visual-math';
		try {
			el.innerHTML = convertLatexToMarkup(this.latex, {
				defaultMode: this.display ? 'math' : 'inline-math'
			});
		} catch {
			el.textContent = this.latex;
		}
		return el;
	}
	override ignoreEvent() {
		return false;
	}
}

class BulletWidget extends WidgetType {
	constructor(readonly label: string) {
		super();
	}
	override eq(other: BulletWidget) {
		return other.label === this.label;
	}
	toDOM() {
		const el = document.createElement('span');
		el.className = 'cm-visual-bullet';
		el.textContent = this.label;
		return el;
	}
}

const hide = Decoration.replace({});

function touches(state: EditorState, from: number, to: number): boolean {
	return state.selection.ranges.some((r) => r.from <= to && r.to >= from);
}

type Add = (from: number, to: number, deco: Decoration) => void;

function decorateCommand(state: EditorState, node: SyntaxNode, add: Add) {
	const name = state.sliceDoc(node.from, node.to);
	const style = STYLES[name];
	const level = SECTION_LEVELS[name];
	if (style === undefined && level === undefined) {
		if (name === '\\item') {
			if (touches(state, node.from, node.to)) return;
			const label = itemLabel(state, node.from);
			add(node.from, node.to, Decoration.replace({ widget: new BulletWidget(label) }));
		}
		return;
	}
	const group = argumentGroup(state, node);
	if (!group) return;
	if (touches(state, node.from, group.to)) return;
	const cls =
		level !== undefined ? `cm-visual-heading cm-visual-heading-${Math.min(level, 4)}` : style;
	add(node.from, group.from + 1, hide);
	add(group.from + 1, group.to - 1, Decoration.mark({ class: cls }));
	add(group.to - 1, group.to, hide);
}

/** `•` in itemize, the item number in enumerate. */
function itemLabel(state: EditorState, pos: number): string {
	const tree = syntaxTree(state);
	let env: { name: string; from: number } | null = null;
	tree.iterate({
		to: pos,
		enter: (ref) => {
			if (ref.name !== 'Begin') return;
			const name = environmentName(state, ref.node);
			const end = name ? matchingEnd(state, ref.node, tree) : null;
			if (name && end && end.from >= pos && (!env || ref.from > env.from)) {
				env = { name, from: ref.from };
			}
			return false;
		}
	});
	const found = env as { name: string; from: number } | null;
	if (!found || found.name !== 'enumerate') return '•';
	// Count the items of this list, skipping nested environments.
	let depth = 0;
	let n = 0;
	tree.iterate({
		from: found.from + 1,
		to: pos + 1,
		enter: (ref) => {
			if (ref.from <= found.from) return;
			if (ref.name === 'Begin') depth++;
			else if (ref.name === 'End') depth--;
			else if (ref.name === 'CommandName' && depth === 0 && ref.from <= pos) {
				if (state.sliceDoc(ref.from, ref.to) === '\\item') n++;
			}
		}
	});
	return `${n}.`;
}

function build(state: EditorState): DecorationSet {
	const pending: [number, number, Decoration][] = [];
	const add: Add = (from, to, deco) => {
		if (to > from || deco.spec.widget) pending.push([from, to, deco]);
	};
	syntaxTree(state).iterate({
		enter: (ref) => {
			switch (ref.name) {
				case 'Command':
					decorateCommand(state, ref.node, add);
					return false;
				case 'InlineMath':
				case 'DisplayMath':
				case 'ParenMath':
				case 'BracketMath': {
					const f = formulaAt(state, ref.from + 1);
					if (!f || touches(state, f.from, f.to) || f.latex.trim() === '') return false;
					// A display formula spans lines only through a block widget.
					if (state.doc.lineAt(f.from).number !== state.doc.lineAt(f.to).number) return false;
					add(f.from, f.to, Decoration.replace({ widget: new MathWidget(f.latex, f.display) }));
					return false;
				}
				case 'Comment':
					add(ref.from, ref.to, Decoration.mark({ class: 'cm-visual-comment' }));
					return false;
				case 'Begin':
				case 'End':
					add(ref.from, ref.to, Decoration.mark({ class: 'cm-visual-environment' }));
					return false;
				default:
					return undefined;
			}
		}
	});
	// Replacements must not overlap each other; marks may nest anywhere.
	pending.sort((a, b) => a[0] - b[0] || b[1] - a[1]);
	const ranges = [];
	let replacedTo = -1;
	for (const [from, to, deco] of pending) {
		const replaces = deco === hide || deco.spec.widget !== undefined;
		if (replaces) {
			if (from < replacedTo) continue;
			replacedTo = to;
		}
		ranges.push(deco.range(from, to));
	}
	return Decoration.set(ranges, true);
}

const visualDecorations = StateField.define<DecorationSet>({
	create: build,
	update(value, tr) {
		return tr.docChanged || tr.selection || syntaxTree(tr.state) !== syntaxTree(tr.startState)
			? build(tr.state)
			: value;
	},
	provide: (field) => EditorView.decorations.from(field)
});

const visualTheme = EditorView.baseTheme({
	'.cm-visual-bold': { fontWeight: '700' },
	'.cm-visual-italic': { fontStyle: 'italic' },
	'.cm-visual-underline': { textDecoration: 'underline' },
	'.cm-visual-mono': { fontFamily: 'ui-monospace, monospace' },
	'.cm-visual-smallcaps': { fontVariant: 'small-caps' },
	'.cm-visual-heading': { fontWeight: '700', fontFamily: 'ui-serif, Georgia, serif' },
	'.cm-visual-heading-0, .cm-visual-heading-1': { fontSize: '1.6em' },
	'.cm-visual-heading-2': { fontSize: '1.4em' },
	'.cm-visual-heading-3': { fontSize: '1.2em' },
	'.cm-visual-heading-4': { fontSize: '1.05em' },
	'.cm-visual-comment': { opacity: '0.6' },
	'.cm-visual-environment': { fontSize: '0.85em', opacity: '0.7' },
	'.cm-visual-bullet': { display: 'inline-block', minWidth: '1.2em', fontWeight: '700' },
	'.cm-visual-math': { cursor: 'text' },
	'.cm-visual-math-display': { display: 'block', textAlign: 'center' }
});

/** The visual mode extension; put it in a compartment to switch modes live. */
export function visualMode(): Extension {
	return [visualDecorations, visualTheme];
}
