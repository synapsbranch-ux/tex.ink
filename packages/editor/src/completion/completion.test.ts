import { CompletionContext, type CompletionResult } from '@codemirror/autocomplete';
import { EditorState } from '@codemirror/state';
import { describe, expect, it } from 'vitest';

import { latex } from '../lang';
import {
	EMPTY_INDEX,
	latexCompletions,
	packageCatalog,
	projectIndex,
	type ProjectIndex,
	scanBib,
	scanLatex
} from './index';

function complete(doc: string, index: Partial<ProjectIndex> = {}): CompletionResult | null {
	const pos = doc.indexOf('|');
	const text = doc.replace('|', '');
	const state = EditorState.create({
		doc: text,
		extensions: [latex(), projectIndex.of(() => ({ ...EMPTY_INDEX, ...index }))]
	});
	// Without a catalog the answer is synchronous.
	return latexCompletions(new CompletionContext(state, pos, false)) as CompletionResult | null;
}

async function completeWithCatalog(doc: string, catalog: (q: string) => Promise<string[]>) {
	const pos = doc.indexOf('|');
	const state = EditorState.create({
		doc: doc.replace('|', ''),
		extensions: [
			latex(),
			packageCatalog.of(async (q) =>
				(await catalog(q)).map((name) => ({ name, detail: 'from TeX Live' }))
			)
		]
	});
	return latexCompletions(new CompletionContext(state, pos, false));
}

const labels = (r: CompletionResult | null) => r?.options.map((o) => o.label) ?? [];

describe('latexCompletions', () => {
	it('offers commands after a backslash', () => {
		const r = complete('Some \\sec|');
		expect(r?.from).toBe(5);
		expect(labels(r)).toContain('\\section');
	});

	it('offers commands the document defines', () => {
		const r = complete('\\newcommand{\\R}{\\mathbb{R}}\\newcommand\\vect[1]{\\mathbf{#1}}\n\\|');
		expect(labels(r)).toEqual(expect.arrayContaining(['\\R', '\\vect']));
	});

	it('offers labels inside \\ref, from the document and the project', () => {
		const r = complete('\\label{sec:intro} see \\ref{sec|}', { labels: ['fig:plot'] });
		expect(labels(r)).toEqual(['sec:intro', 'fig:plot']);
		expect(r?.from).toBe('\\label{sec:intro} see \\ref{'.length);
	});

	it('offers citation keys, also after a comma and an optional argument', () => {
		const citations = [{ key: 'knuth84', title: 'The TeXbook', author: 'Knuth', year: '1984' }];
		expect(labels(complete('\\cite{|}', { citations }))).toEqual(['knuth84']);
		const r = complete('\\parencite[p.~3]{lamport94, kn|}', { citations });
		expect(labels(r)).toEqual(['knuth84']);
		expect(r?.options[0]?.detail).toBe('Knuth, 1984');
	});

	it('offers files by kind', () => {
		const files = ['main.tex', 'chap/intro.tex', 'img/plot.png', 'refs.bib'];
		expect(labels(complete('\\input{|}', { files }))).toEqual(['main', 'chap/intro']);
		expect(labels(complete('\\includegraphics[width=3cm]{|}', { files }))).toEqual([
			'img/plot.png'
		]);
		expect(labels(complete('\\addbibresource{|}', { files }))).toEqual(['refs.bib']);
	});

	it('offers packages and environments', () => {
		expect(labels(complete('\\usepackage[utf8]{amsmath, gra|}'))).toContain('graphicx');
		const r = complete('\\begin{ite|}');
		expect(labels(r)).toContain('itemize');
		expect(r?.to).toBe('\\begin{ite}'.length);
	});

	it('stays quiet in plain text', () => {
		expect(complete('plain text|')).toBeNull();
	});
});

describe('scanning', () => {
	it('finds labels, commands and environments, ignoring comments', () => {
		const found = scanLatex(
			'\\label{a}\n% \\label{hidden}\n\\newcommand{\\x}[2]{}\\DeclareMathOperator{\\Tr}{Tr}\\newenvironment{note}{}{}'
		);
		expect(found.labels).toEqual(['a']);
		expect(found.commands).toEqual([
			{ name: 'x', args: 2 },
			{ name: 'Tr', args: 0 }
		]);
		expect(found.environments).toEqual(['note']);
	});

	it('reads bibliography entries', () => {
		const bib = `@book{knuth84,\n  author = {Donald E. Knuth},\n  title = {The {\\TeX}book},\n  year = 1984,\n}\n@comment{x,\n}\n@article{doe20,\n  title = "A study",\n  date = {2020-05-01},\n}\n`;
		expect(scanBib(bib)).toEqual([
			{ key: 'knuth84', author: 'Donald E. Knuth', title: 'The \\TeXbook', year: undefined },
			{ key: 'doe20', author: undefined, title: 'A study', year: '2020' }
		]);
	});

	it('adds TeX Live catalog packages after two letters', async () => {
		const asked: string[] = [];
		const catalog = async (q: string) => {
			asked.push(q);
			return ['tikz-cd', 'tikzpagenodes', 'amsmath'];
		};
		const r = await completeWithCatalog('\\usepackage{tik|}', catalog);
		expect(asked).toEqual(['tik']);
		expect(labels(r)).toEqual(expect.arrayContaining(['tikz-cd', 'tikzpagenodes', 'graphicx']));
		// Common packages are not listed twice; catalog results are re-asked per prefix.
		expect(labels(r).filter((l) => l === 'amsmath')).toHaveLength(1);
		expect(r?.validFor).toBeUndefined();
		// One letter: only the built-in list, no request.
		const short = await completeWithCatalog('\\usepackage{t|}', catalog);
		expect(asked).toEqual(['tik']);
		expect(short?.validFor).toBeDefined();
	});

	it('falls back to the common list when the catalog fails', async () => {
		const r = await completeWithCatalog('\\usepackage{ams|}', () => Promise.reject(new Error('x')));
		expect(labels(r)).toContain('amsmath');
	});
});
