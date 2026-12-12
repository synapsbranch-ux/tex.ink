import { describe, expect, it } from 'vitest';
import * as Y from 'yjs';

import type { CollabProvider, ServerEvent } from './provider';
import { SuggestionStore } from './suggestions';

// jsdom has no layout; CodeMirror measures ranges when it scrolls the cursor into view.
const rect = {
	x: 0,
	y: 0,
	top: 0,
	left: 0,
	right: 0,
	bottom: 0,
	width: 0,
	height: 0,
	toJSON: () => ({})
};
Range.prototype.getClientRects = () =>
	Object.assign([], { item: () => null }) as unknown as DOMRectList;
Range.prototype.getBoundingClientRect = () => rect as DOMRect;

/** Just what the store uses of a provider. */
function fakeProvider(text: string) {
	const doc = new Y.Doc();
	doc.getText('doc:f1').insert(0, text);
	const sent: ServerEvent[] = [];
	const listeners = new Set<(e: ServerEvent) => void>();
	const provider = {
		doc,
		text: (id: string) => doc.getText(`doc:${id}`),
		sendEvent: (e: ServerEvent) => sent.push(e),
		onEvent: (l: (e: ServerEvent) => void) => {
			listeners.add(l);
			return () => listeners.delete(l);
		}
	};
	const emit = (e: ServerEvent) => listeners.forEach((l) => l(e));
	return { provider: provider as unknown as CollabProvider, doc, sent, emit };
}

const me = { id: 'u1', name: 'Ada' };

describe('SuggestionStore', () => {
	it('places suggestions as the text moves and accepts them', () => {
		const { provider, doc } = fakeProvider('The answer is 41.');
		const store = new SuggestionStore(provider, { me, canEdit: () => true });
		const s = store.create('f1', 14, 16, '42');
		doc.getText('doc:f1').insert(0, 'Really: ');
		const placed = store.get(s.id);
		expect(placed).toMatchObject({ from: 22, to: 24, original: '41', author_name: 'Ada' });
		expect(store.accept(s.id)).toBe(true);
		expect(doc.getText('doc:f1').toString()).toBe('Really: The answer is 42.');
		expect(store.all()).toEqual([]);
	});

	it('accepts several at once and rejects without touching the text', () => {
		const { provider, doc } = fakeProvider('a b c');
		const store = new SuggestionStore(provider, { me, canEdit: () => true });
		const one = store.create('f1', 0, 1, 'A');
		const two = store.create('f1', 4, 5, 'C');
		const ins = store.create('f1', 2, 2, 'x');
		store.rejectAll([ins.id]);
		expect(store.acceptAll([one.id, two.id])).toBe(2);
		expect(doc.getText('doc:f1').toString()).toBe('A b C');
	});

	it('an insertion point stays put when text is typed right after it', () => {
		const { provider, doc } = fakeProvider('ab');
		const store = new SuggestionStore(provider, { me, canEdit: () => true });
		const s = store.create('f1', 1, 1, 'X');
		doc.getText('doc:f1').insert(1, '-');
		expect(store.get(s.id)).toMatchObject({ from: 1, to: 1 });
	});

	it('reviewers send events and see their change until the server stores it', () => {
		const { provider, doc, sent, emit } = fakeProvider('hello');
		const store = new SuggestionStore(provider, { me, canEdit: () => false });
		const s = store.create('f1', 0, 5, 'hi');
		expect(sent).toEqual([{ type: 'suggest', suggestion: expect.objectContaining({ id: s.id }) }]);
		expect(doc.getMap('suggestions').size).toBe(0);
		expect(store.get(s.id)?.insert).toBe('hi');
		// The server writes it (here: directly) and the local copy is dropped.
		doc.getMap<string>('suggestions').set(s.id, JSON.stringify(s));
		expect(store.get(s.id)?.insert).toBe('hi');
		// Reviewers cannot accept.
		expect(store.accept(s.id)).toBe(false);
		store.remove(s.id);
		expect(sent.at(-1)).toEqual({ type: 'unsuggest', id: s.id });
		expect(store.get(s.id)).toBeNull();
		// A refusal drops local changes.
		const t = store.create('f1', 0, 1, 'H');
		emit({ type: 'error', code: 'bad_suggestion' });
		expect(store.get(t.id)).toBeNull();
	});
});

describe('suggest mode in the editor', () => {
	async function setup(text: string) {
		const { EditorState } = await import('@codemirror/state');
		const { EditorView } = await import('@codemirror/view');
		const { suggestionExtension } = await import('./suggest-view');
		const { provider, doc } = fakeProvider(text);
		const store = new SuggestionStore(provider, { me, canEdit: () => true });
		const view = new EditorView({
			state: EditorState.create({
				doc: text,
				extensions: suggestionExtension(store, 'f1', { suggesting: () => true })
			})
		});
		const type = (insert: string) =>
			view.dispatch(
				view.state.update({
					changes: { from: view.state.selection.main.head, insert },
					userEvent: 'input.type'
				})
			);
		const backspace = () => {
			const head = view.state.selection.main.head;
			view.dispatch(
				view.state.update({ changes: { from: head - 1, to: head }, userEvent: 'delete.backward' })
			);
		};
		return { view, store, doc, type, backspace };
	}

	it('typing becomes one growing suggestion; the text is unchanged', async () => {
		const { view, store, doc, type, backspace } = await setup('Hello world');
		view.dispatch({ selection: { anchor: 5 } });
		type(',');
		type(' dear');
		backspace();
		expect(view.state.doc.toString()).toBe('Hello world');
		expect(doc.getText('doc:f1').toString()).toBe('Hello world');
		const all = store.all();
		expect(all).toHaveLength(1);
		expect(all[0]).toMatchObject({ from: 5, to: 5, insert: ', dea' });
	});

	it('backspaces over text grow one deletion', async () => {
		const { view, store, backspace } = await setup('Hello world');
		view.dispatch({ selection: { anchor: 11 } });
		backspace();
		backspace();
		backspace();
		expect(view.state.selection.main.head).toBe(8);
		expect(store.all()).toEqual([expect.objectContaining({ from: 8, to: 11, insert: '' })]);
		store.acceptAll(store.all().map((s) => s.id));
		expect(store.all()).toEqual([]);
	});

	it('typing over a selection proposes a replacement', async () => {
		const { view, store } = await setup('Hello world');
		view.dispatch(
			view.state.update({
				changes: { from: 6, to: 11, insert: 'there' },
				userEvent: 'input.type'
			})
		);
		expect(store.all()).toEqual([
			expect.objectContaining({ from: 6, to: 11, insert: 'there', original: 'world' })
		]);
	});
});
