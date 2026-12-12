import { EditorSelection, EditorState } from '@codemirror/state';
import { EditorView } from '@codemirror/view';
import { afterEach, describe, expect, it } from 'vitest';

import { applyFormula, formulaAt } from './formula';
import { latex } from './lang';
import { visualMode } from './visual';

const views: EditorView[] = [];
afterEach(() => views.splice(0).forEach((v) => v.destroy()));

function view(doc: string, cursor = doc.length, visual = true): EditorView {
	const v = new EditorView({
		state: EditorState.create({
			doc,
			selection: EditorSelection.cursor(cursor),
			extensions: [latex(), visual ? visualMode() : []]
		}),
		parent: document.body
	});
	views.push(v);
	return v;
}

describe('visual mode', () => {
	it('hides markup around formatting and headings', () => {
		const v = view('\\section{Intro}\nSome \\textbf{bold} text.\n');
		const text = v.contentDOM.textContent ?? '';
		expect(text).toContain('Intro');
		expect(text).not.toContain('\\section');
		expect(text).not.toContain('\\textbf');
		expect(v.contentDOM.querySelector('.cm-visual-bold')?.textContent).toBe('bold');
		expect(v.contentDOM.querySelector('.cm-visual-heading')?.textContent).toBe('Intro');
	});

	it('shows the source where the cursor is', () => {
		const doc = 'A \\emph{word} here';
		const v = view(doc, doc.indexOf('word') + 1);
		expect(v.contentDOM.textContent).toContain('\\emph{word}');
		v.dispatch({ selection: { anchor: 0 } });
		expect(v.contentDOM.textContent).not.toContain('\\emph');
	});

	it('typesets formulas and numbers list items', () => {
		const v = view(
			'Let $x^2$ be.\n\\begin{enumerate}\n\\item one\n\\item two\n\\end{enumerate}\n',
			0
		);
		expect(v.contentDOM.querySelector('.cm-visual-math')).not.toBeNull();
		expect(v.contentDOM.textContent).not.toContain('$x^2$');
		const bullets = [...v.contentDOM.querySelectorAll('.cm-visual-bullet')].map(
			(b) => b.textContent
		);
		expect(bullets).toEqual(['1.', '2.']);
	});

	it('leaves the document text untouched', () => {
		const doc = '\\section{A} \\textbf{b} $c$';
		const v = view(doc, 0);
		expect(v.state.doc.toString()).toBe(doc);
	});
});

describe('formula editor', () => {
	it('finds inline, display and environment formulas', () => {
		const s = (doc: string, at: string) =>
			formulaAt(EditorState.create({ doc, extensions: [latex()] }), doc.indexOf(at));
		expect(s('a $x+1$ b', 'x')).toMatchObject({ latex: 'x+1', display: false, kind: '$' });
		expect(s('a \\[y\\] b', 'y')).toMatchObject({ latex: 'y', display: true, kind: '\\[' });
		expect(s('\\begin{align}\n  a &= b\n\\end{align}', 'a &')).toMatchObject({
			latex: 'a &= b',
			kind: 'align'
		});
		expect(s('plain text', 'text')).toBeNull();
	});

	it('writes an edited formula back or inserts a new one', () => {
		const v = view('a $x$ b', 3, false);
		applyFormula(v, formulaAt(v.state), '\\frac{1}{2}');
		expect(v.state.doc.toString()).toBe('a $\\frac{1}{2}$ b');
		const w = view('a  b', 2, false);
		applyFormula(w, null, 'z', true);
		expect(w.state.doc.toString()).toBe('a \\[z\\] b');
		const e = view('\\begin{equation}x\\end{equation}', 17, false);
		applyFormula(e, formulaAt(e.state), 'y');
		expect(e.state.doc.toString()).toBe('\\begin{equation}\n\ty\n\\end{equation}');
	});
});
