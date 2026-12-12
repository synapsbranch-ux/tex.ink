// Markdown to LaTeX: converts pasted or imported Markdown (CommonMark basics plus
// GFM tables and `$` math) into LaTeX body text. Returns the packages it needs.
import { type Align, emptyTable, escapeLatex, tableToLatex } from './table';

export interface MarkdownResult {
	latex: string;
	packages: string[];
}

const HEADINGS = [
	'section',
	'subsection',
	'subsubsection',
	'paragraph',
	'subparagraph',
	'subparagraph'
];

/** Converts inline Markdown: code, math, images, links, bold, italic, strike, escapes. */
export function inlineToLatex(text: string, packages: Set<string>): string {
	let out = '';
	let i = 0;
	while (i < text.length) {
		const rest = text.slice(i);
		let m: RegExpExecArray | null;
		if ((m = /^\\([\\`*_{}[\]()#+\-.!$|~])/.exec(rest))) {
			out += escapeLatex(m[1] ?? '');
		} else if ((m = /^(`+)([\s\S]*?[^`])\1(?!`)/.exec(rest))) {
			out += `\\texttt{${escapeLatex((m[2] ?? '').trim())}}`;
		} else if ((m = /^\$\$([\s\S]+?)\$\$/.exec(rest))) {
			out += `\\[${m[1]}\\]`;
		} else if ((m = /^\$(?!\s)([^$\n]+?)(?<!\s)\$/.exec(rest))) {
			out += `$${m[1]}$`;
		} else if ((m = /^!\[([^\]]*)\]\(([^)\s]+)(?:\s+"[^"]*")?\)/.exec(rest))) {
			packages.add('graphicx');
			out += `\\includegraphics[width=\\linewidth]{${m[2]}}`;
		} else if ((m = /^\[([^\]]+)\]\(([^)\s]+)(?:\s+"[^"]*")?\)/.exec(rest))) {
			packages.add('hyperref');
			out += `\\href{${escapeUrl(m[2] ?? '')}}{${inlineToLatex(m[1] ?? '', packages)}}`;
		} else if ((m = /^<(https?:\/\/[^>\s]+)>/.exec(rest))) {
			packages.add('hyperref');
			out += `\\url{${escapeUrl(m[1] ?? '')}}`;
		} else if ((m = /^(\*\*|__)(?=\S)([\s\S]+?\S)\1/.exec(rest))) {
			out += `\\textbf{${inlineToLatex(m[2] ?? '', packages)}}`;
		} else if ((m = /^(\*|_)(?=\S)([\s\S]+?\S)\1(?![*_\w])/.exec(rest))) {
			out += `\\emph{${inlineToLatex(m[2] ?? '', packages)}}`;
		} else if ((m = /^~~(?=\S)([\s\S]+?\S)~~/.exec(rest))) {
			packages.add('ulem');
			out += `\\sout{${inlineToLatex(m[1] ?? '', packages)}}`;
		} else if ((m = /^ {2,}\n/.exec(rest))) {
			out += '\\\\\n';
		} else {
			// A word character run is copied in one step so `snake_case` stays literal.
			const word = /^[A-Za-z0-9]+(?:_[A-Za-z0-9]+)+/.exec(rest);
			const chunk = word ? word[0] : (rest[0] ?? '');
			out += escapeLatex(chunk);
			i += chunk.length;
			continue;
		}
		i += m[0].length;
	}
	return out;
}

function escapeUrl(url: string): string {
	return url.replace(/[%#]/g, (c) => `\\${c}`);
}

interface ListItem {
	ordered: boolean;
	indent: number;
	text: string;
}

const LIST_ITEM = /^(\s*)([-*+]|\d+[.)])\s+(.*)$/;
const TABLE_RULE = /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$/;

function tableRow(line: string): string[] {
	const trimmed = line.trim().replace(/^\|/, '').replace(/\|$/, '');
	return trimmed.split(/(?<!\\)\|/).map((c) => c.trim());
}

function renderList(items: ListItem[], packages: Set<string>): string {
	const lines: string[] = [];
	const stack: { indent: number; env: string }[] = [];
	const pad = (n: number) => '\t'.repeat(n);
	for (const item of items) {
		while (stack.length > 1 && item.indent < (stack.at(-1)?.indent ?? 0)) {
			const done = stack.pop();
			lines.push(`${pad(stack.length)}\\end{${done?.env}}`);
		}
		const top = stack.at(-1);
		if (!top || item.indent > top.indent) {
			const env = item.ordered ? 'enumerate' : 'itemize';
			lines.push(`${pad(stack.length)}\\begin{${env}}`);
			stack.push({ indent: item.indent, env });
		}
		const task = /^\[([ xX])\]\s+(.*)$/.exec(item.text);
		if (task) {
			packages.add('amssymb');
			const box = task[1] === ' ' ? '$\\square$' : '$\\boxtimes$';
			lines.push(`${pad(stack.length)}\\item[${box}] ${inlineToLatex(task[2] ?? '', packages)}`);
		} else {
			lines.push(`${pad(stack.length)}\\item ${inlineToLatex(item.text, packages)}`);
		}
	}
	while (stack.length > 0) {
		const done = stack.pop();
		lines.push(`${pad(stack.length)}\\end{${done?.env}}`);
	}
	return lines.join('\n');
}

export function markdownToLatex(markdown: string): MarkdownResult {
	const packages = new Set<string>();
	const lines = markdown.replace(/\r\n?/g, '\n').split('\n');
	const blocks: string[] = [];
	let i = 0;
	const at = (n: number) => lines[n] ?? '';
	while (i < lines.length) {
		const line = at(i);
		let m: RegExpExecArray | null;
		if (line.trim() === '') {
			i++;
		} else if ((m = /^(```+|~~~+)\s*(\S*)/.exec(line))) {
			const fence = m[1] ?? '```';
			const body: string[] = [];
			i++;
			while (i < lines.length && !at(i).startsWith(fence)) body.push(at(i++));
			i++;
			if (m[2] === 'math') {
				packages.add('amsmath');
				blocks.push(`\\[\n${body.join('\n')}\n\\]`);
			} else if (m[2] === 'latex' || m[2] === 'tex') {
				blocks.push(body.join('\n'));
			} else {
				blocks.push(`\\begin{verbatim}\n${body.join('\n')}\n\\end{verbatim}`);
			}
		} else if (/^\$\$\s*$/.test(line)) {
			const body: string[] = [];
			i++;
			while (i < lines.length && !/^\$\$\s*$/.test(at(i))) body.push(at(i++));
			i++;
			packages.add('amsmath');
			blocks.push(`\\[\n${body.join('\n')}\n\\]`);
		} else if ((m = /^(#{1,6})\s+(.*?)\s*#*\s*$/.exec(line))) {
			const level = HEADINGS[(m[1]?.length ?? 1) - 1] ?? 'paragraph';
			blocks.push(`\\${level}{${inlineToLatex(m[2] ?? '', packages)}}`);
			i++;
		} else if (/^\s*([-*_])(\s*\1){2,}\s*$/.test(line)) {
			blocks.push('\\noindent\\rule{\\linewidth}{0.4pt}');
			i++;
		} else if (line.startsWith('>')) {
			const body: string[] = [];
			while (i < lines.length && at(i).startsWith('>')) body.push(at(i++).replace(/^>\s?/, ''));
			const inner = markdownToLatex(body.join('\n'));
			inner.packages.forEach((p) => packages.add(p));
			blocks.push(`\\begin{quote}\n${inner.latex}\n\\end{quote}`);
		} else if (line.includes('|') && TABLE_RULE.test(at(i + 1))) {
			const header = tableRow(line);
			const align: Align[] = tableRow(at(i + 1)).map((c) =>
				c.startsWith(':') && c.endsWith(':') ? 'c' : c.endsWith(':') ? 'r' : 'l'
			);
			const rows = [header];
			i += 2;
			while (i < lines.length && at(i).includes('|') && at(i).trim() !== '') {
				rows.push(tableRow(at(i++)));
			}
			packages.add('booktabs');
			blocks.push(
				tableToLatex({
					...emptyTable(0, header.length),
					rows: rows.map((r) => r.map((c) => inlineToLatex(c, packages))),
					align,
					float: false
				})
			);
		} else if (LIST_ITEM.test(line)) {
			const items: ListItem[] = [];
			while (i < lines.length) {
				const l = at(i);
				const item = LIST_ITEM.exec(l);
				if (item) {
					items.push({
						indent: (item[1] ?? '').replace(/\t/g, '    ').length,
						ordered: /\d/.test(item[2] ?? ''),
						text: item[3] ?? ''
					});
					i++;
				} else if (l.trim() !== '' && /^\s+/.test(l) && items.length > 0) {
					const last = items[items.length - 1];
					if (last) last.text += ` ${l.trim()}`;
					i++;
				} else break;
			}
			blocks.push(renderList(items, packages));
		} else {
			const para: string[] = [];
			while (
				i < lines.length &&
				at(i).trim() !== '' &&
				!/^(#{1,6}\s|```|~~~|>|\$\$\s*$)/.test(at(i)) &&
				!(para.length > 0 && LIST_ITEM.test(at(i)))
			) {
				para.push(at(i++));
			}
			blocks.push(inlineToLatex(para.join('\n'), packages));
		}
	}
	return { latex: blocks.join('\n\n'), packages: [...packages].sort() };
}
