import { ApiError, type Schema } from '@texink/api-client';

import { message, session } from '#lib/session.svelte.ts';

import type { Workspace } from './workspace.svelte.ts';

export type ProjectGitHub = Schema<'ProjectGitHub'>;
export type SyncStatus = Schema<'SyncStatus'>;
export type GitChange = Schema<'Change'>;
export type Repository = Schema<'RepositoryInfo'>;
export type FileDiff = Schema<'FileDiff'>;
export type Resolution = Schema<'Resolution'>;

/**
 * The project's GitHub link: the person's connection, the repository
 * picker, the changes view with conflict choices, pull and push.
 */
export class Git {
	info = $state.raw<ProjectGitHub | null>(null);
	status = $state.raw<SyncStatus | null>(null);
	repositories = $state.raw<Repository[] | null>(null);
	branches = $state.raw<string[]>([]);
	/** Choices for conflicting paths. */
	resolutions = $state<Record<string, Resolution>>({});
	/** The path whose diff is open, and the diff. */
	open = $state<string | null>(null);
	diff = $state.raw<FileDiff | null>(null);
	error = $state<string | null>(null);
	/** The error asks the person to connect GitHub again. */
	reconnect = $state(false);
	busy = $state<null | 'load' | 'link' | 'pull' | 'push' | 'status'>(null);
	/** One-line outcome of the last pull or push. */
	notice = $state<string | null>(null);

	constructor(private readonly workspace: Workspace) {}

	private get id() {
		return this.workspace.id;
	}

	private fail(error: unknown) {
		this.error = message(error);
		this.reconnect = error instanceof ApiError && error.limit === 'github_authorization';
	}

	private async run<T>(
		busy: NonNullable<Git['busy']>,
		work: () => Promise<T>
	): Promise<T | undefined> {
		this.busy = busy;
		try {
			const value = await work();
			this.error = null;
			this.reconnect = false;
			return value;
		} catch (error) {
			this.fail(error);
			return undefined;
		} finally {
			this.busy = null;
		}
	}

	get linked() {
		return this.info?.link ?? null;
	}

	get ready() {
		const i = this.info;
		return !!i && i.available && i.in_plan && i.connected && i.can_sync;
	}

	/** Conflicts still waiting for a choice. */
	get unresolved() {
		return (this.status?.changes ?? []).filter(
			(c) => c.direction === 'conflict' && !this.resolutions[c.path]
		).length;
	}

	async load() {
		await this.run('load', async () => {
			const { data } = await session.api.GET('/api/v1/projects/{id}/github', {
				params: { path: { id: this.id } }
			});
			if (!data) return;
			this.info = data;
		});
		if (this.ready && this.linked) await this.refresh();
		else if (this.ready && !this.linked) await this.loadRepositories();
	}

	async refresh() {
		if (!this.linked) return;
		await this.run('status', async () => {
			const { data } = await session.api.GET('/api/v1/projects/{id}/github/status', {
				params: { path: { id: this.id } }
			});
			if (!data) return;
			this.status = data;
			// Forget choices for paths that are no longer in conflict.
			const conflicts = data.changes.filter((c) => c.direction === 'conflict').map((c) => c.path);
			this.resolutions = Object.fromEntries(
				Object.entries(this.resolutions).filter(([p]) => conflicts.includes(p))
			);
			if (this.info?.link) this.info = { ...this.info, link: data.link };
		});
	}

	/** Opens GitHub to connect (or install the App), coming back here. */
	async connect(install = false) {
		await this.run('link', async () => {
			const { data } = await session.api.POST('/api/v1/me/github/connect', {
				body: { return_to: `/project/${this.id}?panel=github`, install }
			});
			if (data) window.location.assign(data.url);
		});
	}

	async loadRepositories() {
		await this.run('load', async () => {
			const { data } = await session.api.GET('/api/v1/me/github/repositories');
			this.repositories = data ?? [];
		});
	}

	async loadBranches(repo: Repository) {
		this.branches = [];
		await this.run('load', async () => {
			const { data } = await session.api.GET('/api/v1/me/github/branches', {
				params: { query: { owner: repo.owner, repo: repo.name } }
			});
			this.branches = data ?? [];
		});
	}

	async link(repo: Repository, branch: string) {
		await this.run('link', async () => {
			await session.api.PUT('/api/v1/projects/{id}/github', {
				params: { path: { id: this.id } },
				body: { installation_id: repo.installation_id, repository_id: repo.id, branch }
			});
		});
		await this.load();
	}

	async unlink() {
		await this.run('link', async () => {
			await session.api.DELETE('/api/v1/projects/{id}/github', {
				params: { path: { id: this.id } }
			});
			this.status = null;
			this.resolutions = {};
			this.close();
		});
		await this.load();
	}

	async openDiff(path: string) {
		if (this.open === path) return this.close();
		this.open = path;
		this.diff = null;
		await this.run('status', async () => {
			const { data } = await session.api.GET('/api/v1/projects/{id}/github/diff', {
				params: { path: { id: this.id }, query: { path } }
			});
			if (data && this.open === path) this.diff = data;
		});
	}

	close() {
		this.open = null;
		this.diff = null;
	}

	resolve(path: string, choice: Resolution) {
		this.resolutions = { ...this.resolutions, [path]: choice };
	}

	async pull() {
		await this.workspace.flush();
		const result = await this.run('pull', async () => {
			const { data } = await session.api.POST('/api/v1/projects/{id}/github/pull', {
				params: { path: { id: this.id } },
				body: { resolutions: this.resolutions }
			});
			return data;
		});
		if (result) {
			const n = result.updated.length;
			this.notice =
				n === 0
					? 'Already up to date with GitHub.'
					: `Pulled ${n} ${n === 1 ? 'file' : 'files'} from GitHub` +
						(result.version ? `; version ${result.version} keeps what was here before.` : '.');
			this.resolutions = {};
			this.close();
			await this.workspace.refreshFiles();
			await this.refresh();
		}
	}

	async push(message: string) {
		await this.workspace.flush();
		const result = await this.run('push', async () => {
			const { data } = await session.api.POST('/api/v1/projects/{id}/github/push', {
				params: { path: { id: this.id } },
				body: { message }
			});
			return data;
		});
		if (result) {
			const n = result.files.length;
			this.notice = `Pushed ${n} ${n === 1 ? 'change' : 'changes'} to GitHub as ${result.commit.slice(0, 7)}.`;
			this.close();
			await this.refresh();
			return true;
		}
		if (this.error?.includes('pull first')) await this.refresh();
		return false;
	}

	/** A GitHub event arrived on the project socket. */
	onEvent() {
		if (!this.info) return;
		this.notice = null;
		void this.load();
	}
}
