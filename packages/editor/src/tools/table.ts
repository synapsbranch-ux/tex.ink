// Table generator: a small table model, LaTeX output, and parsing back from an
// existing `tabular` or from pasted spreadsheet data.

export type Align = 'l' | 'c' | 'r';
export type Borders = 'none' | 'all' | 'booktabs';

export interface TableModel {
	rows: string[][];
	align: Align[];
	borders: Borders;
	/** First row is a header (a rule below it). */
	header: boolean;
	caption: string;
	label: string;
	/** Wrap in a floating `table` environment. */
	float: boolean;
}

export function emptyTable(rows = 3, cols = 3): TableModel {
	return {
		rows: Array.from({ length: rows }, () => Array.from({ length: cols }, () => '')),
		align: Array.from({ length: cols }, () => 'l' as Align),
		borders: 'booktabs',
		header: true,
		caption: '',
		label: '',
		float: true
	};
}

const SPECIALS: Record<string, string> = {
	'\\': '\\textbackslash{}',
	'&': '\\&',
	'%': '\\%',
	$: '\\$',
	'#': '\\#',
	_: '\\_',
	'{': '\\{',
	'}': '\\}',
	'~': '\\textasciitilde{}',
	'^': '\\textasciicircum{}'
};

/** Escapes text so LaTeX prints it as is. */
export function escapeLatex(text: string): string {
	return text.replace(/[\\&%$#_{}~^]/g, (c) => SPECIALS[c] ?? c);
}

/** Packages the generated table needs. */
export function tablePackages(model: TableModel): string[] {
	return model.borders === 'booktabs' ? ['booktabs'] : [];
}

export function tableToLatex(model: TableModel): string {
	const cols = Math.max(model.align.length, ...model.rows.map((r) => r.length), 1);
	const align = Array.from({ length: cols }, (_, i) => model.align[i] ?? 'l');
	const spec = model.borders === 'all' ? `|${align.join('|')}|` : align.join('');
	const top =
		model.borders === 'booktabs' ? '\\toprule' : model.borders === 'all' ? '\\hline' : null;
	const mid = model.borders === 'booktabs' ? '\\midrule' : '\\hline';
	const bottom =
		model.borders === 'booktabs' ? '\\bottomrule' : model.borders === 'all' ? '\\hline' : null;

	const ind = model.float ? '\t' : '';
	const lines: string[] = [`${ind}\\begin{tabular}{${spec}}`];
	if (top) lines.push(`${ind}\t${top}`);
	model.rows.forEach((row, i) => {
		const cells = Array.from({ length: cols }, (_, c) => (row[c] ?? '').trim());
		lines.push(`${ind}\t${cells.join(' & ')} \\\\`);
		const last = i === model.rows.length - 1;
		if (last) return;
		if ((i === 0 && model.header && model.borders !== 'none') || model.borders === 'all') {
			lines.push(`${ind}\t${mid}`);
		} else if (i === 0 && model.header) {
			lines.push(`${ind}\t\\hline`);
		}
	});
	if (bottom) lines.push(`${ind}\t${bottom}`);
	lines.push(`${ind}\\end{tabular}`);
	if (!model.float) return lines.join('\n');
	const out = ['\\begin{table}[htbp]', '\t\\centering'];
	if (model.caption) out.push(`\t\\caption{${model.caption}}`);
	if (model.label) out.push(`\t\\label{${model.label}}`);
	return [...out, ...lines, '\\end{table}'].join('\n');
}

/** Splits on `sep` at brace depth zero, ignoring escaped separators. */
function splitTop(text: string, sep: string): string[] {
	const out: string[] = [];
	let depth = 0;
	let cur = '';
	for (let i = 0; i < text.length; i++) {
		const ch = text[i] ?? '';
		if (depth === 0 && text.startsWith(sep, i)) {
			out.push(cur);
			cur = '';
			i += sep.length - 1;
			continue;
		}
		if (ch === '\\') {
			cur += ch + (text[i + 1] ?? '');
			i++;
			continue;
		}
		if (ch === '{') depth++;
		if (ch === '}') depth--;
		cur += ch;
	}
	out.push(cur);
	return out;
}

/** Reads the first `tabular` in `text` back into a model; null when there is none. */
export function parseTabular(text: string): TableModel | null {
	const begin = /\\begin\{tabular\}\s*\{((?:[^{}]|\{[^{}]*\})*)\}/.exec(text);
	if (!begin) return null;
	const bodyStart = begin.index + begin[0].length;
	const end = text.indexOf('\\end{tabular}', bodyStart);
	if (end < 0) return null;
	const spec = begin[1] ?? '';
	const align = [...spec.replace(/\{[^}]*\}/g, '')].filter((c): c is Align =>
		['l', 'c', 'r'].includes(c)
	);
	let body = text.slice(bodyStart, end);
	const booktabs = /\\(top|mid|bottom)rule/.test(body);
	const hlines = (body.match(/\\hline/g) ?? []).length;
	body = body.replace(/\\(toprule|midrule|bottomrule|hline)\b/g, '');
	const rows = splitTop(body, '\\\\')
		.map((r) => r.trim())
		.filter((r, i, all) => r !== '' || i < all.length - 1)
		.filter((r) => r !== '')
		.map((r) => splitTop(r, '&').map((c) => c.trim()));
	const borders: Borders = booktabs
		? 'booktabs'
		: spec.includes('|') || hlines > 1
			? 'all'
			: 'none';
	const caption = /\\caption\{([^}]*)\}/.exec(text)?.[1] ?? '';
	const label = /\\label\{([^}]*)\}/.exec(text)?.[1] ?? '';
	return {
		rows,
		align,
		borders,
		header: booktabs || hlines > 0,
		caption,
		label,
		float: /\\begin\{table\*?\}/.test(text)
	};
}

/** Builds a table from pasted TSV (spreadsheets) or CSV, escaping the cells. */
export function tableFromDelimited(text: string): TableModel {
	const lines = text.replace(/\r\n?/g, '\n').replace(/\n+$/, '').split('\n');
	const tab = lines.some((l) => l.includes('\t'));
	const rows = lines.map((l) => (tab ? l.split('\t') : parseCsvLine(l)).map(escapeLatex));
	const cols = Math.max(...rows.map((r) => r.length), 1);
	return { ...emptyTable(0, cols), rows };
}

function parseCsvLine(line: string): string[] {
	const out: string[] = [];
	let cur = '';
	let quoted = false;
	for (let i = 0; i < line.length; i++) {
		const ch = line[i];
		if (quoted) {
			if (ch === '"' && line[i + 1] === '"') {
				cur += '"';
				i++;
			} else if (ch === '"') quoted = false;
			else cur += ch;
		} else if (ch === '"') quoted = true;
		else if (ch === ',') {
			out.push(cur);
			cur = '';
		} else cur += ch;
	}
	out.push(cur);
	return out;
}
