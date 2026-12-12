// The browser side of TexInk's /collab socket (see docs/collab-protocol.md): one
// Yjs document per project, synced over a WebSocket with the y-protocols
// encoding, plus TexInk events on tag 100. Reconnects with backoff and a fresh
// token, and keeps unsent edits in the document so they upload on reconnect.
import * as decoding from 'lib0/decoding';
import * as encoding from 'lib0/encoding';
import * as awarenessProtocol from 'y-protocols/awareness';
import * as syncProtocol from 'y-protocols/sync';
import * as Y from 'yjs';

const MSG_SYNC = 0;
const MSG_AWARENESS = 1;
const MSG_QUERY_AWARENESS = 3;
const MSG_EVENT = 100;

/** Where the connection stands, for the connection banner. */
export type ConnectionStatus =
	| 'connecting'
	| 'connected'
	| 'reconnecting'
	| 'offline'
	/** Access was revoked (4403) or the token request was refused: do not retry. */
	| 'revoked'
	/** The server could not read our data (4400): the page must reload the document. */
	| 'reload';

export interface CollabToken {
	token: string;
}

export interface ServerEvent {
	type: string;
	[key: string]: unknown;
}

export interface HelloEvent extends ServerEvent {
	type: 'hello';
	user_id: string;
	project_id: string;
	role: string;
	read_only: boolean;
}

/** The minimal WebSocket surface the provider uses (the DOM one, or a test double). */
export interface SocketLike {
	binaryType: string;
	readyState: number;
	onopen: ((ev: unknown) => void) | null;
	onclose: ((ev: { code: number; reason: string }) => void) | null;
	onerror: ((ev: unknown) => void) | null;
	onmessage: ((ev: { data: unknown }) => void) | null;
	send(data: Uint8Array): void;
	close(code?: number, reason?: string): void;
}

export interface CollabOptions {
	/** Absolute ws:// or wss:// URL of `/collab`, without the token. */
	url: string;
	/** Fetches a socket token (`POST /projects/{id}/collab-token`). Throwing `TokenRefused` stops retries. */
	fetchToken: () => Promise<CollabToken>;
	doc?: Y.Doc;
	createSocket?: (url: string) => SocketLike;
	/** Backoff bounds in ms. */
	minDelay?: number;
	maxDelay?: number;
	/** Random in [0, 1); injected for tests. */
	random?: () => number;
	/** Reports whether the browser is online; reconnects wait while it is not. */
	online?: () => boolean;
}

/** Throw from `fetchToken` when the server refused for good (401/403/404 on the token route). */
export class TokenRefused extends Error {}

type Listener<T> = (value: T) => void;

const OPEN = 1;

export class CollabProvider {
	readonly doc: Y.Doc;
	readonly awareness: awarenessProtocol.Awareness;
	status: ConnectionStatus = 'connecting';
	/** Set after the server's `hello`. */
	hello: HelloEvent | null = null;
	/** True once the first sync with the server finished on the current socket. */
	synced = false;
	/** Why the provider stopped, for `revoked` and `reload`. */
	reason = '';

	private socket: SocketLike | null = null;
	private attempts = 0;
	private timer: ReturnType<typeof setTimeout> | null = null;
	private destroyed = false;
	private saveId = 0;
	private readonly pendingSaves = new Map<number, (ok: boolean) => void>();
	private readonly statusListeners = new Set<Listener<ConnectionStatus>>();
	private readonly eventListeners = new Set<Listener<ServerEvent>>();
	private readonly syncListeners = new Set<Listener<boolean>>();
	private readonly opts: Required<Omit<CollabOptions, 'doc'>>;

	constructor(options: CollabOptions) {
		this.doc = options.doc ?? new Y.Doc();
		this.awareness = new awarenessProtocol.Awareness(this.doc);
		this.opts = {
			url: options.url,
			fetchToken: options.fetchToken,
			createSocket: options.createSocket ?? ((url) => new WebSocket(url) as unknown as SocketLike),
			minDelay: options.minDelay ?? 500,
			maxDelay: options.maxDelay ?? 30_000,
			random: options.random ?? Math.random,
			online: options.online ?? (() => typeof navigator === 'undefined' || navigator.onLine)
		};
		this.doc.on('update', this.onDocUpdate);
		this.awareness.on('update', this.onAwarenessUpdate);
		if (typeof window !== 'undefined') {
			window.addEventListener('online', this.onOnline);
			window.addEventListener('beforeunload', this.onUnload);
		}
		void this.connect();
	}

	/** The shared text of a file: bind the editor to it. */
	text(fileId: string): Y.Text {
		return this.doc.getText(`doc:${fileId}`);
	}

	/** True when this member may not edit text (viewer, reviewer) or the socket is not live. */
	get readOnly(): boolean {
		return this.hello?.read_only ?? true;
	}

	onStatus(listener: Listener<ConnectionStatus>): () => void {
		this.statusListeners.add(listener);
		return () => this.statusListeners.delete(listener);
	}

	onEvent(listener: Listener<ServerEvent>): () => void {
		this.eventListeners.add(listener);
		return () => this.eventListeners.delete(listener);
	}

	onSynced(listener: Listener<boolean>): () => void {
		this.syncListeners.add(listener);
		return () => this.syncListeners.delete(listener);
	}

	/**
	 * Asks the server to store this socket's edits now; resolves true once every edit
	 * sent before the call is in the database. Send before starting a compile.
	 */
	save(timeoutMs = 10_000): Promise<boolean> {
		if (!this.socket || this.socket.readyState !== OPEN || !this.synced) {
			return Promise.resolve(false);
		}
		const id = ++this.saveId;
		return new Promise((resolve) => {
			const timer = setTimeout(() => {
				this.pendingSaves.delete(id);
				resolve(false);
			}, timeoutMs);
			this.pendingSaves.set(id, (ok) => {
				clearTimeout(timer);
				resolve(ok);
			});
			this.sendEvent({ type: 'save', id });
		});
	}

	/** Sends a TexInk event (tag 100). */
	sendEvent(event: ServerEvent): void {
		const encoder = encoding.createEncoder();
		encoding.writeVarUint(encoder, MSG_EVENT);
		encoding.writeVarUint8Array(encoder, new TextEncoder().encode(JSON.stringify(event)));
		this.send(encoder);
	}

	/** Drops the socket and reconnects at once (e.g. after the user clicks "Retry"). */
	reconnect(): void {
		if (this.destroyed || this.status === 'revoked') return;
		this.attempts = 0;
		this.closeSocket();
		void this.connect();
	}

	destroy(): void {
		if (this.destroyed) return;
		this.destroyed = true;
		if (this.timer) clearTimeout(this.timer);
		awarenessProtocol.removeAwarenessStates(this.awareness, [this.doc.clientID], 'local');
		this.closeSocket();
		this.doc.off('update', this.onDocUpdate);
		this.awareness.off('update', this.onAwarenessUpdate);
		this.awareness.destroy();
		if (typeof window !== 'undefined') {
			window.removeEventListener('online', this.onOnline);
			window.removeEventListener('beforeunload', this.onUnload);
		}
		for (const resolve of this.pendingSaves.values()) resolve(false);
		this.pendingSaves.clear();
	}

	// --- internals -----------------------------------------------------------------

	private setStatus(status: ConnectionStatus) {
		if (this.status === status) return;
		this.status = status;
		for (const l of this.statusListeners) l(status);
	}

	private setSynced(synced: boolean) {
		if (this.synced === synced) return;
		this.synced = synced;
		for (const l of this.syncListeners) l(synced);
	}

	private async connect() {
		if (this.destroyed) return;
		if (!this.opts.online()) {
			this.setStatus('offline');
			return;
		}
		this.setStatus(this.attempts === 0 && !this.hello ? 'connecting' : 'reconnecting');
		let token: CollabToken;
		try {
			token = await this.opts.fetchToken();
		} catch (err) {
			if (err instanceof TokenRefused) {
				this.stop('revoked', err.message);
			} else {
				this.scheduleReconnect();
			}
			return;
		}
		if (this.destroyed) return;
		const sep = this.opts.url.includes('?') ? '&' : '?';
		const socket = this.opts.createSocket(
			`${this.opts.url}${sep}token=${encodeURIComponent(token.token)}`
		);
		socket.binaryType = 'arraybuffer';
		this.socket = socket;
		socket.onopen = () => {
			if (this.socket !== socket) return;
			this.attempts = 0;
			// Our step 1; the server answers with what we lack.
			const encoder = encoding.createEncoder();
			encoding.writeVarUint(encoder, MSG_SYNC);
			syncProtocol.writeSyncStep1(encoder, this.doc);
			this.send(encoder);
			if (this.awareness.getLocalState() !== null) {
				const aw = encoding.createEncoder();
				encoding.writeVarUint(aw, MSG_AWARENESS);
				encoding.writeVarUint8Array(
					aw,
					awarenessProtocol.encodeAwarenessUpdate(this.awareness, [this.doc.clientID])
				);
				this.send(aw);
			}
		};
		socket.onmessage = (ev) => {
			if (this.socket !== socket) return;
			const data =
				ev.data instanceof ArrayBuffer ? new Uint8Array(ev.data) : (ev.data as Uint8Array);
			this.onMessage(data);
		};
		socket.onerror = () => {
			// onclose follows and decides what to do.
		};
		socket.onclose = (ev) => {
			if (this.socket !== socket) return;
			this.socket = null;
			this.onClosed(ev.code, ev.reason);
		};
	}

	private onClosed(code: number, reason: string) {
		this.setSynced(false);
		for (const resolve of this.pendingSaves.values()) resolve(false);
		this.pendingSaves.clear();
		// Others' cursors are stale once we are disconnected.
		const others = [...this.awareness.getStates().keys()].filter((c) => c !== this.doc.clientID);
		awarenessProtocol.removeAwarenessStates(this.awareness, others, 'connection');
		if (this.destroyed) return;
		if (code === 4403) return this.stop('revoked', reason || 'Access to this project was removed.');
		if (code === 4400) return this.stop('reload', reason || 'The document needs to be reloaded.');
		this.scheduleReconnect();
	}

	private stop(status: 'revoked' | 'reload', reason: string) {
		this.reason = reason;
		this.closeSocket();
		this.setStatus(status);
	}

	private scheduleReconnect() {
		if (this.destroyed) return;
		if (!this.opts.online()) {
			this.setStatus('offline');
			return;
		}
		this.setStatus('reconnecting');
		const base = Math.min(this.opts.maxDelay, this.opts.minDelay * 2 ** this.attempts);
		// Full jitter on the upper half keeps reconnect storms apart.
		const delay = base / 2 + (base / 2) * this.opts.random();
		this.attempts++;
		this.timer = setTimeout(() => {
			this.timer = null;
			void this.connect();
		}, delay);
	}

	private closeSocket() {
		const socket = this.socket;
		this.socket = null;
		if (socket) {
			socket.onopen = socket.onmessage = socket.onclose = socket.onerror = null;
			try {
				socket.close(1000);
			} catch {
				// Already closed.
			}
		}
		this.setSynced(false);
	}

	private send(encoder: encoding.Encoder) {
		const socket = this.socket;
		if (socket && socket.readyState === OPEN) socket.send(encoding.toUint8Array(encoder));
	}

	private onMessage(data: Uint8Array) {
		const decoder = decoding.createDecoder(data);
		while (decoding.hasContent(decoder)) {
			const tag = decoding.readVarUint(decoder);
			switch (tag) {
				case MSG_SYNC: {
					const encoder = encoding.createEncoder();
					encoding.writeVarUint(encoder, MSG_SYNC);
					const kind = syncProtocol.readSyncMessage(decoder, encoder, this.doc, this);
					if (encoding.length(encoder) > 1) this.send(encoder);
					if (kind === syncProtocol.messageYjsSyncStep2) {
						this.setSynced(true);
						if (this.hello) this.setStatus('connected');
					}
					break;
				}
				case MSG_AWARENESS:
					awarenessProtocol.applyAwarenessUpdate(
						this.awareness,
						decoding.readVarUint8Array(decoder),
						this
					);
					break;
				case MSG_QUERY_AWARENESS: {
					const encoder = encoding.createEncoder();
					encoding.writeVarUint(encoder, MSG_AWARENESS);
					encoding.writeVarUint8Array(
						encoder,
						awarenessProtocol.encodeAwarenessUpdate(this.awareness, [this.doc.clientID])
					);
					this.send(encoder);
					break;
				}
				case MSG_EVENT: {
					const bytes = decoding.readVarUint8Array(decoder);
					let event: ServerEvent;
					try {
						event = JSON.parse(new TextDecoder().decode(bytes)) as ServerEvent;
					} catch {
						break;
					}
					this.onServerEvent(event);
					break;
				}
				default:
					// Auth (2) and unknown tags carry no payload we understand; stop reading.
					return;
			}
		}
	}

	private onServerEvent(event: ServerEvent) {
		if (event.type === 'hello') {
			this.hello = event as HelloEvent;
			if (this.synced) this.setStatus('connected');
		} else if (event.type === 'role' && this.hello) {
			this.hello = {
				...this.hello,
				role: String(event.role),
				read_only: Boolean(event.read_only)
			};
		} else if (event.type === 'saved') {
			const resolve = this.pendingSaves.get(Number(event.id));
			if (resolve) {
				this.pendingSaves.delete(Number(event.id));
				resolve(event.ok === true);
			}
		}
		for (const l of this.eventListeners) l(event);
	}

	private readonly onDocUpdate = (update: Uint8Array, origin: unknown) => {
		if (origin === this) return;
		const encoder = encoding.createEncoder();
		encoding.writeVarUint(encoder, MSG_SYNC);
		syncProtocol.writeUpdate(encoder, update);
		this.send(encoder);
	};

	private readonly onAwarenessUpdate = (
		{ added, updated, removed }: { added: number[]; updated: number[]; removed: number[] },
		origin: unknown
	) => {
		if (origin === this) return;
		const changed = [...added, ...updated, ...removed].filter((c) => c === this.doc.clientID);
		if (changed.length === 0) return;
		const encoder = encoding.createEncoder();
		encoding.writeVarUint(encoder, MSG_AWARENESS);
		encoding.writeVarUint8Array(
			encoder,
			awarenessProtocol.encodeAwarenessUpdate(this.awareness, changed)
		);
		this.send(encoder);
	};

	private readonly onOnline = () => {
		if (this.status === 'offline') this.reconnect();
	};

	private readonly onUnload = () => {
		awarenessProtocol.removeAwarenessStates(this.awareness, [this.doc.clientID], 'window unload');
	};
}
