import {
	foldInside,
	foldNodeProp,
	foldService,
	indentNodeProp,
	LanguageSupport,
	LRLanguage,
	syntaxTree
} from '@codemirror/language';
import type { EditorState } from '@codemirror/state';
import type { SyntaxNode, Tree } from '@lezer/common';
import { styleTags, tags as t } from '@lezer/highlight';

import { parser } from './parser';

/** The LaTeX language: parser plus highlighting, folding and indentation. */
export const latexLanguage = LRLanguage.define({
	name: 'latex',
	parser: parser.configure({
		props: [
			styleTags({
				CommandName: t.function(t.variableName),
				'BeginCommand EndCommand': t.keyword,
				EnvName: t.className,
				Comment: t.lineComment,
				'InlineMath/Text DisplayMath/Text ParenMath/Text BracketMath/Text MathGroup/Text':
					t.special(t.string),
				'"$" "$$" "\\\\(" "\\\\)" "\\\\[" "\\\\]"': t.processingInstruction,
				'"{" "}"': t.brace,
				Punctuation: t.squareBracket
			}),
			foldNodeProp.add({ Group: foldInside, MathGroup: foldInside, DisplayMath: foldInside }),
			indentNodeProp.add({
				Group: (cx) => cx.baseIndent + cx.unit
			})
		]
	}),
	languageData: {
		commentTokens: { line: '%' },
		closeBrackets: { brackets: ['{', '[', '(', '$'] },
		wordChars: '\\@'
	}
});

/** Text of the first `{…}` argument after a command node, if any. */
export function argumentText(state: EditorState, command: SyntaxNode): string | null {
	const group = argumentGroup(state, command);
	return group ? state.doc.sliceString(group.from + 1, group.to - 1) : null;
}

/** The first `{…}` group after a command, skipping `*` and `[…]`. */
export function argumentGroup(state: EditorState, command: SyntaxNode): SyntaxNode | null {
	let next = command.nextSibling;
	let inOptional = false;
	while (next) {
		if (next.name === 'Group' && !inOptional) return next;
		if (next.name === 'Punctuation') {
			// The square bracket nodes are single characters.
			inOptional = !inOptional;
		} else if (next.name === 'Comment' || inOptional) {
			// Skip optional arguments and comments between arguments.
		} else if (next.name === 'Text') {
			// A star (`\section*`) or spaces may sit before the argument.
			const text = state.doc.sliceString(next.from, next.to);
			if (!/^\*?\s*$/.test(text)) return null;
		} else {
			return null;
		}
		next = next.nextSibling;
	}
	return null;
}

/** The environment name of a Begin or End node. */
export function environmentName(state: EditorState, node: SyntaxNode): string | null {
	const name = node.getChild('EnvGroup')?.getChild('EnvName');
	return name ? state.doc.sliceString(name.from, name.to).trim() : null;
}

/** The End node that closes `begin`, by name and nesting. */
export function matchingEnd(state: EditorState, begin: SyntaxNode, tree?: Tree): SyntaxNode | null {
	const name = environmentName(state, begin);
	if (!name) return null;
	let depth = 0;
	let found: SyntaxNode | null = null;
	(tree ?? syntaxTree(state)).iterate({
		from: begin.to,
		enter: (ref) => {
			if (found) return false;
			if (ref.name !== 'Begin' && ref.name !== 'End') return;
			// Nodes that end where `begin` ends include `begin` itself.
			if (ref.from < begin.to) return false;
			if (environmentName(state, ref.node) !== name) return false;
			if (ref.name === 'Begin') depth++;
			else if (depth === 0) found = ref.node;
			else depth--;
			return false;
		}
	});
	return found;
}

/** Folds `\begin{x} … \end{x}` from the end of the begin line. */
const environmentFolding = foldService.of((state, lineStart, lineEnd) => {
	const tree = syntaxTree(state);
	let result: { from: number; to: number } | null = null;
	tree.iterate({
		from: lineStart,
		to: lineEnd,
		enter: (ref) => {
			if (result) return false;
			if (ref.name !== 'Begin') return;
			const end = matchingEnd(state, ref.node, tree);
			if (end && state.doc.lineAt(end.from).number > state.doc.lineAt(ref.from).number) {
				result = { from: lineEnd, to: state.doc.lineAt(end.from).from - 1 };
			}
			return false;
		}
	});
	return result;
});

/** Sectioning commands, outermost first. */
export const SECTION_LEVELS: Record<string, number> = {
	'\\part': 0,
	'\\chapter': 1,
	'\\section': 2,
	'\\subsection': 3,
	'\\subsubsection': 4,
	'\\paragraph': 5,
	'\\subparagraph': 6
};

/** Folds a section up to the next section of the same or a higher level. */
const sectionFolding = foldService.of((state, lineStart, lineEnd) => {
	const line = state.doc.sliceString(lineStart, lineEnd);
	const match = /^\s*(\\[a-z]+)\*?[[{]/.exec(line);
	const level = match?.[1] !== undefined ? SECTION_LEVELS[match[1]] : undefined;
	if (level === undefined) return null;
	const doc = state.doc;
	const first = doc.lineAt(lineStart).number;
	for (let n = first + 1; n <= doc.lines; n++) {
		const text = doc.line(n).text;
		const next = /^\s*(\\[a-z]+)\*?[[{]/.exec(text);
		const nextLevel = next?.[1] !== undefined ? SECTION_LEVELS[next[1]] : undefined;
		if (
			(nextLevel !== undefined && nextLevel <= level) ||
			/^\s*\\end\{document\}/.test(text) ||
			/^\s*\\(bibliography|printbibliography)\b/.test(text)
		) {
			return n - 1 > first ? { from: lineEnd, to: doc.line(n - 1).to } : null;
		}
	}
	return doc.lines > first ? { from: lineEnd, to: doc.length } : null;
});

/** LaTeX support for an editor: language, folding of environments and sections. */
export function latex(): LanguageSupport {
	return new LanguageSupport(latexLanguage, [environmentFolding, sectionFolding]);
}
