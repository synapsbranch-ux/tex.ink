import * as Y from 'yjs';

import type { CollabProvider } from './provider';

/**
 * Suggestions (tracked changes), stored in the project document's shared
 * map `suggestions` as JSON strings keyed by id. A suggestion replaces the
 * range `start..end` of one file with `insert`; the text is untouched until
 * an editor accepts. See `docs/collab-protocol.md`.
 */
export interface Suggestion {
	id: string;
	file: string;
	/** Relative position of the range start (base64 of the Yjs v1 encoding). */
	start: string;
	end: string;
	insert: string;
	author_id: string;
	author_name: string;
	/** Milliseconds since the epoch. */
	created_at: number;
	/** `ai` when the AI agent made it for `author_id`. */
	origin?: string;
}

/** A suggestion with its range resolved in the current text. */
export interface PlacedSuggestion extends Suggestion {
	from: number;
	to: number;
	/** The text the suggestion would replace. */
	original: string;
}

export const SUGGESTIONS_MAP = 'suggestions';

function sameChange(local: Suggestion, stored: string | undefined): boolean {
	if (stored === undefined) return false;
	try {
		const s = JSON.parse(stored) as Suggestion;
		return s.start === local.start && s.end === local.end && s.insert === local.insert;
	} catch {
		return false;
	}
}

const toBase64 = (bytes: Uint8Array) => btoa(String.fromCharCode(...bytes));
const fromBase64 = (text: string) => Uint8Array.from(atob(text), (c) => c.charCodeAt(0));

export interface SuggestionsOptions {
	/** The signed-in user. */
	me: { id: string; name: string };
	/** True when this member may write the document (editors and owners). */
	canEdit: () => boolean;
}

/**
 * Reads and changes a project's suggestions. Editors write the shared map
 * directly; reviewers send `suggest`/`unsuggest` events and the server
 * writes for them. Until the server's copy arrives, a reviewer's changes are
 * kept locally so typing stays smooth.
 */
export class SuggestionStore {
	readonly map: Y.Map<string>;
	private pending = new Map<string, Suggestion | null>();
	private listeners = new Set<() => void>();
	private notifyQueued = false;

	constructor(
		private readonly provider: CollabProvider,
		private readonly options: SuggestionsOptions
	) {
		this.map = provider.doc.getMap<string>(SUGGESTIONS_MAP);
		this.map.observe((event) => {
			for (const key of event.keysChanged) {
				if (!this.pending.has(key)) continue;
				const local = this.pending.get(key);
				const stored = this.map.get(key);
				// The server's copy caught up with our latest change.
				if (
					local === null || local === undefined ? stored === undefined : sameChange(local, stored)
				) {
					this.pending.delete(key);
				}
			}
			this.notify();
		});
		// Positions move as text changes.
		provider.doc.on('update', () => this.notify());
		provider.onEvent((event) => {
			// A refused reviewer change: drop the local copy.
			if (event.type === 'error' && event.code === 'bad_suggestion') {
				this.pending.clear();
				this.notify();
			}
		});
	}

	get me() {
		return this.options.me;
	}

	/** Called (batched) whenever suggestions or their positions may have changed. */
	onChange(listener: () => void): () => void {
		this.listeners.add(listener);
		return () => this.listeners.delete(listener);
	}

	private notify() {
		if (this.notifyQueued) return;
		this.notifyQueued = true;
		queueMicrotask(() => {
			this.notifyQueued = false;
			for (const listener of this.listeners) listener();
		});
	}

	private raw(): Suggestion[] {
		const all = new Map<string, Suggestion>();
		for (const [id, json] of this.map.entries()) {
			try {
				all.set(id, JSON.parse(json) as Suggestion);
			} catch {
				// Not ours to read.
			}
		}
		for (const [id, local] of this.pending) {
			if (local) all.set(id, local);
			else all.delete(id);
		}
		return [...all.values()];
	}

	/** Every suggestion whose range still resolves, by file then position. */
	all(): PlacedSuggestion[] {
		const placed: PlacedSuggestion[] = [];
		for (const s of this.raw()) {
			const p = this.place(s);
			if (p) placed.push(p);
		}
		return placed.sort((a, b) =>
			a.file === b.file ? a.from - b.from || a.created_at - b.created_at : a.file < b.file ? -1 : 1
		);
	}

	forFile(fileId: string): PlacedSuggestion[] {
		return this.all().filter((s) => s.file === fileId);
	}

	get(id: string): PlacedSuggestion | null {
		const s = this.raw().find((x) => x.id === id);
		return s ? this.place(s) : null;
	}

	private place(s: Suggestion): PlacedSuggestion | null {
		const doc = this.provider.doc;
		const text = this.provider.text(s.file);
		const at = (encoded: string) => {
			try {
				const rel = Y.decodeRelativePosition(fromBase64(encoded));
				const abs = Y.createAbsolutePositionFromRelativePosition(rel, doc);
				return abs && abs.type === text ? abs.index : null;
			} catch {
				return null;
			}
		};
		const from = at(s.start);
		const to = at(s.end);
		if (from == null || to == null || to < from) return null;
		return { ...s, from, to, original: text.toString().slice(from, to) };
	}

	/** A new suggestion replacing `from..to` of a file with `insert`. */
	create(fileId: string, from: number, to: number, insert: string, origin?: string): Suggestion {
		const s: Suggestion = {
			id: crypto.randomUUID(),
			file: fileId,
			start: '',
			end: '',
			insert,
			author_id: this.options.me.id,
			author_name: this.options.me.name,
			created_at: Date.now(),
			...(origin ? { origin } : {})
		};
		this.setRange(s, from, to);
		this.save(s);
		return s;
	}

	/** Moves a suggestion's range (positions in the current text). */
	setRange(s: Suggestion, from: number, to: number) {
		const text = this.provider.text(s.file);
		// An insertion point sticks to the character before it, so text typed
		// right after does not slip inside; a range sticks to its own text.
		const startAssoc = from === to ? -1 : 0;
		s.start = toBase64(
			Y.encodeRelativePosition(Y.createRelativePositionFromTypeIndex(text, from, startAssoc))
		);
		s.end = toBase64(Y.encodeRelativePosition(Y.createRelativePositionFromTypeIndex(text, to, -1)));
	}

	/** Stores a new or changed suggestion of one's own. */
	save(s: Suggestion) {
		const clean: Suggestion = {
			id: s.id,
			file: s.file,
			start: s.start,
			end: s.end,
			insert: s.insert,
			author_id: s.author_id,
			author_name: s.author_name,
			created_at: s.created_at,
			...(s.origin ? { origin: s.origin } : {})
		};
		if (this.options.canEdit()) {
			this.map.set(clean.id, JSON.stringify(clean));
		} else {
			this.pending.set(clean.id, clean);
			this.provider.sendEvent({ type: 'suggest', suggestion: clean });
			this.notify();
		}
	}

	/** Withdraws one's own suggestion (or, for editors, any). */
	remove(id: string) {
		if (this.options.canEdit()) {
			this.map.delete(id);
		} else {
			this.pending.set(id, null);
			this.provider.sendEvent({ type: 'unsuggest', id });
			this.notify();
		}
	}

	/** Applies a suggestion to the text and removes it. Editors only. */
	accept(id: string): boolean {
		return this.acceptAll([id]) > 0;
	}

	/** Applies several suggestions in one change, last in the text first. */
	acceptAll(ids: string[]): number {
		if (!this.options.canEdit()) return 0;
		const chosen = ids
			.map((id) => this.get(id))
			.filter((s): s is PlacedSuggestion => !!s)
			.sort((a, b) => (a.file === b.file ? b.from - a.from : a.file < b.file ? -1 : 1));
		this.provider.doc.transact(() => {
			for (const s of chosen) {
				// Resolve again: an earlier accept in this loop may have moved it.
				const now = this.get(s.id);
				if (!now) continue;
				const text = this.provider.text(now.file);
				if (now.to > now.from) text.delete(now.from, now.to - now.from);
				if (now.insert) text.insert(now.from, now.insert);
				this.map.delete(now.id);
			}
		});
		return chosen.length;
	}

	/** Drops suggestions without changing the text. Editors only. */
	rejectAll(ids: string[]): number {
		if (!this.options.canEdit()) return 0;
		this.provider.doc.transact(() => {
			for (const id of ids) this.map.delete(id);
		});
		return ids.length;
	}
}
