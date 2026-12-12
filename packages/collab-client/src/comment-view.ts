import { type Extension, StateEffect, StateField } from '@codemirror/state';
import { Decoration, type DecorationSet, EditorView, ViewPlugin } from '@codemirror/view';
import * as Y from 'yjs';

import type { CollabProvider } from './provider';

/**
 * Comment anchors and highlights. A comment thread is anchored to a range
 * of one file by two Yjs relative positions (base64 of the v1 encoding), so
 * the range follows the text as people edit; the server stores them as is.
 */

const toBase64 = (bytes: Uint8Array) => btoa(String.fromCharCode(...bytes));
const fromBase64 = (text: string) => Uint8Array.from(atob(text), (c) => c.charCodeAt(0));

export interface Anchor {
	start: string;
	end: string;
}

/** Anchors `from..to` of a file: the start sticks to the first character, the end to the last. */
export function anchorRange(
	provider: CollabProvider,
	fileId: string,
	from: number,
	to: number
): Anchor {
	const text = provider.text(fileId);
	const enc = (index: number, assoc: number) =>
		toBase64(Y.encodeRelativePosition(Y.createRelativePositionFromTypeIndex(text, index, assoc)));
	return { start: enc(from, 0), end: enc(to, -1) };
}

/** Where an anchor is in the current text, or null when it cannot be placed. */
export function placeAnchor(
	provider: CollabProvider,
	fileId: string,
	anchor: Anchor
): { from: number; to: number } | null {
	const text = provider.text(fileId);
	const at = (encoded: string) => {
		try {
			const rel = Y.decodeRelativePosition(fromBase64(encoded));
			const abs = Y.createAbsolutePositionFromRelativePosition(rel, provider.doc);
			return abs && abs.type === text ? abs.index : null;
		} catch {
			return null;
		}
	};
	const from = at(anchor.start);
	const to = at(anchor.end);
	if (from == null || to == null || to < from) return null;
	return { from, to };
}

export interface CommentMark {
	id: string;
	from: number;
	to: number;
}

export interface CommentSource {
	/** The ranges to highlight in a file. */
	marks(fileId: string): CommentMark[];
	/** The thread shown as selected, if any. */
	active(): string | null;
	/** Calls back when marks or the selected thread change; returns an unsubscribe. */
	onChange(listener: () => void): () => void;
	/** A highlight was clicked. */
	select(id: string): void;
}

const refresh = StateEffect.define<DecorationSet>();

function build(source: CommentSource, fileId: string, length: number): DecorationSet {
	const active = source.active();
	const ranges = source
		.marks(fileId)
		.map((m) => ({ ...m, from: Math.min(m.from, length), to: Math.min(m.to, length) }))
		.filter((m) => m.to > m.from)
		.map((m) =>
			Decoration.mark({
				class: m.id === active ? 'cm-comment cm-comment-active' : 'cm-comment',
				attributes: { 'data-comment': m.id }
			}).range(m.from, m.to)
		);
	return Decoration.set(ranges, true);
}

/** Highlights a file's commented ranges; clicking one selects its thread. */
export function commentExtension(source: CommentSource, fileId: string): Extension {
	const field = StateField.define<DecorationSet>({
		create: (state) => build(source, fileId, state.doc.length),
		update(value, tr) {
			for (const e of tr.effects) if (e.is(refresh)) return e.value;
			return tr.docChanged ? value.map(tr.changes) : value;
		},
		provide: (f) => EditorView.decorations.from(f)
	});
	const sync = ViewPlugin.define((view) => {
		const off = source.onChange(() => {
			view.dispatch({ effects: refresh.of(build(source, fileId, view.state.doc.length)) });
		});
		return { destroy: off };
	});
	const click = EditorView.domEventHandlers({
		click(event) {
			const target = event.target as HTMLElement | null;
			const id = target?.closest<HTMLElement>('[data-comment]')?.dataset.comment;
			if (id) source.select(id);
			return false;
		}
	});
	const theme = EditorView.baseTheme({
		'.cm-comment': {
			backgroundColor: 'rgba(234, 179, 8, 0.22)',
			borderBottom: '2px solid rgba(202, 138, 4, 0.7)'
		},
		'.cm-comment-active': { backgroundColor: 'rgba(234, 179, 8, 0.45)' }
	});
	return [field, sync, click, theme];
}
