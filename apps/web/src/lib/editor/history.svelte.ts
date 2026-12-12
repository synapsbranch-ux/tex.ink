import type { Schema } from '@texink/api-client';

import { message, session } from '#lib/session.svelte.ts';

import type { Workspace } from './workspace.svelte.ts';

export type VersionInfo = Schema<'VersionInfo'>;
export type VersionChanges = Schema<'VersionChanges'>;
export type FileDiff = Schema<'FileDiff'>;
export type ActivityEvent = Schema<'ActivityEvent'>;
export type Against = 'previous' | 'current';

/**
 * The project's history: versions, the one being looked at with its
 * changes and the diff of one file, and the activity feed.
 */
export class History {
	versions = $state.raw<VersionInfo[]>([]);
	next = $state<number | null>(null);
	historyDays = $state<number | null>(null);
	loaded = $state(false);
	events = $state.raw<ActivityEvent[]>([]);
	eventsNext = $state<number | null>(null);
	error = $state<string | null>(null);
	busy = $state(false);

	/** The version shown in the history view, with what changed. */
	selected = $state.raw<VersionInfo | null>(null);
	against = $state<Against>('previous');
	changes = $state.raw<VersionChanges | null>(null);
	file = $state<string | null>(null);
	diff = $state.raw<FileDiff | null>(null);

	private seq = 0;

	constructor(private readonly workspace: Workspace) {}

	/** Runs a request; a failure becomes `error` and the fallback value. */
	private async guard<T>(run: () => Promise<T>, fallback: T): Promise<T> {
		try {
			const value = await run();
			this.error = null;
			return value;
		} catch (error) {
			this.error = message(error);
			return fallback;
		}
	}

	private get id() {
		return this.workspace.id;
	}

	get canChange() {
		return ['editor', 'owner'].includes(this.workspace.role);
	}

	async load() {
		return this.guard(async () => {
			const { data } = await session.api.GET('/api/v1/projects/{id}/history/versions', {
				params: { path: { id: this.id } }
			});
			if (!data) return;
			this.versions = data.versions;
			this.next = data.next ?? null;
			this.historyDays = data.history_days ?? null;
			this.loaded = true;
			this.error = null;
		}, undefined);
	}

	async loadMore() {
		return this.guard(async () => {
			if (this.next === null) return;
			const { data } = await session.api.GET('/api/v1/projects/{id}/history/versions', {
				params: { path: { id: this.id }, query: { before: this.next } }
			});
			if (!data) return;
			if (!data) return;
			this.versions = [...this.versions, ...data.versions];
			this.next = data.next ?? null;
		}, undefined);
	}

	async loadEvents(more = false) {
		return this.guard(async () => {
			const before = more ? this.eventsNext : null;
			const { data } = await session.api.GET('/api/v1/projects/{id}/history/events', {
				params: { path: { id: this.id }, query: before === null ? {} : { before } }
			});
			if (!data) return;
			this.events = more ? [...this.events, ...data.events] : data.events;
			this.eventsNext = data.next ?? null;
		}, undefined);
	}

	/** Opens a version in the history view. */
	async select(version: VersionInfo, against: Against = 'previous') {
		return this.guard(async () => {
			const seq = ++this.seq;
			this.selected = version;
			this.against = against;
			this.diff = null;
			if (against === 'current') await this.workspace.flush();
			const { data } = await session.api.GET(
				'/api/v1/projects/{id}/history/versions/{version}/changes',
				{ params: { path: { id: this.id, version: version.id }, query: { against } } }
			);
			if (!data) return;
			if (seq !== this.seq) return;
			this.changes = data;
			const keep = data.files.find((f) => f.path === this.file);
			const first = keep ?? data.files.find((f) => f.text) ?? data.files[0];
			this.file = first?.path ?? null;
			if (first) await this.openFile(first.path);
		}, undefined);
	}

	async setAgainst(against: Against) {
		if (this.selected) await this.select(this.selected, against);
	}

	async openFile(path: string) {
		return this.guard(async () => {
			if (!this.selected) return;
			const seq = ++this.seq;
			this.file = path;
			const { data } = await session.api.GET(
				'/api/v1/projects/{id}/history/versions/{version}/diff',
				{
					params: {
						path: { id: this.id, version: this.selected.id },
						query: { path, against: this.against }
					}
				}
			);
			if (!data) return;
			if (seq !== this.seq) return;
			this.diff = data;
		}, undefined);
	}

	close() {
		this.seq++;
		this.selected = null;
		this.changes = null;
		this.diff = null;
		this.file = null;
	}

	/** Saves the project now as a labeled version. */
	async labelNow(label: string): Promise<boolean> {
		return this.guard(async () => {
			await this.workspace.flush();
			const { data } = await session.api.POST('/api/v1/projects/{id}/history/versions', {
				params: { path: { id: this.id } },
				body: { label }
			});
			if (!data) return false;
			this.versions = [data, ...this.versions.filter((v) => v.id !== data.id)];
			void this.loadEvents();
			return true;
		}, false);
	}

	async rename(version: VersionInfo, label: string | null): Promise<boolean> {
		return this.guard(async () => {
			const { data } = await session.api.PATCH('/api/v1/projects/{id}/history/versions/{version}', {
				params: { path: { id: this.id, version: version.id } },
				body: { label }
			});
			if (!data) return false;
			this.versions = this.versions.map((v) => (v.id === data.id ? data : v));
			if (this.selected?.id === data.id) this.selected = data;
			return true;
		}, false);
	}

	/** Restores one file of the selected version, or the whole project. */
	async restore(path: string | null): Promise<boolean> {
		const version = this.selected;
		if (!version) return false;
		this.busy = true;
		try {
			const done = await this.guard(async () => {
				await this.workspace.flush();
				await session.api.POST('/api/v1/projects/{id}/history/versions/{version}/restore', {
					params: { path: { id: this.id, version: version.id } },
					body: path ? { path } : {}
				});
				return true;
			}, false);
			if (!done) return false;
			await Promise.all([this.load(), this.loadEvents(), this.workspace.refreshFiles()]);
			if (this.selected) await this.select(this.selected, this.against);
			return true;
		} finally {
			this.busy = false;
		}
	}

	async download(version: VersionInfo) {
		return this.guard(async () => {
			const { response } = await session.api.GET(
				'/api/v1/projects/{id}/history/versions/{version}/download',
				{ params: { path: { id: this.id, version: version.id } }, parseAs: 'stream' }
			);
			if (!response.ok) {
				this.error = 'The version could not be downloaded.';
				return;
			}
			const blob = await response.blob();
			const url = URL.createObjectURL(blob);
			const link = document.createElement('a');
			link.href = url;
			const name = (this.workspace.project?.name ?? 'project').replace(/[^\w-]+/g, '_');
			link.download = `${name}-v${version.number}.zip`;
			link.click();
			setTimeout(() => URL.revokeObjectURL(url), 10_000);
		}, undefined);
	}
}
