import type { EditorView } from '@codemirror/view';
import type { Schema } from '@texink/api-client';
import {
	anchorRange,
	type CommentMark,
	type CommentSource,
	placeAnchor
} from '@texink/collab-client';

import { message, session } from '#lib/session.svelte.ts';

import type { Workspace } from './workspace.svelte.ts';

export type CommentThread = Schema<'CommentThread'>;
export type ProjectMember = Schema<'ProjectMember'>;

/** A comment being written for a new thread. */
export interface CommentDraft {
	fileId: string;
	start: string;
	end: string;
	quote: string;
	suggestionId?: string;
}

/** A thread with its range in the current text (null when the text is gone). */
export interface PlacedThread extends CommentThread {
	from: number | null;
	to: number | null;
}

/**
 * The comment threads of one project. The server keeps them; a `comment`
 * event on the collaboration socket tells every editor to refetch one.
 */
export class Comments implements CommentSource {
	threads = $state.raw<CommentThread[]>([]);
	members = $state.raw<ProjectMember[]>([]);
	/** The thread shown as selected in the editor and the Review tab. */
	selected = $state<string | null>(null);
	draft = $state<CommentDraft | null>(null);
	showResolved = $state(false);
	error = $state<string | null>(null);
	/** Bumped when anchors may have moved, so views re-place threads. */
	version = $state(0);

	private listeners: (() => void)[] = [];

	constructor(private readonly ws: Workspace) {}

	private get base() {
		return { params: { path: { id: this.ws.id } } };
	}

	private changed() {
		this.version++;
		for (const l of this.listeners) l();
	}

	get open(): CommentThread[] {
		return this.threads.filter((t) => !t.resolved_at);
	}

	get resolved(): CommentThread[] {
		return this.threads.filter((t) => t.resolved_at);
	}

	async load() {
		try {
			const [threads, members] = await Promise.all([
				session.api.GET('/api/v1/projects/{id}/comments', this.base),
				session.api.GET('/api/v1/projects/{id}/members', this.base)
			]);
			this.threads = threads.data ?? [];
			this.members = members.data ?? [];
			this.changed();
		} catch (e) {
			this.error = message(e);
		}
	}

	/** A `comment` event: refetch the thread, or drop it when deleted. */
	async onEvent(threadId: string, deleted: boolean) {
		if (deleted) {
			this.drop(threadId);
			return;
		}
		try {
			const { data } = await session.api.GET('/api/v1/projects/{id}/comments/{thread}', {
				params: { path: { id: this.ws.id, thread: threadId } }
			});
			if (data) this.put(data);
		} catch {
			// Gone meanwhile.
			this.drop(threadId);
		}
	}

	private put(thread: CommentThread) {
		const i = this.threads.findIndex((t) => t.id === thread.id);
		this.threads =
			i < 0
				? [...this.threads, thread]
				: this.threads.map((t) => (t.id === thread.id ? thread : t));
		this.changed();
	}

	private drop(id: string) {
		if (!this.threads.some((t) => t.id === id)) return;
		this.threads = this.threads.filter((t) => t.id !== id);
		if (this.selected === id) this.selected = null;
		this.changed();
	}

	place(thread: CommentThread): PlacedThread {
		const provider = this.ws.provider;
		const at = provider ? placeAnchor(provider, thread.file_id, thread) : null;
		return { ...thread, from: at?.from ?? null, to: at?.to ?? null };
	}

	// CommentSource, for the editor highlights.
	marks(fileId: string): CommentMark[] {
		const out: CommentMark[] = [];
		for (const t of this.threads) {
			if (t.file_id !== fileId || t.resolved_at) continue;
			const p = this.place(t);
			if (p.from !== null && p.to !== null) out.push({ id: t.id, from: p.from, to: p.to });
		}
		return out;
	}

	active() {
		return this.selected;
	}

	onChange(listener: () => void) {
		this.listeners.push(listener);
		return () => {
			this.listeners = this.listeners.filter((l) => l !== listener);
		};
	}

	select(id: string | null) {
		this.selected = id;
		if (id) this.ws.onCommentSelected?.(id);
		this.changed();
	}

	/** Opens the box for a new comment on `from..to` of a file. */
	startDraft(fileId: string, from: number, to: number, suggestionId?: string) {
		const provider = this.ws.provider;
		if (!provider) return;
		const text = provider.text(fileId).toString();
		const anchor = anchorRange(provider, fileId, from, to);
		this.draft = {
			fileId,
			...anchor,
			quote: text.slice(from, to).slice(0, 1000),
			suggestionId
		};
	}

	/** Comments on the editor's selection, or on its current line when nothing is selected. */
	startFromView(view: EditorView) {
		const fileId = this.ws.openId;
		if (!fileId || !this.ws.canComment) return;
		let { from, to } = view.state.selection.main;
		if (from === to) {
			const line = view.state.doc.lineAt(from);
			from = line.from + (line.text.length - line.text.trimStart().length);
			to = line.from + line.text.trimEnd().length;
		}
		if (to > from) this.startDraft(fileId, from, to);
	}

	/** A new thread about a suggestion, anchored where the suggestion is. */
	startSuggestionDraft(s: {
		id: string;
		file: string;
		start: string;
		end: string;
		original: string;
		insert: string;
	}) {
		this.draft = {
			fileId: s.file,
			start: s.start,
			end: s.end,
			quote: (s.original || s.insert).slice(0, 1000),
			suggestionId: s.id
		};
	}

	private async run<T>(work: () => Promise<T>): Promise<T | null> {
		this.error = null;
		try {
			return await work();
		} catch (e) {
			this.error = message(e);
			return null;
		}
	}

	async submitDraft(body: string, mentions: string[]) {
		const d = this.draft;
		if (!d) return false;
		const thread = await this.run(async () => {
			const { data } = await session.api.POST('/api/v1/projects/{id}/comments', {
				...this.base,
				body: {
					file_id: d.fileId,
					start: d.start,
					end: d.end,
					quote: d.quote,
					suggestion_id: d.suggestionId ?? null,
					body,
					mentions
				}
			});
			return data;
		});
		if (!thread) return false;
		this.draft = null;
		this.put(thread);
		this.selected = thread.id;
		this.changed();
		return true;
	}

	private path(thread: string) {
		return { params: { path: { id: this.ws.id, thread } } };
	}

	async reply(thread: string, body: string, mentions: string[]) {
		const data = await this.run(
			async () =>
				(
					await session.api.POST('/api/v1/projects/{id}/comments/{thread}/replies', {
						...this.path(thread),
						body: { body, mentions }
					})
				).data
		);
		if (data) this.put(data);
		return data !== null;
	}

	async update(thread: string, body: { resolved?: boolean; assignee_id?: string | null }) {
		const data = await this.run(
			async () =>
				(
					await session.api.PATCH('/api/v1/projects/{id}/comments/{thread}', {
						...this.path(thread),
						body
					})
				).data
		);
		if (data) this.put(data);
	}

	async edit(thread: string, comment: string, body: string, mentions: string[]) {
		const data = await this.run(
			async () =>
				(
					await session.api.PATCH('/api/v1/projects/{id}/comments/{thread}/replies/{comment}', {
						params: { path: { id: this.ws.id, thread, comment } },
						body: { body, mentions }
					})
				).data
		);
		if (data) this.put(data);
		return data !== null;
	}

	async removeComment(thread: string, comment: string) {
		const t = this.threads.find((x) => x.id === thread);
		const ok = await this.run(async () => {
			await session.api.DELETE('/api/v1/projects/{id}/comments/{thread}/replies/{comment}', {
				params: { path: { id: this.ws.id, thread, comment } }
			});
			return true;
		});
		if (!ok || !t) return;
		const rest = t.comments.filter((c) => c.id !== comment);
		if (rest.length === 0) this.drop(thread);
		else this.put({ ...t, comments: rest });
	}

	async removeThread(thread: string) {
		const ok = await this.run(async () => {
			await session.api.DELETE('/api/v1/projects/{id}/comments/{thread}', this.path(thread));
			return true;
		});
		if (ok) this.drop(thread);
	}

	/** Re-places highlights, e.g. after the document synced. */
	touch() {
		this.changed();
	}
}

/** The members whose `@Name` is still in the text, among those picked. */
export function mentionedIn(body: string, picked: ProjectMember[]): string[] {
	const ids: string[] = [];
	for (const m of picked) {
		if (body.includes(`@${m.name}`) && !ids.includes(m.user_id)) ids.push(m.user_id);
	}
	return ids;
}
