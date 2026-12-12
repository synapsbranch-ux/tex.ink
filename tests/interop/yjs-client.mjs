// A Yjs client for /collab, driven over stdin/stdout with one JSON object
// per line. It uses the same libraries as the browser editor.
//
// Commands: {"op":"connect","url":…} {"op":"disconnect"}
//           {"op":"insert","index":n,"text":…} {"op":"text"}
//           {"op":"wait","text":…} {"op":"exit"}
// Replies: one JSON line per command, plus {"event":…} for TexInk events.

import * as Y from 'yjs';
import * as syncProtocol from 'y-protocols/sync';
import * as awarenessProtocol from 'y-protocols/awareness';
import * as encoding from 'lib0/encoding';
import * as decoding from 'lib0/decoding';
import readline from 'node:readline';

const MSG_SYNC = 0;
const MSG_AWARENESS = 1;
const MSG_EVENT = 100;

const textName = process.argv[2];
const doc = new Y.Doc();
const text = doc.getText(textName);
const awareness = new awarenessProtocol.Awareness(doc);
awareness.setLocalState({ name: 'Yjs client' });

let socket = null;
let synced = null;
const waiters = [];

const out = (value) => process.stdout.write(JSON.stringify(value) + '\n');

const send = (encoder) => {
  if (socket && socket.readyState === WebSocket.OPEN) {
    socket.send(encoding.toUint8Array(encoder));
  }
};

doc.on('update', (update, origin) => {
  if (origin !== 'remote') {
    const encoder = encoding.createEncoder();
    encoding.writeVarUint(encoder, MSG_SYNC);
    syncProtocol.writeUpdate(encoder, update);
    send(encoder);
  }
  checkWaiters();
});

const checkWaiters = () => {
  for (let i = waiters.length - 1; i >= 0; i--) {
    if (text.toString() === waiters[i].text) {
      waiters[i].resolve();
      waiters.splice(i, 1);
    }
  }
};

const connect = (url) =>
  new Promise((resolve, reject) => {
    synced = resolve;
    socket = new WebSocket(url);
    socket.binaryType = 'arraybuffer';
    socket.onopen = () => {
      const encoder = encoding.createEncoder();
      encoding.writeVarUint(encoder, MSG_SYNC);
      syncProtocol.writeSyncStep1(encoder, doc);
      send(encoder);
      const presence = encoding.createEncoder();
      encoding.writeVarUint(presence, MSG_AWARENESS);
      encoding.writeVarUint8Array(
        presence,
        awarenessProtocol.encodeAwarenessUpdate(awareness, [doc.clientID]),
      );
      send(presence);
    };
    socket.onerror = () => reject(new Error('socket error'));
    socket.onclose = (event) => out({ closed: event.code });
    socket.onmessage = (message) => {
      const decoder = decoding.createDecoder(new Uint8Array(message.data));
      while (decoding.hasContent(decoder)) {
        const tag = decoding.readVarUint(decoder);
        if (tag === MSG_SYNC) {
          const encoder = encoding.createEncoder();
          encoding.writeVarUint(encoder, MSG_SYNC);
          const kind = syncProtocol.readSyncMessage(decoder, encoder, doc, 'remote');
          if (encoding.length(encoder) > 1) send(encoder);
          if (kind === syncProtocol.messageYjsSyncStep2 && synced) {
            synced();
            synced = null;
          }
        } else if (tag === MSG_AWARENESS) {
          awarenessProtocol.applyAwarenessUpdate(
            awareness,
            decoding.readVarUint8Array(decoder),
            'remote',
          );
        } else if (tag === MSG_EVENT) {
          const json = new TextDecoder().decode(decoding.readVarUint8Array(decoder));
          out({ event: JSON.parse(json) });
        } else {
          decoding.readVarUint8Array(decoder);
        }
      }
    };
  });

const lines = readline.createInterface({ input: process.stdin });
for await (const line of lines) {
  const command = JSON.parse(line);
  switch (command.op) {
    case 'connect':
      await connect(command.url);
      out({ ok: 'connected' });
      break;
    case 'disconnect':
      socket.onclose = null;
      socket.close();
      socket = null;
      out({ ok: 'disconnected' });
      break;
    case 'insert':
      text.insert(command.index, command.text);
      out({ ok: 'inserted' });
      break;
    case 'text':
      out({ text: text.toString() });
      break;
    case 'wait':
      if (text.toString() !== command.text) {
        await new Promise((resolve) => waiters.push({ text: command.text, resolve }));
      }
      out({ ok: 'matched' });
      break;
    case 'exit':
      process.exit(0);
  }
}
