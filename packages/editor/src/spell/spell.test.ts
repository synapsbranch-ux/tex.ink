import { EditorState } from '@codemirror/state';
import { EditorView } from '@codemirror/view';
import { describe, expect, it } from 'vitest';

import { spellErrors, spellcheck, type SpellChecker } from './index';

const tick = (ms = 20) => new Promise((r) => setTimeout(r, ms));

function fake(words: string[]): SpellChecker & { checked: string[][]; added: string[] } {
	const good = new Set(words);
	const checker = {
		checked: [] as string[][],
		added: [] as string[],
		check: async (list: string[]) => {
			checker.checked.push(list);
			return list.filter((w) => !good.has(w.toLowerCase()));
		},
		suggest: async () => ['world'],
		add: async (w: string) => {
			checker.added.push(w);
		}
	};
	return checker;
}

describe('spellcheck', () => {
	it('underlines misspelled prose and remembers checked words', async () => {
		const checker = fake(['hello', 'see']);
		const view = new EditorView({
			state: EditorState.create({
				doc: 'Hello wrold, see \\ref{wrold}.',
				extensions: spellcheck(checker)
			})
		});
		await tick();
		expect(spellErrors(view)).toEqual([{ from: 6, to: 11 }]);
		view.dispatch({ changes: { from: view.state.doc.length, insert: ' Hello' } });
		await tick(450);
		// Known words are not asked again; the new error position is kept.
		expect(checker.checked).toHaveLength(1);
		expect(spellErrors(view)).toEqual([{ from: 6, to: 11 }]);
		view.dispatch({ changes: { from: 0, insert: 'Nwe ' } });
		await tick(450);
		expect(checker.checked.at(-1)).toEqual(['Nwe']);
		expect(spellErrors(view)).toEqual([
			{ from: 0, to: 3 },
			{ from: 10, to: 15 }
		]);
		view.destroy();
	});
});
