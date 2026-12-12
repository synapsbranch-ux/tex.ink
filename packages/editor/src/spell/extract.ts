/**
 * The words of LaTeX source that a spellchecker should see: prose only.
 * Commands, math, comments, verbatim and code environments, and the
 * arguments that hold names rather than prose (labels, references,
 * citations, file names, packages, lengths, colours) are skipped.
 */

export interface Word {
	from: number;
	to: number;
	text: string;
}

/** Commands whose arguments are names or code, never prose. */
const NAME_ARGS = new Set([
	'label',
	'ref',
	'eqref',
	'pageref',
	'autoref',
	'cref',
	'Cref',
	'nameref',
	'cite',
	'citep',
	'citet',
	'citealp',
	'citeauthor',
	'citeyear',
	'parencite',
	'textcite',
	'autocite',
	'footcite',
	'nocite',
	'usepackage',
	'RequirePackage',
	'documentclass',
	'input',
	'include',
	'includeonly',
	'includegraphics',
	'graphicspath',
	'bibliography',
	'bibliographystyle',
	'addbibresource',
	'url',
	'href',
	'hyperref',
	'begin',
	'end',
	'newcommand',
	'renewcommand',
	'providecommand',
	'newenvironment',
	'renewenvironment',
	'DeclareMathOperator',
	'newtheorem',
	'setlength',
	'addtolength',
	'setcounter',
	'addtocounter',
	'newcounter',
	'newlength',
	'vspace',
	'hspace',
	'color',
	'textcolor',
	'colorbox',
	'definecolor',
	'pagestyle',
	'thispagestyle',
	'pagenumbering',
	'lstinputlisting',
	'inputminted',
	'mintinline',
	'verb',
	'tikz',
	'usetikzlibrary',
	'geometry',
	'hypersetup',
	'selectlanguage',
	'foreignlanguage',
	'fontsize',
	'linespread',
	'input',
	'subfile',
	'bibitem'
]);

/** Commands whose argument is only partly a name: skip just the first. */
const FIRST_ARG_ONLY = new Set(['href', 'textcolor', 'colorbox', 'foreignlanguage']);

/** Environments whose body is code or math. */
const SKIP_ENVS = new Set([
	'equation',
	'equation*',
	'align',
	'align*',
	'alignat',
	'alignat*',
	'gather',
	'gather*',
	'multline',
	'multline*',
	'flalign',
	'flalign*',
	'eqnarray',
	'eqnarray*',
	'math',
	'displaymath',
	'split',
	'verbatim',
	'verbatim*',
	'Verbatim',
	'lstlisting',
	'minted',
	'comment',
	'tikzpicture',
	'tikzcd',
	'pgfpicture',
	'filecontents',
	'filecontents*'
]);

/** Environments that take a column specification or similar after \begin. */
const SPEC_ENVS = new Set(['tabular', 'tabular*', 'tabularx', 'array', 'longtable', 'tabu']);

const LETTER = /\p{L}/u;
const WORD_CHAR = /[\p{L}\p{M}]/u;

/** Index after a balanced `open…close` group starting at `i` (at `open`). */
function skipGroup(text: string, i: number, open: string, close: string): number {
	let depth = 0;
	for (let j = i; j < text.length; j++) {
		const c = text[j];
		if (c === '\\') {
			j++;
			continue;
		}
		if (c === open) depth++;
		else if (c === close) {
			depth--;
			if (depth === 0) return j + 1;
		}
		// Do not run away across a paragraph when braces are unbalanced.
		if (c === '\n' && text[j + 1] === '\n' && open === '[') return j;
	}
	return text.length;
}

function skipSpaces(text: string, i: number): number {
	while (i < text.length && (text[i] === ' ' || text[i] === '\t')) i++;
	return i;
}

/** Skips `*`, optional `[…]` groups and up to `count` `{…}` groups. */
function skipArgs(text: string, i: number, count: number): number {
	if (text[i] === '*') i++;
	for (;;) {
		const j = skipSpaces(text, i);
		if (text[j] === '[') i = skipGroup(text, j, '[', ']');
		else break;
	}
	for (let n = 0; n < count; n++) {
		const j = skipSpaces(text, i);
		if (text[j] !== '{') break;
		i = skipGroup(text, j, '{', '}');
		const k = skipSpaces(text, i);
		if (text[k] === '[') i = skipGroup(text, k, '[', ']');
	}
	return i;
}

/** The environment name in `{name}` at `i`, if any. */
function envName(text: string, i: number): string | null {
	const j = skipSpaces(text, i);
	if (text[j] !== '{') return null;
	const end = text.indexOf('}', j);
	return end < 0 ? null : text.slice(j + 1, end).trim();
}

/** Words to check in `text`, with offsets relative to `offset`. */
export function extractWords(text: string, offset = 0): Word[] {
	const words: Word[] = [];
	let i = 0;
	const n = text.length;
	while (i < n) {
		const c = text[i] as string;
		if (c === '%') {
			const end = text.indexOf('\n', i);
			i = end < 0 ? n : end + 1;
		} else if (c === '\\') {
			const next = text[i + 1] ?? '';
			if (next === '(' || next === '[') {
				const close = next === '(' ? '\\)' : '\\]';
				const end = text.indexOf(close, i + 2);
				i = end < 0 ? n : end + 2;
				continue;
			}
			if (!/[A-Za-z@]/.test(next)) {
				i += 2;
				continue;
			}
			let j = i + 1;
			while (j < n && /[A-Za-z@]/.test(text[j] as string)) j++;
			const name = text.slice(i + 1, j);
			if (name === 'verb' || name === 'lstinline') {
				// \verb|…| and \lstinline{…} or with any delimiter.
				let k = j;
				if (text[k] === '*') k++;
				const delim = text[k];
				if (delim === '{') i = skipGroup(text, k, '{', '}');
				else if (delim) {
					const end = text.indexOf(delim, k + 1);
					i = end < 0 ? n : end + 1;
				} else i = k;
				continue;
			}
			if (name === 'begin') {
				const env = envName(text, j);
				i = skipArgs(text, j, 1);
				if (env && SKIP_ENVS.has(env)) {
					const end = text.indexOf(`\\end{${env}}`, i);
					i = end < 0 ? n : end + `\\end{${env}}`.length;
				} else if (env && SPEC_ENVS.has(env)) {
					i = skipArgs(text, i, env === 'tabular*' || env === 'tabularx' ? 2 : 1);
				}
				continue;
			}
			if (NAME_ARGS.has(name)) {
				i = skipArgs(text, j, FIRST_ARG_ONLY.has(name) ? 1 : name.startsWith('new') ? 3 : 1);
				continue;
			}
			i = j;
		} else if (c === '$') {
			const double = text[i + 1] === '$';
			const close = double ? '$$' : '$';
			let j = i + close.length;
			for (;;) {
				const end = text.indexOf(close, j);
				if (end < 0) {
					j = n;
					break;
				}
				if (text[end - 1] === '\\') {
					j = end + 1;
					continue;
				}
				j = end + close.length;
				break;
			}
			i = j;
		} else if (LETTER.test(c)) {
			let j = i + 1;
			while (j < n) {
				const d = text[j] as string;
				if (WORD_CHAR.test(d)) j++;
				else if ((d === "'" || d === '’') && LETTER.test(text[j + 1] ?? '')) j += 2;
				else break;
			}
			const word = text.slice(i, j);
			// Glued to a digit or underscore: an identifier, not prose.
			const glued = /[\d_]/.test(text[j] ?? '') || /[\d_]/.test(text[i - 1] ?? '');
			const acronym = word.length > 1 && word === word.toUpperCase();
			if (word.length > 1 && !glued && !acronym) {
				words.push({ from: offset + i, to: offset + j, text: word });
			}
			i = j;
		} else {
			i++;
		}
	}
	return words;
}
