import { syntaxTree } from '@codemirror/language';
import type { EditorState } from '@codemirror/state';

import { argumentText, SECTION_LEVELS } from './lang';

export interface OutlineEntry {
	/** 0 for \part, 1 for \chapter, 2 for \section and so on. */
	level: number;
	title: string;
	/** Position of the command in the document. */
	from: number;
	/** Line number, from 1. */
	line: number;
	/** `\section*`: not numbered. */
	starred: boolean;
}

/** The document's sectioning commands, in order. */
export function outline(state: EditorState): OutlineEntry[] {
	const entries: OutlineEntry[] = [];
	syntaxTree(state).iterate({
		enter: (ref) => {
			if (ref.name === 'Comment') return false;
			if (ref.name !== 'CommandName') return;
			const name = state.doc.sliceString(ref.from, ref.to);
			const level = SECTION_LEVELS[name];
			if (level === undefined) return;
			const command = ref.node.parent;
			if (!command) return;
			const after = state.doc.sliceString(command.to, command.to + 1);
			const title = argumentText(state, command);
			if (title === null) return;
			entries.push({
				level,
				title: cleanTitle(title),
				from: ref.from,
				line: state.doc.lineAt(ref.from).number,
				starred: after === '*'
			});
		}
	});
	return entries;
}

/** Drops LaTeX markup from a title for display. */
export function cleanTitle(title: string): string {
	return title
		.replace(/\\(textbf|textit|emph|texttt|textsc|underline)\{([^{}]*)\}/g, '$2')
		.replace(/\\label\{[^{}]*\}/g, '')
		.replace(/~/g, ' ')
		.replace(/\\([&%$#_{}])/g, '$1')
		.replace(/\s+/g, ' ')
		.trim();
}
