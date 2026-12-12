import {
	EditorSelection,
	EditorState,
	type Extension,
	StateEffect,
	StateField,
	type Transaction
} from '@codemirror/state';
import {
	Decoration,
	type DecorationSet,
	EditorView,
	ViewPlugin,
	WidgetType
} from '@codemirror/view';
import { ySyncAnnotation } from 'y-codemirror.next';

import type { PlacedSuggestion, SuggestionStore } from './suggestions';

/**
 * Suggestions in the editor: proposed deletions struck through, proposed
 * text shown inline, and, in suggest mode, the user's own typing turned
 * into suggestions instead of edits.
 */

const refresh = StateEffect.define<PlacedSuggestion[]>();

class InsertWidget extends WidgetType {
	constructor(
		readonly text: string,
		readonly id: string,
		readonly author: string,
		readonly ai: boolean
	) {
		super();
	}

	override eq(other: InsertWidget) {
		return other.text === this.text && other.id === this.id;
	}

	override toDOM() {
		const span = document.createElement('span');
		span.className = this.ai ? 'cm-suggestion-insert cm-suggestion-ai' : 'cm-suggestion-insert';
		span.textContent = this.text;
		span.title = `${this.author} suggests adding this`;
		span.dataset.suggestion = this.id;
		return span;
	}

	override ignoreEvent() {
		return false;
	}
}

function decorations(list: PlacedSuggestion[], length: number): DecorationSet {
	const ranges = [];
	for (const s of list) {
		const from = Math.min(s.from, length);
		const to = Math.min(s.to, length);
		const ai = s.origin === 'ai';
		if (to > from) {
			ranges.push(
				Decoration.mark({
					class: ai ? 'cm-suggestion-delete cm-suggestion-ai' : 'cm-suggestion-delete',
					attributes: {
						title: `${s.author_name} suggests ${s.insert ? 'replacing' : 'deleting'} this`,
						'data-suggestion': s.id
					}
				}).range(from, to)
			);
		}
		if (s.insert) {
			ranges.push(
				Decoration.widget({
					widget: new InsertWidget(s.insert, s.id, s.author_name, ai),
					// Before the cursor at the anchor, so typing appears to extend it.
					side: -1
				}).range(to)
			);
		}
	}
	return Decoration.set(ranges, true);
}

const theme = EditorView.baseTheme({
	'.cm-suggestion-delete': {
		textDecoration: 'line-through',
		textDecorationColor: '#dc2626',
		backgroundColor: 'rgba(220, 38, 38, 0.12)'
	},
	'.cm-suggestion-insert': {
		color: '#15803d',
		backgroundColor: 'rgba(22, 163, 74, 0.14)',
		textDecoration: 'underline',
		textDecorationColor: '#16a34a',
		whiteSpace: 'pre-wrap'
	},
	'.cm-suggestion-ai': { outline: '1px dashed rgba(124, 58, 237, 0.6)' },
	'&dark .cm-suggestion-insert': { color: '#4ade80' }
});

/** Turns one change into a suggestion; returns where the cursor goes. */
function suggestChange(
	store: SuggestionStore,
	fileId: string,
	change: { from: number; to: number; insert: string },
	direction: 'backward' | 'forward' | null
): number {
	const mine = store
		.forFile(fileId)
		.filter((s) => s.author_id === store.me.id && s.origin !== 'ai');
	const { from, to, insert } = change;

	if (from === to) {
		if (!insert) return from;
		// Typing on at the end of one's own suggestion extends it.
		const open = mine.find((s) => s.to === from);
		if (open) {
			open.insert += insert;
			store.save(open);
		} else {
			store.create(fileId, from, from, insert);
		}
		return from;
	}

	if (insert) {
		store.create(fileId, from, to, insert);
		return to;
	}

	// A deletion.
	if (direction === 'backward' && to - from <= 2) {
		// Backspace right after one's own proposed text trims that text first.
		const open = mine.find((s) => s.to === to && s.insert.length > 0);
		if (open) {
			const chars = Array.from(open.insert);
			chars.pop();
			open.insert = chars.join('');
			if (!open.insert && open.from === open.to) store.remove(open.id);
			else store.save(open);
			return to;
		}
	}
	const before = mine.find((s) => !s.insert && s.from === to);
	if (before) {
		store.setRange(before, from, before.to);
		store.save(before);
		return from;
	}
	const after = mine.find((s) => !s.insert && s.to === from);
	if (after) {
		store.setRange(after, after.from, to);
		store.save(after);
		return to;
	}
	store.create(fileId, from, to, '');
	return direction === 'forward' ? to : from;
}

export interface SuggestOptions {
	/** True while typing should become suggestions. */
	suggesting: () => boolean;
}

/** Shows a file's suggestions and, in suggest mode, records typing as suggestions. */
export function suggestionExtension(
	store: SuggestionStore,
	fileId: string,
	options: SuggestOptions
): Extension {
	const field = StateField.define<DecorationSet>({
		create: (state) => decorations(store.forFile(fileId), state.doc.length),
		update(value, tr) {
			for (const effect of tr.effects) {
				if (effect.is(refresh)) return decorations(effect.value, tr.state.doc.length);
			}
			return tr.docChanged ? value.map(tr.changes) : value;
		},
		provide: (f) => EditorView.decorations.from(f)
	});

	const sync = ViewPlugin.define((view) => {
		const off = store.onChange(() => {
			view.dispatch({ effects: refresh.of(store.forFile(fileId)) });
		});
		return { destroy: off };
	});

	const filter = EditorState.transactionFilter.of((tr: Transaction) => {
		if (!tr.docChanged || !options.suggesting()) return tr;
		// Remote edits and undo arrive through Yjs: let them through.
		if (tr.annotation(ySyncAnnotation) !== undefined) return tr;
		const changes: { from: number; to: number; insert: string }[] = [];
		tr.changes.iterChanges((fromA, toA, _fromB, _toB, inserted) => {
			changes.push({ from: fromA, to: toA, insert: inserted.toString() });
		});
		const direction = tr.isUserEvent('delete.backward')
			? 'backward'
			: tr.isUserEvent('delete.forward')
				? 'forward'
				: null;
		let cursor = tr.startState.selection.main.head;
		// Later changes first, so earlier positions stay valid.
		for (const change of changes.reverse()) {
			cursor = suggestChange(store, fileId, change, direction);
		}
		return { selection: EditorSelection.cursor(cursor), scrollIntoView: true };
	});

	return [field, sync, filter, theme];
}
