import { ensureSyntaxTree, foldable, syntaxTree } from '@codemirror/language';
import { EditorState } from '@codemirror/state';
import { describe, expect, it } from 'vitest';

import { cleanTitle, outline } from '../outline';
import { environmentName, latex, matchingEnd } from './index';
import { parser } from './parser';

function state(doc: string): EditorState {
	const s = EditorState.create({ doc, extensions: [latex()] });
	ensureSyntaxTree(s, s.doc.length, 5000);
	return s;
}

/** The tree as a compact string, for readable assertions. */
function tree(doc: string): string {
	return parser
		.parse(doc)
		.toString()
		.replace(/"[^"]*",?/g, '')
		.replace(/,\)/g, ')')
		.replace(/\(\)/g, '');
}

describe('parser', () => {
	it('reads commands, groups and comments', () => {
		expect(tree('\\textbf{bold} text % note')).toBe(
			'Document(Command(CommandName),Group(Text),Text,Comment)'
		);
	});

	it('reads environments and their names', () => {
		expect(tree('\\begin{itemize}\\item a\\end{itemize}')).toBe(
			'Document(Begin(BeginCommand,EnvGroup(EnvName)),Command(CommandName),Text,End(EndCommand,EnvGroup(EnvName)))'
		);
	});

	it('reads the four kinds of math', () => {
		expect(tree('$a$ $$b$$ \\(c\\) \\[d\\]')).toBe(
			'Document(Math(InlineMath(Text)),Text,Math(DisplayMath(Text)),Text,Math(ParenMath(Text)),Text,Math(BracketMath(Text)))'
		);
	});

	it('treats escaped characters as commands', () => {
		expect(tree('50\\% of \\$5 \\{x\\}')).toBe(
			'Document(Text,Command(CommandName),Text,Command(CommandName),Text,Command(CommandName),Text,Command(CommandName))'
		);
	});

	it('keeps going after unbalanced input', () => {
		const t = parser.parse('\\section{Open\n\nText $x\n\\section{Next}');
		expect(t.length).toBe('\\section{Open\n\nText $x\n\\section{Next}'.length);
	});
});

describe('environments', () => {
	it('pairs begin and end by name and nesting', () => {
		const doc = '\\begin{a}\\begin{b}\\begin{a}x\\end{a}\\end{b}\\end{a}';
		const s = state(doc);
		const begin = syntaxTree(s).topNode.firstChild!;
		expect(environmentName(s, begin)).toBe('a');
		const end = matchingEnd(s, begin)!;
		expect(end.to).toBe(doc.length);
	});

	it('folds an environment between its lines', () => {
		const doc = '\\begin{figure}\n  \\centering\n  x\n\\end{figure}\n';
		const s = state(doc);
		const line = s.doc.line(1);
		expect(foldable(s, line.from, line.to)).toEqual({ from: line.to, to: s.doc.line(3).to });
	});

	it('folds a section up to the next one of the same level', () => {
		const doc = '\\section{A}\ntext\n\\subsection{B}\nmore\n\\section{C}\nend';
		const s = state(doc);
		const a = s.doc.line(1);
		expect(foldable(s, a.from, a.to)).toEqual({ from: a.to, to: s.doc.line(4).to });
		const b = s.doc.line(3);
		expect(foldable(s, b.from, b.to)).toEqual({ from: b.to, to: s.doc.line(4).to });
	});
});

describe('outline', () => {
	it('lists sections with levels, titles and lines', () => {
		const doc = [
			'\\documentclass{article}',
			'\\begin{document}',
			'\\section{Introduction}\\label{sec:intro}',
			'% \\section{Commented out}',
			'\\subsection*{Background and \\emph{prior} work}',
			'\\section[Short]{A long title}',
			'\\end{document}'
		].join('\n');
		const entries = outline(state(doc));
		expect(entries.map((e) => [e.level, e.title, e.line, e.starred])).toEqual([
			[2, 'Introduction', 3, false],
			[3, 'Background and prior work', 5, true],
			[2, 'A long title', 6, false]
		]);
	});

	it('cleans titles', () => {
		expect(cleanTitle('Costs \\& \\textbf{benefits}~now')).toBe('Costs & benefits now');
	});
});
