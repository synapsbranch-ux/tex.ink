import { describe, expect, it } from 'vitest';

import { markdownToLatex } from './markdown';

const tex = (md: string) => markdownToLatex(md).latex;

describe('markdown to latex', () => {
	it('converts headings and inline formatting', () => {
		expect(tex('# Intro\n## Method *now*')).toBe(
			'\\section{Intro}\n\n\\subsection{Method \\emph{now}}'
		);
		expect(tex('**bold** and _it_ and `a_b` 50% & $x^2$')).toBe(
			'\\textbf{bold} and \\emph{it} and \\texttt{a\\_b} 50\\% \\& $x^2$'
		);
		expect(tex('snake_case_word')).toBe('snake\\_case\\_word');
	});

	it('converts links and images and reports packages', () => {
		const r = markdownToLatex('[site](https://e.org/a#b) ![fig](img.png)');
		expect(r.latex).toBe(
			'\\href{https://e.org/a\\#b}{site} \\includegraphics[width=\\linewidth]{img.png}'
		);
		expect(r.packages).toEqual(['graphicx', 'hyperref']);
	});

	it('converts nested and ordered lists', () => {
		expect(tex('- a\n- b\n  1. c\n  2. d\n- e')).toBe(
			[
				'\\begin{itemize}',
				'\t\\item a',
				'\t\\item b',
				'\t\\begin{enumerate}',
				'\t\t\\item c',
				'\t\t\\item d',
				'\t\\end{enumerate}',
				'\t\\item e',
				'\\end{itemize}'
			].join('\n')
		);
	});

	it('converts code, math, quotes and rules', () => {
		expect(tex('```js\nlet a = {};\n```')).toBe('\\begin{verbatim}\nlet a = {};\n\\end{verbatim}');
		expect(tex('$$\na = b\n$$')).toBe('\\[\na = b\n\\]');
		expect(tex('> quoted **text**')).toBe('\\begin{quote}\nquoted \\textbf{text}\n\\end{quote}');
		expect(tex('---')).toBe('\\noindent\\rule{\\linewidth}{0.4pt}');
	});

	it('converts GFM tables', () => {
		const r = markdownToLatex('| A | B |\n|:--|--:|\n| 1 | 2 |');
		expect(r.latex).toBe(
			'\\begin{tabular}{lr}\n\t\\toprule\n\tA & B \\\\\n\t\\midrule\n\t1 & 2 \\\\\n\t\\bottomrule\n\\end{tabular}'
		);
		expect(r.packages).toContain('booktabs');
	});
});
