import { describe, expect, it } from 'vitest';

import { emptyTable, escapeLatex, parseTabular, tableFromDelimited, tableToLatex } from './table';

describe('table generator', () => {
	it('writes a booktabs float', () => {
		const t = {
			...emptyTable(2, 2),
			rows: [
				['Name', 'Score'],
				['Ada', '10']
			],
			align: ['l', 'r'] as const,
			caption: 'Results',
			label: 'tab:results'
		};
		expect(tableToLatex({ ...t, align: [...t.align] })).toBe(
			[
				'\\begin{table}[htbp]',
				'\t\\centering',
				'\t\\caption{Results}',
				'\t\\label{tab:results}',
				'\t\\begin{tabular}{lr}',
				'\t\t\\toprule',
				'\t\tName & Score \\\\',
				'\t\t\\midrule',
				'\t\tAda & 10 \\\\',
				'\t\t\\bottomrule',
				'\t\\end{tabular}',
				'\\end{table}'
			].join('\n')
		);
	});

	it('writes a fully ruled inline tabular', () => {
		const out = tableToLatex({
			...emptyTable(2, 2),
			rows: [
				['a', 'b'],
				['c', 'd']
			],
			borders: 'all',
			float: false
		});
		expect(out).toBe(
			'\\begin{tabular}{|l|l|}\n\t\\hline\n\ta & b \\\\\n\t\\hline\n\tc & d \\\\\n\t\\hline\n\\end{tabular}'
		);
	});

	it('round-trips through the parser', () => {
		const model = {
			...emptyTable(3, 3),
			rows: [
				['H1', 'H2', '\\textbf{x & y}'],
				['1', '2', '3'],
				['a', '', 'R\\&D']
			],
			align: ['c', 'l', 'r'] as ('c' | 'l' | 'r')[],
			caption: 'Cap',
			label: 'tab:x'
		};
		const parsed = parseTabular(tableToLatex(model));
		expect(parsed).toEqual(model);
		expect(parseTabular('no table')).toBeNull();
	});

	it('reads pasted spreadsheet and CSV data', () => {
		expect(tableFromDelimited('a\tb\n1\t50%\n').rows).toEqual([
			['a', 'b'],
			['1', '50\\%']
		]);
		expect(tableFromDelimited('"x, y",z\n"say ""hi""",_').rows).toEqual([
			['x, y', 'z'],
			['say "hi"', '\\_']
		]);
		expect(escapeLatex('a_b & {c} ~ \\')).toBe(
			'a\\_b \\& \\{c\\} \\textasciitilde{} \\textbackslash{}'
		);
	});
});
