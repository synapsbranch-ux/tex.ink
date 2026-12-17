// State of one open project in the editor screen: files, the live document
// connection, the open file, compiles and their results.
import { ApiError, type Schema } from '@texink/api-client';
import {
	colorFor,
	CollabProvider,
	type ConnectionStatus,
	onPeers,
	type Peer,
	type PlacedSuggestion,
	SuggestionStore,
	persistOffline,
	setActiveFile,
	setPresence,
	TokenRefused,
	type OfflineBuffer
} from '@texink/collab-client';

import { sendPresigned, sha256Hex } from '#lib/files.ts';
import { message, session } from '#lib/session.svelte.ts';

import { AiAssist } from './ai.svelte.ts';
import { Assistant } from './assistant.svelte.ts';
import { Chat, type ChatEvent } from './chat.svelte.ts';
import { Comments } from './comments.svelte.ts';
import { Figures } from './figures.svelte.ts';
import { Git } from './git.svelte.ts';
import { ZoteroLink } from './zotero.svelte.ts';
import { History } from './history.svelte.ts';
import { type FileEntry, isTextName, pathIndex, pathOf } from './tree.ts';

export type CompileInfo = Schema<'CompileInfo'>;

const FINISHED = new Set(['succeeded', 'failed', 'timed_out', 'stopped', 'errored', 'replaced']);

/** A place in a source file to show: set by log clicks, SyncTeX and follow mode. */
export interface Reveal {
	file: string;
	/** 1-based line, or a character index. */
	line?: number;
	index?: number;
	/** Increments so the same place can be revealed twice. */
	seq: number;
}

export class Workspace {
	readonly id: string;
	project = $state<Schema<'Project'> | null>(null);
	files = $state<FileEntry[]>([]);
	error = $state<string | null>(null);
	/** The file shown in the editor (a doc) or the preview (a binary file). */
	openId = $state<string | null>(null);
	/** Files open as tabs above the source, in order (VS Code style). */
	tabs = $state<string[]>([]);
	/** Tree selection, may be a folder. */
	selectedId = $state<string | null>(null);
	status = $state<ConnectionStatus>('connecting');
	synced = $state(false);
	readOnly = $state(true);
	peers = $state<Peer[]>([]);
	compile = $state<CompileInfo | null>(null);
	compiling = $state(false);
	/** The last compile that produced a PDF, kept while a new one runs. */
	shown = $state<CompileInfo | null>(null);
	reveal = $state<Reveal | null>(null);
	/** The SyncTeX boxes to highlight in the PDF. */
	highlight = $state<Schema<'Rect'>[]>([]);

	/** Tracked changes of the project; set once the connection exists. */
	suggestions = $state.raw<SuggestionStore | null>(null);
	/** Every suggestion, placed in the current text. */
	suggestionList = $state.raw<PlacedSuggestion[]>([]);
	/** Editors may choose to suggest instead of editing directly. */
	suggestMode = $state(false);

	/** Reactive so views that need the connection update once it exists. */
	provider = $state.raw<CollabProvider | null>(null);
	private offline: OfflineBuffer | null = null;
	private cleanups: (() => void)[] = [];
	private revealSeq = 0;
	private pollTimer: ReturnType<typeof setTimeout> | null = null;

	/** AI quick actions and their result. */
	readonly ai: AiAssist;
	/** The AI assistant (agent) conversations. */
	readonly assistant: Assistant;
	/** Review comments. */
	readonly comments: Comments;
	readonly chat: Chat;
	/** Versions and the activity feed. */
	readonly history: History;
	readonly git: Git;
	readonly zotero: ZoteroLink;
	/** AI figures and images. */
	readonly figures: Figures;
	/** Set by the screen: a comment thread was selected (e.g. in the text). */
	onCommentSelected: ((id: string) => void) | null = null;

	constructor(id: string) {
		this.id = id;
		this.ai = new AiAssist(this);
		this.assistant = new Assistant(this);
		this.comments = new Comments(this);
		this.chat = new Chat(this);
		this.history = new History(this);
		this.git = new Git(this);
		this.zotero = new ZoteroLink(this);
		this.figures = new Figures(this);
	}

	/** Reviewers, editors and owners may comment. */
	get canComment() {
		return ['reviewer', 'editor', 'owner'].includes(this.role);
	}

	get role() {
		return this.project?.role ?? 'viewer';
	}

	get canEdit() {
		return !this.readOnly && this.status === 'connected';
	}

	/** Reviewers, editors and owners may suggest changes. */
	get canSuggest() {
		return (
			['reviewer', 'editor', 'owner'].includes(this.role) &&
			this.status === 'connected' &&
			this.suggestions !== null
		);
	}

	/** True when typing becomes suggestions rather than edits. */
	get suggesting() {
		return this.canSuggest && (this.suggestMode || this.readOnly);
	}

	/** True when the editor accepts typing at all (as edits or suggestions). */
	get canType() {
		return this.canEdit || this.suggesting;
	}

	get openEntry(): FileEntry | null {
		return this.files.find((f) => f.id === this.openId) ?? null;
	}

	get paths() {
		return pathIndex(this.files);
	}

	pathOf(id: string) {
		return pathOf(this.files, id);
	}

	/** Reads the project again, such as after the owner changed our role. */
	async reloadProject() {
		try {
			const { data } = await session.api.GET('/api/v1/projects/{id}', {
				params: { path: { id: this.id } }
			});
			if (data) this.project = data;
		} catch {
			// Access removed: the connection banner already says so.
		}
	}

	async start() {
		try {
			const [p, f, c] = await Promise.all([
				session.api.GET('/api/v1/projects/{id}', { params: { path: { id: this.id } } }),
				session.api.GET('/api/v1/projects/{id}/files', { params: { path: { id: this.id } } }),
				session.api
					.GET('/api/v1/projects/{id}/compile', { params: { path: { id: this.id } } })
					.catch(() => ({ data: undefined }))
			]);
			this.project = p.data ?? null;
			this.files = f.data ?? [];
			if (c.data) {
				this.compile = c.data;
				if (c.data.outputs.pdf) this.shown = c.data;
			}
		} catch (e) {
			this.error = message(e);
			return;
		}
		const main = this.project?.main_document_id;
		this.openId = main ?? this.files.find((f) => f.kind === 'doc')?.id ?? null;
		this.selectedId = this.openId;
		this.restoreTabs();
		this.connect();
	}

	private connect() {
		const protocol = location.protocol === 'https:' ? 'wss:' : 'ws:';
		const provider = new CollabProvider({
			url: `${protocol}//${location.host}/collab`,
			fetchToken: async () => {
				try {
					const { data } = await session.api.POST('/api/v1/projects/{id}/collab-token', {
						params: { path: { id: this.id } }
					});
					if (!data) throw new Error('no token');
					return data;
				} catch (e) {
					if (e instanceof ApiError && [401, 403, 404].includes(e.status)) {
						throw new TokenRefused(e.message);
					}
					throw e;
				}
			}
		});
		this.provider = provider;
		const me = session.me;
		if (me) {
			const store = new SuggestionStore(provider, {
				me: { id: me.id, name: me.display_name || 'Someone' },
				canEdit: () => !provider.readOnly
			});
			this.suggestions = store;
			this.cleanups.push(store.onChange(() => (this.suggestionList = store.all())));
			// An operator viewing the account keeps no copy in their browser
			// and does not show up as the customer to collaborators.
			if (!session.viewAs) {
				this.offline = persistOffline(provider.doc, me.id, this.id);
				setPresence(
					provider,
					{ name: me.display_name || 'Someone', color: colorFor(me.id), id: me.id },
					this.openId
				);
			} else {
				// No awareness state at all: cursor updates then do nothing.
				provider.awareness.setLocalState(null);
			}
		}
		this.cleanups.push(
			provider.onStatus((s) => {
				this.status = s;
				this.readOnly = provider.readOnly;
			}),
			provider.onSynced((s) => {
				this.synced = s;
				this.readOnly = provider.readOnly;
				// Files and comments may have changed while we were away.
				if (s) {
					void this.refreshFiles();
					void this.comments.load();
					void this.chat.load();
				}
			}),
			provider.onEvent((ev) => {
				this.readOnly = provider.readOnly;
				if (ev.type === 'compile') void this.onCompileEvent(String(ev.compile_id));
				if (ev.type === 'files') void this.refreshFiles();
				if (ev.type === 'github') this.git.onEvent();
				if (ev.type === 'zotero') this.zotero.onEvent();
				// The owner changed our role: menus and checks follow the new one.
				if (ev.type === 'role') void this.reloadProject();
				if (ev.type === 'chat') void this.chat.onEvent(ev as unknown as ChatEvent);
				if (ev.type === 'comment') {
					void this.comments.onEvent(String(ev.thread_id), ev.deleted === true);
				}
			}),
			onPeers(provider, (p) => (this.peers = p))
		);
		this.status = provider.status;
	}

	destroy() {
		this.cleanups.forEach((c) => c());
		this.cleanups = [];
		if (this.pollTimer) clearTimeout(this.pollTimer);
		this.provider?.destroy();
		this.provider = null;
		void this.offline?.destroy();
	}

	open(id: string) {
		const entry = this.files.find((f) => f.id === id);
		if (!entry) return;
		this.selectedId = id;
		if (entry.kind === 'folder') return;
		if (!this.tabs.includes(id)) {
			// A new tab opens next to the current one.
			const at = this.openId ? this.tabs.indexOf(this.openId) : -1;
			this.tabs = at < 0 ? [...this.tabs, id] : this.tabs.toSpliced(at + 1, 0, id);
			this.saveTabs();
		}
		this.openId = id;
		if (this.provider) setActiveFile(this.provider, entry.kind === 'doc' ? id : null);
	}

	/**
	 * Accepts or rejects suggestions (editors), then tells their authors.
	 * The authors' notice is a courtesy: its failure changes nothing here.
	 */
	decideSuggestions(list: PlacedSuggestion[], accept: boolean) {
		const store = this.suggestions;
		if (!store || list.length === 0) return;
		const ids = list.map((s) => s.id);
		const done = accept ? store.acceptAll(ids) : store.rejectAll(ids);
		if (done === 0) return;
		const authors = list.filter((s) => s.origin !== 'ai').map((s) => s.author_id);
		if (authors.length === 0) return;
		void session.api
			.POST('/api/v1/projects/{id}/suggestions/decided', {
				params: { path: { id: this.id } },
				body: accept ? { accepted: authors } : { rejected: authors }
			})
			.catch(() => undefined);
	}

	/** Closes a tab; closing the shown file shows its neighbour. */
	closeTab(id: string) {
		const at = this.tabs.indexOf(id);
		if (at < 0) return;
		this.tabs = this.tabs.filter((t) => t !== id);
		this.saveTabs();
		if (this.openId === id) {
			const next = this.tabs[Math.min(at, this.tabs.length - 1)] ?? null;
			if (next) this.open(next);
			else {
				this.openId = null;
				if (this.provider) setActiveFile(this.provider, null);
			}
		}
	}

	/** Moves a tab to another place in the row (drag and drop). */
	moveTab(id: string, to: number) {
		const rest = this.tabs.filter((t) => t !== id);
		this.tabs = rest.toSpliced(Math.max(0, Math.min(to, rest.length)), 0, id);
		this.saveTabs();
	}

	private get tabsKey() {
		return `texink-tabs-${this.id}`;
	}

	private saveTabs() {
		try {
			localStorage.setItem(this.tabsKey, JSON.stringify(this.tabs));
		} catch {
			// Private mode or full storage: tabs just do not survive a reload.
		}
	}

	/** The tabs of the last visit, still existing, with the open file among them. */
	private restoreTabs() {
		let saved: unknown;
		try {
			saved = JSON.parse(localStorage.getItem(this.tabsKey) ?? '[]');
		} catch {
			saved = [];
		}
		const exists = (id: unknown): id is string =>
			typeof id === 'string' && this.files.some((f) => f.id === id && f.kind !== 'folder');
		const tabs = Array.isArray(saved) ? saved.filter(exists) : [];
		if (this.openId && !tabs.includes(this.openId)) tabs.unshift(this.openId);
		this.tabs = tabs;
	}

	/** The entry a path from a log or SyncTeX names. */
	entryAt(path: string): FileEntry | null {
		const clean = path.replace(/^\.\//, '');
		let entry = this.paths.get(clean) ?? null;
		if (!entry) {
			// Logs may name files with an absolute build path; match on a path suffix.
			for (const [p, e] of this.paths) {
				if (clean.endsWith(`/${p}`)) entry = e;
			}
		}
		return entry;
	}

	/** Opens `path` and scrolls to `line` (log entries, SyncTeX). */
	revealPath(path: string, line?: number, index?: number) {
		const entry = this.entryAt(path);
		if (!entry) return false;
		this.open(entry.id);
		this.reveal = { file: entry.id, line, index, seq: ++this.revealSeq };
		return true;
	}

	revealIndex(fileId: string, index: number) {
		this.open(fileId);
		this.reveal = { file: fileId, index, seq: ++this.revealSeq };
	}

	async refreshFiles() {
		try {
			const { data } = await session.api.GET('/api/v1/projects/{id}/files', {
				params: { path: { id: this.id } }
			});
			if (data) this.files = data;
		} catch (e) {
			this.error = message(e);
		}
	}

	private async run<T>(work: () => Promise<T>): Promise<T | undefined> {
		this.error = null;
		try {
			return await work();
		} catch (e) {
			this.error = message(e);
			return undefined;
		}
	}

	async create(kind: 'doc' | 'folder', name: string, parent: string | null) {
		const entry = await this.run(async () => {
			const { data } = await session.api.POST('/api/v1/projects/{id}/files', {
				params: { path: { id: this.id } },
				body: { kind, name, parent_id: parent }
			});
			return data;
		});
		if (entry) {
			this.files = [...this.files, entry];
			this.open(entry.id);
		}
		return entry;
	}

	async rename(id: string, name: string) {
		await this.update(id, { name });
	}

	async move(id: string, parent: string | null) {
		await this.update(id, { parent_id: parent });
	}

	private async update(id: string, body: Schema<'UpdateEntry'>) {
		const entry = await this.run(async () => {
			const { data } = await session.api.PATCH('/api/v1/projects/{id}/files/{entry}', {
				params: { path: { id: this.id, entry: id } },
				body
			});
			return data;
		});
		if (entry) this.files = this.files.map((f) => (f.id === id ? entry : f));
	}

	async remove(id: string) {
		const ok = await this.run(async () => {
			await session.api.DELETE('/api/v1/projects/{id}/files/{entry}', {
				params: { path: { id: this.id, entry: id } }
			});
			return true;
		});
		if (!ok) return;
		await this.refreshFiles();
		this.tabs = this.tabs.filter((t) => this.files.some((f) => f.id === t));
		this.saveTabs();
		if (this.openId && !this.files.some((f) => f.id === this.openId)) {
			this.openId = this.tabs.at(-1) ?? this.project?.main_document_id ?? null;
		}
		if (this.selectedId === id) this.selectedId = null;
	}

	/** Uploads files: text files become documents, others binary files. */
	async upload(list: FileList | File[], parent: string | null) {
		for (const file of Array.from(list)) {
			await this.run(async () => {
				if (isTextName(file.name) && file.size < 2 * 1024 * 1024) {
					const { data } = await session.api.POST('/api/v1/projects/{id}/files', {
						params: { path: { id: this.id } },
						body: { kind: 'doc', name: file.name, parent_id: parent, content: await file.text() }
					});
					if (data) this.files = [...this.files, data];
					return;
				}
				const { data: ticket } = await session.api.POST('/api/v1/projects/{id}/uploads', {
					params: { path: { id: this.id } },
					body: {
						name: file.name,
						parent_id: parent,
						size: file.size,
						sha256: await sha256Hex(file),
						replace: true
					}
				});
				if (!ticket) throw new Error('the server refused the upload');
				if (ticket.request) await sendPresigned(ticket.request, file);
				await session.api.POST('/api/v1/projects/{id}/uploads/{upload}/confirm', {
					params: { path: { id: this.id, upload: ticket.upload_id } }
				});
			});
		}
		await this.refreshFiles();
	}

	/** Waits until the server has every keystroke of this tab. */
	async flush() {
		if (this.provider && this.status === 'connected') await this.provider.save();
	}

	// --- compiles --------------------------------------------------------------------

	async startCompile(options: { clean?: boolean; auto?: boolean } = {}) {
		if (this.compiling && options.auto) return;
		this.compiling = true;
		// Make sure the server has every keystroke before it builds.
		if (this.provider && this.status === 'connected') await this.provider.save();
		const info = await this.run(async () => {
			const { data } = await session.api.POST('/api/v1/projects/{id}/compile', {
				params: { path: { id: this.id } },
				body: { clean: options.clean ?? false, auto: options.auto ?? false }
			});
			return data;
		});
		if (!info) {
			this.compiling = false;
			return;
		}
		this.setCompile(info);
		this.poll(info.id, 1000);
	}

	async stopCompile() {
		await this.run(() =>
			session.api.POST('/api/v1/projects/{id}/compile/stop', { params: { path: { id: this.id } } })
		);
	}

	private setCompile(info: CompileInfo) {
		this.compile = info;
		const done = FINISHED.has(info.status);
		this.compiling = !done;
		if (done && info.outputs.pdf) this.shown = info;
	}

	private async onCompileEvent(compileId: string) {
		const { data } = await session.api
			.GET('/api/v1/projects/{id}/compiles/{compile}', {
				params: { path: { id: this.id, compile: compileId } }
			})
			.catch(() => ({ data: undefined }));
		// Trial compiles build the assistant's working copy, not the project.
		if (data && !data.trial && (!this.compile || data.queued_at >= this.compile.queued_at)) {
			this.setCompile(data);
		}
	}

	/** Socket events are the fast path; polling covers a dropped socket. */
	private poll(compileId: string, delay: number) {
		if (this.pollTimer) clearTimeout(this.pollTimer);
		this.pollTimer = setTimeout(async () => {
			if (this.compile?.id !== compileId || !this.compiling) return;
			await this.onCompileEvent(compileId);
			if (this.compiling) this.poll(compileId, Math.min(delay * 1.5, 5000));
		}, delay);
	}

	// --- SyncTeX ---------------------------------------------------------------------

	/** Source → PDF: highlights the boxes typeset from `line` of the open file. */
	async forwardSync(line: number) {
		const compile = this.shown;
		const path = this.openId ? this.pathOf(this.openId) : null;
		if (!compile || !path || !compile.outputs.synctex) return;
		const data = await this.run(async () => {
			const { data } = await session.api.GET(
				'/api/v1/projects/{id}/compiles/{compile}/synctex/forward',
				{ params: { path: { id: this.id, compile: compile.id }, query: { file: path, line } } }
			);
			return data;
		});
		this.highlight = data?.rects ?? [];
	}

	/** PDF → source: opens the file and line typeset at a point of a page. */
	async inverseSync(page: number, x: number, y: number) {
		const compile = this.shown;
		if (!compile || !compile.outputs.synctex) return;
		const data = await this.run(async () => {
			const { data } = await session.api.GET(
				'/api/v1/projects/{id}/compiles/{compile}/synctex/inverse',
				{ params: { path: { id: this.id, compile: compile.id }, query: { page, x, y } } }
			);
			return data;
		});
		if (data) this.revealPath(data.file, data.line);
	}
}
