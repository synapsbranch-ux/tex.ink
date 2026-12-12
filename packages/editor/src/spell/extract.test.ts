import { describe, expect, it } from 'vitest';

import { extractWords } from './extract';

const words = (text: string) => extractWords(text).map((w) => w.text);

describe('extractWords', () => {
	it('keeps prose and skips commands, math and comments', () => {
		expect(
			words('Hello \\textbf{bold wrold} with $x^2 + y$ and \\(a\\) % a commment\nnext line.')
		).toEqual(['Hello', 'bold', 'wrold', 'with', 'and', 'next', 'line']);
	});

	it('skips name arguments but keeps prose arguments', () => {
		expect(
			words(
				'See \\ref{fig:plot} and \\cite[p.~3]{knuth84}. \\section{Introducton} \\usepackage[utf8]{inputenc} \\href{https://x.org}{the site}'
			)
		).toEqual(['See', 'and', 'Introducton', 'the', 'site']);
	});

	it('skips math and code environments, and table specs', () => {
		const text =
			'\\begin{equation}\n\\alpha = \\beta\n\\end{equation}\nText \\begin{tabular}{lcr} cell \\end{tabular} \\begin{verbatim}codee\\end{verbatim} end';
		expect(words(text)).toEqual(['Text', 'cell', 'end']);
	});

	it('handles verb, display math, escapes, apostrophes and accents', () => {
		expect(words("\\verb|xyzzy| $$E=mc^2$$ 50\\% l'école déjà vu don't")).toEqual([
			"l'école",
			'déjà',
			'vu',
			"don't"
		]);
	});

	it('skips acronyms, identifiers and single letters', () => {
		expect(words('NASA uses x and var_name and h2o')).toEqual(['uses', 'and', 'and']);
	});

	it('gives offsets into the text', () => {
		const [w] = extractWords('\\emph{Helo}', 10);
		expect(w).toEqual({ from: 16, to: 20, text: 'Helo' });
	});
});
