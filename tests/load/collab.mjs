// A Yjs client for /collab, the same protocol and libraries as the editor.

import * as Y from 'yjs';
import * as syncProtocol from 'y-protocols/sync';
import * as encoding from 'lib0/encoding';
import * as decoding from 'lib0/decoding';

const MSG_SYNC = 0;

export class CollabClient {
	constructor(docId) {
		this.doc = new Y.Doc();
		this.text = this.doc.getText(`doc:${docId}`);
		this.socket = null;
		this.doc.on('update', (update, origin) => {
			if (origin === 'remote' || !this.socket || this.socket.readyState !== WebSocket.OPEN)
				return;
			const e = encoding.createEncoder();
			encoding.writeVarUint(e, MSG_SYNC);
			syncProtocol.writeUpdate(e, update);
			this.socket.send(encoding.toUint8Array(e));
		});
	}

	connect(url) {
		return new Promise((resolve, reject) => {
			let synced = false;
			this.socket = new WebSocket(url);
			this.socket.binaryType = 'arraybuffer';
			this.socket.onopen = () => {
				const e = encoding.createEncoder();
				encoding.writeVarUint(e, MSG_SYNC);
				syncProtocol.writeSyncStep1(e, this.doc);
				this.socket.send(encoding.toUint8Array(e));
			};
			this.socket.onerror = () => reject(new Error('socket error'));
			this.socket.onmessage = (message) => {
				const decoder = decoding.createDecoder(new Uint8Array(message.data));
				while (decoding.hasContent(decoder)) {
					const tag = decoding.readVarUint(decoder);
					if (tag !== MSG_SYNC) {
						decoding.readVarUint8Array(decoder);
						continue;
					}
					const e = encoding.createEncoder();
					encoding.writeVarUint(e, MSG_SYNC);
					const kind = syncProtocol.readSyncMessage(decoder, e, this.doc, 'remote');
					if (encoding.length(e) > 1) this.socket.send(encoding.toUint8Array(e));
					if (kind === syncProtocol.messageYjsSyncStep2 && !synced) {
						synced = true;
						resolve();
					}
				}
			};
		});
	}

	close() {
		this.socket?.close();
	}
}
