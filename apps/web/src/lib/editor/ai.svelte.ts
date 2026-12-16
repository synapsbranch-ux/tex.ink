import type { EditorView } from '@codemirror/view';
import { ApiError, type Schema } from '@texink/api-client';

import { message, session } from '#lib/session.svelte.ts';

import type { Workspace } from './workspace.svelte.ts';

export type QuickRequest = Schema<'QuickRequest'>;
export type QuickAction = QuickRequest['action'];
type AiStatus = Schema<'AiStatus'>;
type LogEntry = Schema<'Entry'>;

/** Where an edit goes once accepted. */
export interface AiTarget {
	fileId: string;
	/** Offsets when the action started; the text may have moved since. */
	from: number;
	to: number;
	/** The text being replaced (empty for an insert). */
	original: string;
	/** Text just before `from`, to find the place again. */
	anchor: string;
	/** Put the result on lines of its own. */
	block: boolean;
}

const EDITS: QuickAction[] = ['rephrase', 'shorten', 'translate', 'complete', 'table', 'fix_error'];
const CONTEXT = 6000;

/** What a quick action needs from the editor's selection. */
export function selectionRequest(
	view: EditorView,
	fileId: string
): { selection: string; before: string; after: string; target: AiTarget } {
	const { state } = view;
	const { from, to } = state.selection.main;
	const doc = state.doc;
	return {
		selection: doc.sliceString(from, to),
		before: doc.sliceString(Math.max(0, from - CONTEXT), from),
		after: doc.sliceString(to, Math.min(doc.length, to + CONTEXT)),
		target: {
			fileId,
			from,
			to,
			original: doc.sliceString(from, to),
			anchor: doc.sliceString(Math.max(0, from - 80), from),
			block: false
		}
	};
}

/** Credits for display: millicredits to credits with one decimal. */
export const credits = (millicredits: number) =>
	(Math.round(millicredits / 100) / 10).toLocaleString(undefined, { maximumFractionDigits: 1 });

/**
 * AI quick actions in one project: availability and credits, the running
 * action and its streamed answer, and applying an accepted edit to the live
 * document. Edits are never applied without the user accepting them.
 */
export class AiAssist {
	status = $state<AiStatus | null>(null);
	open = $state(false);
	title = $state('');
	action = $state<QuickAction | null>(null);
	text = $state('');
	running = $state(false);
	error = $state<string | null>(null);
	/** Set when the refusal is about credits, to offer an upgrade. */
	outOfCredits = $state(false);
	/** Millicredits the last answer cost. */
	spent = $state<number | null>(null);
	applied = $state(false);
	target = $state.raw<AiTarget | null>(null);

	/** An action waiting for one detail (question, language, description). */
	pending = $state<{
		title: string;
		label: string;
		placeholder: string;
		value: string;
		field: 'question' | 'language';
		request: QuickRequest;
		target: AiTarget | null;
	} | null>(null);

	private abort: AbortController | null = null;
	private last: { request: QuickRequest; title: string; target: AiTarget | null } | null = null;

	constructor(private readonly ws: Workspace) {}

	get available() {
		return this.status?.available ?? false;
	}

	/** The answer is an edit to accept or discard (not prose to read). */
	get edits() {
		return !!this.action && EDITS.includes(this.action);
	}

	async refresh() {
		try {
			const { data } = await session.api.GET('/api/v1/projects/{id}/ai', {
				params: { path: { id: this.ws.id } }
			});
			this.status = data ?? null;
		} catch {
			this.status = null;
		}
	}

	/** Starts an action and opens the result dialog. */
	run(request: QuickRequest, title: string, target: AiTarget | null) {
		this.stop();
		this.last = { request, title, target };
		this.open = true;
		this.title = title;
		this.action = request.action;
		this.target = target;
		this.text = '';
		this.error = null;
		this.outOfCredits = false;
		this.spent = null;
		this.applied = false;
		this.running = true;
		const abort = new AbortController();
		this.abort = abort;
		void session
			.stream(
				`/api/v1/projects/${this.ws.id}/ai/quick`,
				request,
				(event) => {
					if (abort.signal.aborted) return;
					const data = JSON.parse(event.data) as Record<string, unknown>;
					if (event.event === 'delta') {
						this.text += String(data.text ?? '');
					} else if (event.event === 'done') {
						this.text = String(data.text ?? this.text);
						this.spent = Number(data.millicredits ?? 0);
						if (this.status && data.credits) {
							this.status = {
								...this.status,
								credits: data.credits as AiStatus['credits']
							};
						}
					} else if (event.event === 'error') {
						this.error = String(data.message ?? 'the AI stopped');
					}
				},
				abort.signal
			)
			.catch((error: unknown) => {
				if (abort.signal.aborted) return;
				this.outOfCredits = error instanceof ApiError && error.code === 'insufficient_credits';
				this.error = message(error);
				if (error instanceof ApiError && error.status !== 0) void this.refresh();
			})
			.finally(() => {
				if (this.abort === abort) {
					this.running = false;
					this.abort = null;
				}
			});
	}

	/** Asks for a detail first, then runs. */
	ask(
		request: QuickRequest,
		title: string,
		target: AiTarget | null,
		field: 'question' | 'language',
		label: string,
		placeholder: string
	) {
		this.pending = { title, label, placeholder, value: '', field, request, target };
	}

	confirmPending() {
		const p = this.pending;
		if (!p || !p.value.trim()) return;
		this.pending = null;
		this.run({ ...p.request, [p.field]: p.value.trim() }, p.title, p.target);
	}

	retry() {
		if (this.last) this.run(this.last.request, this.last.title, this.last.target);
	}

	stop() {
		this.abort?.abort();
		this.abort = null;
		this.running = false;
	}

	close() {
		this.stop();
		this.open = false;
	}

	/**
	 * Puts the accepted answer into the live document: replaces the original
	 * text where it is now (it may have moved while the AI worked), or inserts
	 * after the anchor. As a suggestion, the text stays as it is until an
	 * editor accepts. Returns an error message when the place is gone.
	 */
	apply(asSuggestion = this.ws.suggesting): string | null {
		const target = this.target;
		const provider = this.ws.provider;
		if (!target || !provider || !this.text) return 'nothing to apply';
		const ytext = provider.text(target.fileId);
		const doc = ytext.toString();
		let from: number | null = null;
		if (target.original) {
			if (doc.slice(target.from, target.to) === target.original) {
				from = target.from;
			} else {
				from = nearest(doc, target.original, target.from);
			}
		} else if (doc.slice(target.from - target.anchor.length, target.from) === target.anchor) {
			from = target.from;
		} else if (target.anchor) {
			const at = nearest(doc, target.anchor, target.from - target.anchor.length);
			from = at == null ? null : at + target.anchor.length;
		} else {
			from = Math.min(target.from, doc.length);
		}
		if (from == null) return 'the text changed while the AI worked; select it again';
		const to = from + target.original.length;
		let insert = this.text;
		if (target.block) {
			if (from > 0 && doc[from - 1] !== '\n') insert = `\n${insert}`;
			if (to < doc.length && doc[to] !== '\n') insert = `${insert}\n`;
		} else if (!target.original && from > 0 && !/\s/.test(doc[from - 1] ?? '')) {
			insert = ` ${insert}`;
		}
		if (asSuggestion) {
			const store = this.ws.suggestions;
			if (!store || !this.ws.canSuggest) return 'you cannot suggest changes here';
			store.create(target.fileId, from, to, insert, 'ai');
		} else {
			if (!this.ws.canEdit) return 'you cannot edit this project';
			provider.doc.transact(() => {
				if (to > from) ytext.delete(from, to - from);
				ytext.insert(from, insert);
			});
		}
		this.applied = true;
		return null;
	}

	/** Explain or fix a compile error from the log. */
	runForError(entry: LogEntry, action: 'explain_error' | 'fix_error') {
		const error = {
			message: entry.message,
			file: entry.file ?? null,
			line: entry.line ?? null,
			context: entry.context ?? null
		};
		let selection = '';
		let before = '';
		let after = '';
		let target: AiTarget | null = null;
		const file = entry.file ? this.ws.entryAt(entry.file) : null;
		if (file && entry.line != null && this.ws.provider) {
			const doc = this.ws.provider.text(file.id).toString();
			const lines = doc.split('\n');
			// Explaining reads the error's line with three lines either side. A fix
			// replaces the error's line only, with those lines as context: models
			// tend to answer with just the corrected line, which must not erase
			// its neighbours.
			const around = action === 'explain_error' ? 3 : 0;
			const first = Math.min(lines.length - 1, Math.max(0, entry.line - 1 - around));
			const last = Math.min(lines.length, entry.line + around);
			const from = lines.slice(0, first).reduce((n, l) => n + l.length + 1, 0);
			selection = lines.slice(first, last).join('\n');
			if (action === 'fix_error') {
				before = lines.slice(Math.max(0, first - 3), first).join('\n');
				after = lines.slice(last, last + 3).join('\n');
			}
			target = {
				fileId: file.id,
				from,
				to: from + selection.length,
				original: selection,
				anchor: doc.slice(Math.max(0, from - 80), from),
				block: false
			};
		}
		const title = action === 'explain_error' ? 'Explain this error' : 'Fix this error';
		this.run(
			{
				action,
				selection,
				before,
				after,
				file: file ? this.ws.pathOf(file.id) : (entry.file ?? null),
				error,
				question: null,
				language: null
			},
			title,
			action === 'fix_error' ? target : null
		);
	}
}

/** The occurrence of `needle` closest to `near`, or null. */
function nearest(haystack: string, needle: string, near: number): number | null {
	if (!needle) return null;
	let best: number | null = null;
	let at = haystack.indexOf(needle);
	while (at >= 0) {
		if (best == null || Math.abs(at - near) < Math.abs(best - near)) best = at;
		at = haystack.indexOf(needle, at + 1);
	}
	return best;
}
