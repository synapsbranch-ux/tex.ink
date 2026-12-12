// Presence: who is in the project, which file they have open, where their cursor
// is, and follow mode (jump to wherever a collaborator is typing).
import type { Extension } from '@codemirror/state';
import { yCollab } from 'y-codemirror.next';
import * as Y from 'yjs';

import type { CollabProvider } from './provider';

const COLORS = [
	'#e5484d',
	'#f76b15',
	'#ffc53d',
	'#46a758',
	'#12a594',
	'#0090ff',
	'#3e63dd',
	'#8e4ec6',
	'#d6409f',
	'#ad7f58'
];

/** A stable color for a user id. */
export function colorFor(userId: string): string {
	let h = 0;
	for (let i = 0; i < userId.length; i++) h = (h * 31 + userId.charCodeAt(i)) >>> 0;
	return COLORS[h % COLORS.length] ?? '#0090ff';
}

export interface PresenceUser {
	/** Display name only; never put an email address in presence. */
	name: string;
	color: string;
	/** The account id, so several tabs of one person can be grouped. */
	id?: string;
}

export interface Peer {
	clientId: number;
	user: PresenceUser;
	/** The file the peer has open, if any. */
	file: string | null;
	/** The peer's cursor in that file, as a character index. */
	cursor: number | null;
}

/** Sets who we are and which file we look at. */
export function setPresence(provider: CollabProvider, user: PresenceUser, file: string | null) {
	provider.awareness.setLocalStateField('user', {
		name: user.name.slice(0, 80),
		color: user.color,
		colorLight: `${user.color}33`,
		id: user.id
	});
	provider.awareness.setLocalStateField('file', file);
}

export function setActiveFile(provider: CollabProvider, file: string | null) {
	provider.awareness.setLocalStateField('file', file);
	if (file === null) provider.awareness.setLocalStateField('cursor', null);
}

function cursorIndex(provider: CollabProvider, state: Record<string, unknown>): number | null {
	const cursor = state.cursor as { head?: unknown } | null | undefined;
	if (!cursor?.head) return null;
	try {
		const pos = Y.createAbsolutePositionFromRelativePosition(
			Y.createRelativePositionFromJSON(cursor.head),
			provider.doc
		);
		return pos ? pos.index : null;
	} catch {
		return null;
	}
}

/** Everyone else in the project right now. */
export function peers(provider: CollabProvider): Peer[] {
	const out: Peer[] = [];
	provider.awareness.getStates().forEach((raw, clientId) => {
		if (clientId === provider.doc.clientID) return;
		const state = raw as Record<string, unknown>;
		const user = state.user as PresenceUser | undefined;
		if (!user?.name) return;
		out.push({
			clientId,
			user: { name: String(user.name), color: String(user.color ?? '#0090ff'), id: user.id },
			file: typeof state.file === 'string' ? state.file : null,
			cursor: cursorIndex(provider, state)
		});
	});
	return out.sort((a, b) => a.user.name.localeCompare(b.user.name) || a.clientId - b.clientId);
}

/** Calls `listener` whenever the set of peers or their positions change. */
export function onPeers(provider: CollabProvider, listener: (peers: Peer[]) => void): () => void {
	const handler = () => listener(peers(provider));
	provider.awareness.on('change', handler);
	return () => provider.awareness.off('change', handler);
}

/**
 * Follow mode: calls `jump` with the followed peer's file and cursor each time they
 * move, until the returned function is called or the peer leaves (`jump(null)`).
 */
export function follow(
	provider: CollabProvider,
	clientId: number,
	jump: (target: { file: string; cursor: number | null } | null) => void
): () => void {
	let last = '';
	const handler = () => {
		const peer = peers(provider).find((p) => p.clientId === clientId);
		if (!peer) {
			stop();
			jump(null);
			return;
		}
		if (!peer.file) return;
		const key = `${peer.file}:${peer.cursor}`;
		if (key === last) return;
		last = key;
		jump({ file: peer.file, cursor: peer.cursor });
	};
	const stop = () => provider.awareness.off('change', handler);
	provider.awareness.on('change', handler);
	handler();
	return stop;
}

/**
 * CodeMirror extension binding an editor to one file of the project: live text,
 * collaborators' cursors and selections, and an undo history of our own edits only.
 */
export function collabExtension(provider: CollabProvider, fileId: string): Extension {
	const text = provider.text(fileId);
	const undoManager = new Y.UndoManager(text);
	return yCollab(text, provider.awareness, { undoManager });
}
