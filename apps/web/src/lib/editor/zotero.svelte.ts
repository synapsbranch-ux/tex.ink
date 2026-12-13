import { ApiError, type Schema } from '@texink/api-client';

import { message, session } from '#lib/session.svelte.ts';

import type { Workspace } from './workspace.svelte.ts';

export type ProjectZotero = Schema<'ProjectZotero'>;
export type ZoteroItem = Schema<'ZoteroItem'>;
export type ZoteroLibrary = Schema<'ZoteroLibrary'>;
export type ZoteroCollection = Schema<'ZoteroCollection'>;

/**
 * The project's Zotero link: connecting, picking a library or collection,
 * refreshing the .bib file, and searching the library to cite.
 */
export class ZoteroLink {
	info = $state.raw<ProjectZotero | null>(null);
	libraries = $state.raw<ZoteroLibrary[] | null>(null);
	collections = $state.raw<ZoteroCollection[]>([]);
	results = $state.raw<ZoteroItem[]>([]);
	searching = $state(false);
	error = $state<string | null>(null);
	/** The error asks the person to connect Zotero again. */
	reconnect = $state(false);
	busy = $state<null | 'load' | 'link' | 'sync' | 'cite'>(null);
	notice = $state<string | null>(null);
	private searchSeq = 0;

	constructor(private readonly workspace: Workspace) {}

	private get id() {
		return this.workspace.id;
	}

	get linked() {
		return this.info?.link ?? null;
	}

	/** Zotero can be used here by this person (server, plan and role). */
	get usable() {
		const i = this.info;
		return !!i && i.available && i.in_plan && i.can_edit;
	}

	private async run<T>(
		busy: NonNullable<ZoteroLink['busy']>,
		work: () => Promise<T>
	): Promise<T | undefined> {
		this.busy = busy;
		try {
			const value = await work();
			this.error = null;
			this.reconnect = false;
			return value;
		} catch (error) {
			this.error = message(error);
			this.reconnect = error instanceof ApiError && error.limit === 'zotero_authorization';
			return undefined;
		} finally {
			this.busy = null;
		}
	}

	async load() {
		await this.run('load', async () => {
			const { data } = await session.api.GET('/api/v1/projects/{id}/zotero', {
				params: { path: { id: this.id } }
			});
			if (data) this.info = data;
		});
		const i = this.info;
		if (i && this.usable && i.connected && (!i.link || i.link.state !== 'ok')) {
			await this.loadLibraries();
		}
	}

	/** Live change from another tab or the scheduled refresh. */
	onEvent() {
		if (this.info) void this.load();
	}

	/** Opens zotero.org to allow access, coming back to the citation dialog. */
	async connect() {
		await this.run('link', async () => {
			const { data } = await session.api.POST('/api/v1/me/zotero/connect', {
				body: { return_to: `/project/${this.id}?tool=cite` }
			});
			if (data) window.location.assign(data.url);
		});
	}

	async loadLibraries() {
		await this.run('load', async () => {
			const { data } = await session.api.GET('/api/v1/me/zotero/libraries');
			this.libraries = data ?? [];
		});
	}

	async loadCollections(kind: string, libraryId: number) {
		this.collections = [];
		await this.run('load', async () => {
			const { data } = await session.api.GET('/api/v1/me/zotero/collections', {
				params: { query: { kind, id: libraryId } }
			});
			this.collections = data ?? [];
		});
	}

	async link(kind: string, libraryId: number, collection: string | null, path: string) {
		await this.run('link', async () => {
			const { data } = await session.api.PUT('/api/v1/projects/{id}/zotero', {
				params: { path: { id: this.id } },
				body: {
					library_kind: kind,
					library_id: libraryId,
					collection_key: collection,
					path: path || null
				}
			});
			if (data && this.info) {
				this.info = { ...this.info, link: data.link };
				this.notice = null;
			}
		});
	}

	async unlink() {
		await this.run('link', async () => {
			await session.api.DELETE('/api/v1/projects/{id}/zotero', {
				params: { path: { id: this.id } }
			});
			if (this.info) this.info = { ...this.info, link: null };
			this.results = [];
		});
		if (this.info?.connected) await this.loadLibraries();
	}

	async sync() {
		const result = await this.run('sync', async () => {
			const { data } = await session.api.POST('/api/v1/projects/{id}/zotero/sync', {
				params: { path: { id: this.id } }
			});
			return data;
		});
		if (result) this.notice = result.changed ? 'Updated from Zotero.' : 'Already up to date.';
		await this.load();
	}

	async search(q: string) {
		const seq = ++this.searchSeq;
		if (!q.trim() || !this.linked || this.linked.state !== 'ok') {
			this.results = [];
			this.searching = false;
			return;
		}
		this.searching = true;
		try {
			const { data } = await session.api.GET('/api/v1/projects/{id}/zotero/search', {
				params: { path: { id: this.id }, query: { q } }
			});
			if (seq === this.searchSeq) this.results = data ?? [];
		} catch (error) {
			if (seq === this.searchSeq) {
				this.error = message(error);
				this.reconnect = error instanceof ApiError && error.limit === 'zotero_authorization';
			}
		} finally {
			if (seq === this.searchSeq) this.searching = false;
		}
	}

	/** Adds items to the .bib and returns their citation keys. */
	async cite(items: string[]): Promise<string[] | undefined> {
		return this.run('cite', async () => {
			const { data } = await session.api.POST('/api/v1/projects/{id}/zotero/cite', {
				params: { path: { id: this.id } },
				body: { items }
			});
			return data?.citekeys;
		});
	}
}
