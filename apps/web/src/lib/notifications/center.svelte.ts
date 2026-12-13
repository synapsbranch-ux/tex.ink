import type { Schema } from '@texink/api-client';

import { message, session } from '#lib/session.svelte.ts';

export type Notification = Schema<'Notification'>;
export type Banner = Schema<'Banner'>;

const DISMISSED_KEY = 'texink-dismissed-banners';

/**
 * The signed-in member's notifications and the system banners, kept fresh
 * by `/me/events`: the stream only says that something changed, and the
 * center then fetches it.
 */
class NotificationCenter {
	items = $state.raw<Notification[]>([]);
	unread = $state(0);
	/** The last page was full: older ones may exist. */
	more = $state(false);
	banners = $state.raw<Banner[]>([]);
	dismissed = $state<string[]>([]);
	error = $state<string | null>(null);
	/** The stream is connected. */
	live = $state(false);

	private abort: AbortController | null = null;
	private retry = 1000;

	get visibleBanners(): Banner[] {
		return this.banners.filter((b) => !this.dismissed.includes(b.id));
	}

	/** Starts listening; safe to call again. */
	start() {
		if (this.abort) return;
		try {
			const saved: unknown = JSON.parse(localStorage.getItem(DISMISSED_KEY) ?? '[]');
			if (Array.isArray(saved)) this.dismissed = saved.filter((x) => typeof x === 'string');
		} catch {
			// A broken entry counts as none.
		}
		this.abort = new AbortController();
		void this.listen(this.abort.signal);
	}

	stop() {
		this.abort?.abort();
		this.abort = null;
		this.live = false;
	}

	private async listen(signal: AbortSignal) {
		while (!signal.aborted) {
			try {
				const response = await session.authedFetch('/api/v1/me/events', {
					signal,
					headers: { accept: 'text/event-stream' }
				});
				if (!response.ok || !response.body) throw new Error(`HTTP ${response.status}`);
				this.retry = 1000;
				const reader = response.body.pipeThrough(new TextDecoderStream()).getReader();
				let buffer = '';
				for (;;) {
					const { value, done } = await reader.read();
					if (done) break;
					buffer += value;
					let end: number;
					while ((end = buffer.indexOf('\n\n')) >= 0) {
						const block = buffer.slice(0, end);
						buffer = buffer.slice(end + 2);
						for (const line of block.split('\n')) {
							if (line.startsWith('data:')) this.onEvent(line.slice(5).trim());
						}
					}
				}
			} catch {
				if (signal.aborted) return;
			}
			this.live = false;
			await new Promise((r) => setTimeout(r, this.retry));
			this.retry = Math.min(this.retry * 2, 30_000);
		}
	}

	private onEvent(data: string) {
		let type: string;
		try {
			type = String((JSON.parse(data) as { type?: unknown }).type ?? '');
		} catch {
			return;
		}
		if (type === 'ready') {
			this.live = true;
			void this.load();
			void this.loadBanners();
		} else if (type === 'notification' || type === 'notification_read') {
			void this.load();
		} else if (type === 'banner') {
			void this.loadBanners();
		}
	}

	async load() {
		try {
			const { data } = await session.api.GET('/api/v1/me/notifications');
			if (!data) return;
			this.items = data.items;
			this.unread = data.unread;
			this.more = data.items.length >= 30;
			this.error = null;
		} catch (e) {
			this.error = message(e);
		}
	}

	async loadOlder() {
		const last = this.items.at(-1);
		if (!last) return;
		try {
			const { data } = await session.api.GET('/api/v1/me/notifications', {
				params: { query: { before: last.id } }
			});
			if (!data) return;
			this.items = [...this.items, ...data.items];
			this.more = data.items.length >= 30;
		} catch (e) {
			this.error = message(e);
		}
	}

	async loadBanners() {
		try {
			const { data } = await session.api.GET('/api/v1/banners');
			if (data) this.banners = data;
		} catch {
			// Banners are a courtesy; the next event retries.
		}
	}

	/** Marks these (or all) read. */
	async markRead(ids?: string[]) {
		const now = new Date().toISOString();
		this.items = this.items.map((n) =>
			!n.read_at && (!ids || ids.includes(n.id)) ? { ...n, read_at: now } : n
		);
		try {
			const { data } = await session.api.POST('/api/v1/me/notifications/read', {
				body: ids ? { ids } : {}
			});
			if (data) this.unread = data.unread;
		} catch (e) {
			this.error = message(e);
		}
	}

	dismiss(id: string) {
		this.dismissed = [...this.dismissed, id].slice(-50);
		localStorage.setItem(DISMISSED_KEY, JSON.stringify(this.dismissed));
	}
}

export const notifications = new NotificationCenter();
