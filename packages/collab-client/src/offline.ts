// Offline buffer: keeps the project document in IndexedDB so edits made without a
// connection survive a reload and upload when the socket is back. Keyed by user and
// project; cleared on sign-out so another account on the browser cannot read it.
import { clearDocument, IndexeddbPersistence } from 'y-indexeddb';
import type * as Y from 'yjs';

const PREFIX = 'texink:';

export function offlineKey(userId: string, projectId: string): string {
	return `${PREFIX}${userId}:${projectId}`;
}

export interface OfflineBuffer {
	/** Resolves once the stored state is loaded into the document. */
	ready: Promise<void>;
	destroy(): Promise<void>;
}

export function persistOffline(doc: Y.Doc, userId: string, projectId: string): OfflineBuffer {
	const persistence = new IndexeddbPersistence(offlineKey(userId, projectId), doc);
	return {
		ready: persistence.whenSynced.then(() => undefined),
		destroy: () => persistence.destroy()
	};
}

/** Deletes every stored TexInk document of this browser (call on sign-out). */
export async function clearOffline(): Promise<void> {
	if (typeof indexedDB === 'undefined' || !indexedDB.databases) return;
	const dbs = await indexedDB.databases();
	await Promise.all(
		dbs
			.map((d) => d.name)
			.filter((n): n is string => !!n && n.startsWith(PREFIX))
			.map((n) => clearDocument(n))
	);
}

/** Deletes the stored copy of one project (after it was deleted or the user left). */
export function clearOfflineProject(userId: string, projectId: string): Promise<void> {
	return clearDocument(offlineKey(userId, projectId)) as Promise<void>;
}
