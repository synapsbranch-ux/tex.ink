import 'fake-indexeddb/auto';

import { EditorState } from '@codemirror/state';
import { EditorView } from '@codemirror/view';
import * as decoding from 'lib0/decoding';
import * as encoding from 'lib0/encoding';
import { afterEach, describe, expect, it, vi } from 'vitest';
import * as awarenessProtocol from 'y-protocols/awareness';
import * as syncProtocol from 'y-protocols/sync';
import * as Y from 'yjs';

import {
	clearOffline,
	collabExtension,
	CollabProvider,
	follow,
	peers,
	persistOffline,
	setActiveFile,
	setPresence,
	type SocketLike,
	TokenRefused
} from './index';

/** An in-memory stand-in for the Rust server's /collab, speaking the same frames. */
class FakeServer {
	doc = new Y.Doc();
	awareness = new awarenessProtocol.Awareness(this.doc);
	sockets = new Set<FakeSocket>();
	urls: string[] = [];
	readOnly = false;

	constructor() {
		this.awareness.setLocalState(null);
		this.doc.on('update', (update: Uint8Array, origin: unknown) => {
			const e = encoding.createEncoder();
			encoding.writeVarUint(e, 0);
			syncProtocol.writeUpdate(e, update);
			const bytes = encoding.toUint8Array(e);
			for (const s of this.sockets) if (s !== origin) s.deliver(bytes);
		});
		this.awareness.on(
			'update',
			({ added, updated, removed }: Record<string, number[]>, origin: unknown) => {
				const changed = [...(added ?? []), ...(updated ?? []), ...(removed ?? [])];
				const e = encoding.createEncoder();
				encoding.writeVarUint(e, 1);
				encoding.writeVarUint8Array(
					e,
					awarenessProtocol.encodeAwarenessUpdate(this.awareness, changed)
				);
				const bytes = encoding.toUint8Array(e);
				for (const s of this.sockets) if (s !== origin) s.deliver(bytes);
			}
		);
	}

	create = (url: string): SocketLike => {
		this.urls.push(url);
		const socket = new FakeSocket(this);
		queueMicrotask(() => socket.open());
		return socket;
	};

	event(socket: FakeSocket, value: object) {
		const e = encoding.createEncoder();
		encoding.writeVarUint(e, 100);
		encoding.writeVarUint8Array(e, new TextEncoder().encode(JSON.stringify(value)));
		socket.deliver(encoding.toUint8Array(e));
	}

	receive(socket: FakeSocket, data: Uint8Array) {
		const d = decoding.createDecoder(data);
		const tag = decoding.readVarUint(d);
		if (tag === 0) {
			const reply = encoding.createEncoder();
			encoding.writeVarUint(reply, 0);
			syncProtocol.readSyncMessage(d, reply, this.doc, socket);
			if (encoding.length(reply) > 1) socket.deliver(encoding.toUint8Array(reply));
		} else if (tag === 1) {
			awarenessProtocol.applyAwarenessUpdate(this.awareness, decoding.readVarUint8Array(d), socket);
		} else if (tag === 100) {
			const ev = JSON.parse(new TextDecoder().decode(decoding.readVarUint8Array(d)));
			if (ev.type === 'save') this.event(socket, { type: 'saved', id: ev.id, ok: true });
		}
	}

	/** Server-side close, as on restart (1012) or revocation (4403). */
	closeAll(code: number) {
		for (const s of [...this.sockets]) s.serverClose(code);
	}
}

class FakeSocket implements SocketLike {
	binaryType = 'blob';
	readyState = 0;
	onopen: SocketLike['onopen'] = null;
	onclose: SocketLike['onclose'] = null;
	onerror: SocketLike['onerror'] = null;
	onmessage: SocketLike['onmessage'] = null;

	constructor(private server: FakeServer) {}

	open() {
		if (this.readyState !== 0) return;
		this.readyState = 1;
		this.server.sockets.add(this);
		this.onopen?.({});
		this.server.event(this, {
			type: 'hello',
			user_id: 'u',
			project_id: 'p',
			role: this.server.readOnly ? 'viewer' : 'editor',
			read_only: this.server.readOnly
		});
		const e = encoding.createEncoder();
		encoding.writeVarUint(e, 0);
		syncProtocol.writeSyncStep1(e, this.server.doc);
		this.deliver(encoding.toUint8Array(e));
	}

	deliver(bytes: Uint8Array) {
		if (this.readyState !== 1) return;
		const copy = bytes.slice().buffer;
		queueMicrotask(() => this.onmessage?.({ data: copy }));
	}

	send(data: Uint8Array) {
		if (this.readyState !== 1) throw new Error('not open');
		this.server.receive(this, data);
	}

	close() {
		this.serverClose(1000);
	}

	serverClose(code: number) {
		if (this.readyState === 3) return;
		this.readyState = 3;
		this.server.sockets.delete(this);
		this.onclose?.({ code, reason: '' });
	}
}

const providers: CollabProvider[] = [];
afterEach(() => {
	providers.splice(0).forEach((p) => p.destroy());
	vi.useRealTimers();
});

function client(
	server: FakeServer,
	extra: Partial<ConstructorParameters<typeof CollabProvider>[0]> = {}
) {
	const p = new CollabProvider({
		url: 'ws://test/collab',
		fetchToken: async () => ({ token: 't0k' }),
		createSocket: server.create,
		minDelay: 10,
		maxDelay: 80,
		random: () => 0,
		online: () => true,
		...extra
	});
	providers.push(p);
	return p;
}

const until = async (check: () => boolean, ms = 2000) => {
	const end = Date.now() + ms;
	while (!check()) {
		if (Date.now() > end) throw new Error('timed out');
		await new Promise((r) => setTimeout(r, 5));
	}
};

describe('CollabProvider', () => {
	it('connects, syncs both ways and reports status', async () => {
		const server = new FakeServer();
		server.doc.getText('doc:f1').insert(0, 'hello');
		const a = client(server);
		const statuses: string[] = [];
		a.onStatus((s) => statuses.push(s));
		await until(() => a.status === 'connected');
		expect(server.urls[0]).toBe('ws://test/collab?token=t0k');
		expect(a.text('f1').toString()).toBe('hello');
		expect(a.readOnly).toBe(false);
		a.text('f1').insert(5, ' world');
		expect(server.doc.getText('doc:f1').toString()).toBe('hello world');

		const b = client(server);
		await until(() => b.synced);
		expect(b.text('f1').toString()).toBe('hello world');
		b.text('f1').insert(0, '>');
		await until(() => a.text('f1').toString() === '>hello world');
		expect(statuses).toEqual(['connected']);
	});

	it('confirms saves', async () => {
		const server = new FakeServer();
		const a = client(server);
		await until(() => a.status === 'connected');
		a.text('f').insert(0, 'x');
		await expect(a.save()).resolves.toBe(true);
	});

	it('keeps offline edits and uploads them after a reconnect', async () => {
		const server = new FakeServer();
		const a = client(server);
		await until(() => a.status === 'connected');
		server.closeAll(1012);
		expect(a.status).toBe('reconnecting');
		expect(await a.save()).toBe(false);
		a.text('f').insert(0, 'typed while away');
		expect(server.doc.getText('doc:f').toString()).toBe('');
		await until(() => a.status === 'connected');
		await until(() => server.doc.getText('doc:f').toString() === 'typed while away');
		expect(server.urls.length).toBe(2);
	});

	it('backs off exponentially when the token route fails', async () => {
		vi.useFakeTimers();
		const server = new FakeServer();
		let calls = 0;
		const a = client(server, {
			fetchToken: async () => {
				calls++;
				if (calls < 4) throw new Error('network');
				return { token: 'ok' };
			}
		});
		await vi.advanceTimersByTimeAsync(0);
		expect(calls).toBe(1);
		// Delays with random()=0 are base/2: 5, 10, 20 ms.
		await vi.advanceTimersByTimeAsync(5);
		expect(calls).toBe(2);
		await vi.advanceTimersByTimeAsync(9);
		expect(calls).toBe(2);
		await vi.advanceTimersByTimeAsync(1);
		expect(calls).toBe(3);
		await vi.advanceTimersByTimeAsync(20);
		expect(calls).toBe(4);
		await vi.advanceTimersByTimeAsync(1);
		expect(a.status).toBe('connected');
	});

	it('stops for good when access is revoked', async () => {
		const server = new FakeServer();
		const a = client(server);
		await until(() => a.status === 'connected');
		server.closeAll(4403);
		expect(a.status).toBe('revoked');
		await new Promise((r) => setTimeout(r, 50));
		expect(server.urls.length).toBe(1);

		const b = client(server, {
			fetchToken: async () => {
				throw new TokenRefused('not a member');
			}
		});
		await until(() => b.status === 'revoked');
		expect(b.reason).toBe('not a member');
	});

	it('asks for a reload on 4400 and waits while offline', async () => {
		const server = new FakeServer();
		const a = client(server);
		await until(() => a.status === 'connected');
		server.closeAll(4400);
		expect(a.status).toBe('reload');

		let online = false;
		const b = client(server, { online: () => online });
		await until(() => b.status === 'offline');
		online = true;
		window.dispatchEvent(new Event('online'));
		await until(() => b.status === 'connected');
	});

	it('follows role changes', async () => {
		const server = new FakeServer();
		server.readOnly = true;
		const a = client(server);
		await until(() => a.status === 'connected');
		expect(a.readOnly).toBe(true);
		const [socket] = [...server.sockets];
		if (socket) server.event(socket, { type: 'role', role: 'editor', read_only: false });
		await until(() => !a.readOnly);
	});
});

describe('presence', () => {
	it('lists peers with their file and cursor, and follows one', async () => {
		const server = new FakeServer();
		const a = client(server);
		const b = client(server);
		await until(() => a.synced && b.synced);
		b.text('f2').insert(0, 'abcdef');
		setPresence(a, { name: 'Ada', color: '#123456', id: 'u1' }, 'f1');
		setPresence(b, { name: 'Bo', color: '#654321', id: 'u2' }, 'f2');
		await until(() => peers(a).length === 1 && peers(b).length === 1);
		expect(peers(a)[0]).toMatchObject({ user: { name: 'Bo' }, file: 'f2', cursor: null });

		const jumps: unknown[] = [];
		const stop = follow(a, b.doc.clientID, (t) => jumps.push(t));
		const text = b.text('f2');
		const rel = Y.createRelativePositionFromTypeIndex(text, 3);
		b.awareness.setLocalStateField('cursor', {
			anchor: Y.relativePositionToJSON(rel),
			head: Y.relativePositionToJSON(rel)
		});
		await until(() => a.text('f2').length === 6 && jumps.length === 2);
		expect(jumps).toEqual([
			{ file: 'f2', cursor: null },
			{ file: 'f2', cursor: 3 }
		]);
		setActiveFile(b, 'f3');
		await until(() => jumps.length === 3);
		stop();
	});

	it('binds a CodeMirror editor to a file', async () => {
		const server = new FakeServer();
		server.doc.getText('doc:main').insert(0, '\\section{A}');
		const a = client(server);
		await until(() => a.synced);
		const view = new EditorView({
			state: EditorState.create({
				doc: a.text('main').toString(),
				extensions: [collabExtension(a, 'main')]
			}),
			parent: document.body
		});
		view.dispatch({ changes: { from: 0, insert: '% hi\n' } });
		await until(() => server.doc.getText('doc:main').toString() === '% hi\n\\section{A}');
		server.doc.getText('doc:main').insert(server.doc.getText('doc:main').length, '\nB');
		await until(() => view.state.doc.toString() === '% hi\n\\section{A}\nB');
		view.destroy();
	});
});

describe('offline buffer', () => {
	it('restores a document from IndexedDB and clears it on sign-out', async () => {
		const doc = new Y.Doc();
		const buffer = persistOffline(doc, 'u1', 'p1');
		await buffer.ready;
		doc.getText('doc:f').insert(0, 'kept');
		await new Promise((r) => setTimeout(r, 50));
		await buffer.destroy();

		const again = new Y.Doc();
		const restored = persistOffline(again, 'u1', 'p1');
		await restored.ready;
		expect(again.getText('doc:f').toString()).toBe('kept');
		await restored.destroy();

		await clearOffline();
		const fresh = new Y.Doc();
		const cleared = persistOffline(fresh, 'u1', 'p1');
		await cleared.ready;
		expect(fresh.getText('doc:f').toString()).toBe('');
		await cleared.destroy();
	});
});
