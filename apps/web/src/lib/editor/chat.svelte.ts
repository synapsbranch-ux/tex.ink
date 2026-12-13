import type { Schema } from '@texink/api-client';

import { message, session } from '#lib/session.svelte.ts';

import type { Workspace } from './workspace.svelte.ts';

export type ChatMessage = Schema<'ProjectChatMessage'>;

/** A `chat` event from the collaboration socket. */
export interface ChatEvent {
	message_id: string;
	seq: number;
	author_id?: string | null;
	deleted?: boolean;
}

/**
 * The project's chat. The server keeps the messages and each member's read
 * marker; a `chat` event tells every editor to fetch what changed.
 */
export class Chat {
	messages = $state.raw<ChatMessage[]>([]);
	/** Older messages exist before the first one. */
	more = $state(false);
	/** Messages from others not seen yet (at most 100). */
	unread = $state(0);
	/** Of those, the ones that mention me. */
	mentions = $state(0);
	/** Where "New messages" starts when the panel opens. */
	lastReadSeq = $state(0);
	loaded = $state(false);
	error = $state<string | null>(null);
	/** Messages after this were new when the panel was shown. */
	newAfter = $state<number | null>(null);
	/** True while the chat panel is on screen: new messages count as read. */
	private visible = false;

	constructor(private readonly ws: Workspace) {}

	private get path() {
		return { path: { id: this.ws.id } };
	}

	private get newest(): number {
		return this.messages.at(-1)?.seq ?? 0;
	}

	async load() {
		try {
			const { data } = await session.api.GET('/api/v1/projects/{id}/chat', {
				params: this.path
			});
			if (!data) return;
			this.messages = data.messages;
			this.more = data.more;
			this.setUnread(data.unread);
			this.loaded = true;
			this.error = null;
			if (this.visible) void this.markRead();
		} catch (e) {
			this.error = message(e);
		}
	}

	async loadOlder() {
		const first = this.messages[0];
		if (!first) return;
		try {
			const { data } = await session.api.GET('/api/v1/projects/{id}/chat', {
				params: { ...this.path, query: { before: first.seq } }
			});
			if (!data) return;
			this.messages = [...data.messages, ...this.messages];
			this.more = data.more;
		} catch (e) {
			this.error = message(e);
		}
	}

	/** Events are handled one at a time so late answers never undo newer ones. */
	private queue: Promise<void> = Promise.resolve();

	onEvent(ev: ChatEvent): Promise<void> {
		this.queue = this.queue.then(() => this.handle(ev));
		return this.queue;
	}

	private async handle(ev: ChatEvent) {
		if (ev.deleted) {
			this.messages = this.messages.filter((m) => m.id !== ev.message_id);
			await this.refreshUnread();
			return;
		}
		const known = this.messages.some((m) => m.id === ev.message_id);
		// An edit: fetch that one message; otherwise catch up from the newest.
		const after = known ? ev.seq - 1 : this.newest;
		try {
			const { data } = await session.api.GET('/api/v1/projects/{id}/chat', {
				params: { ...this.path, query: { after, limit: known ? 1 : 200 } }
			});
			if (!data) return;
			this.merge(data.messages);
			if (this.visible) void this.markRead();
			else this.setUnread(data.unread);
		} catch {
			// The next load catches up.
		}
	}

	private merge(incoming: ChatMessage[]) {
		const ids = incoming.map((m) => m.id);
		this.messages = [...this.messages.filter((m) => !ids.includes(m.id)), ...incoming].sort(
			(a, b) => a.seq - b.seq
		);
	}

	private setUnread(u: Schema<'ChatUnread'>) {
		this.unread = u.unread;
		this.mentions = u.mentions;
		this.lastReadSeq = u.last_read_seq;
	}

	private async refreshUnread() {
		if (this.visible) return;
		try {
			const { data } = await session.api.GET('/api/v1/projects/{id}/chat/unread', {
				params: this.path
			});
			if (data) this.setUnread(data);
		} catch {
			// The next event or load corrects the count.
		}
	}

	/** The panel was shown or hidden. */
	setVisible(visible: boolean) {
		if (visible === this.visible) return;
		this.visible = visible;
		if (visible) this.newAfter = this.unread > 0 ? this.lastReadSeq : null;
		if (visible && this.unread > 0) void this.markRead();
	}

	async markRead() {
		const seq = this.newest;
		if (!seq) return;
		this.unread = 0;
		this.mentions = 0;
		try {
			const { data } = await session.api.POST('/api/v1/projects/{id}/chat/read', {
				params: this.path,
				body: { seq }
			});
			// The "New messages" line stays where it was while the panel is open.
			if (data) {
				this.unread = data.unread;
				this.mentions = data.mentions;
			}
		} catch {
			// Counted as unread again on the next load.
		}
	}

	/** Runs a request; a failure shows in `error`. */
	private async run<T>(work: () => Promise<T>): Promise<T | null> {
		this.error = null;
		try {
			return await work();
		} catch (e) {
			this.error = message(e);
			return null;
		}
	}

	async send(body: string, mentions: string[]): Promise<boolean> {
		const data = await this.run(
			async () =>
				(
					await session.api.POST('/api/v1/projects/{id}/chat', {
						params: this.path,
						body: { body, mentions }
					})
				).data
		);
		if (data) this.merge([data]);
		return !!data;
	}

	async edit(id: string, body: string, mentions: string[]): Promise<boolean> {
		const data = await this.run(
			async () =>
				(
					await session.api.PATCH('/api/v1/projects/{id}/chat/{message}', {
						params: { path: { id: this.ws.id, message: id } },
						body: { body, mentions }
					})
				).data
		);
		if (data) this.merge([data]);
		return !!data;
	}

	async remove(id: string) {
		const ok = await this.run(async () => {
			await session.api.DELETE('/api/v1/projects/{id}/chat/{message}', {
				params: { path: { id: this.ws.id, message: id } }
			});
			return true;
		});
		if (ok) this.messages = this.messages.filter((m) => m.id !== id);
	}
}
