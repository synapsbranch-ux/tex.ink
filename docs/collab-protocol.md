# Collaboration socket

The editor keeps one WebSocket per tab at `/collab`, on the same origin as
the app.

## Opening

1. `POST /api/v1/projects/{id}/collab-token` returns `{token, expires_at, role}`.
   The token is valid for 60 seconds and is only needed to open the socket.
2. Open `wss://<host>/collab?token=<token>`.
   - `401` means the token is missing, malformed or expired. Fetch a new one.
   - `403` means the user is not a member, is banned, or the page's origin is
     not the app's.
   - `503` means the server is restarting. Retry with backoff.

## Frames

Every frame is binary and holds one or more messages in the y-protocols
encoding (lib0 v1): `varUint tag, payload`.

| Tag | Message | Direction |
|---|---|---|
| 0 | Sync: step 1 (state vector), step 2 (update), update | both |
| 1 | Awareness update | both |
| 2 | Auth | ignored |
| 3 | Awareness query | client to server |
| 100 | TexInk event: `varUint8Array` holding a JSON object with `type` | both |

The project is one Yjs document. Each text file is the shared text
`doc:<file id>`; bind CodeMirror to `ydoc.getText("doc:" + fileId)`.

On open the server sends a `hello` event, its sync step 1 and the current
presence. The client sends its own step 1 and answers the server's step 1
with step 2, which uploads edits made while offline.

## Events

| `type` | Fields | Meaning |
|---|---|---|
| `hello` | `user_id`, `project_id`, `role`, `read_only` | First message on every socket. |
| `role` | `role`, `read_only` | The member's role changed while connected. |
| `error` | `code`, `message` | A request was refused; the socket stays open. Viewers and reviewers get `forbidden` once when they try to edit text. |
| `saved` | `id`, `ok` | Answer to the client's `save` with the same `id`. With `ok: true`, every edit this socket sent before `save` is stored. |
| `compile` | `compile_id`, `state` | A compile of the project changed state: `queued`, `running`, `succeeded`, `failed`, `timed_out`, `stopped`, `errored` or `replaced`. Fetch `GET /api/v1/projects/{id}/compiles/{compile_id}` for results. |

The client sends one event:

| `type` | Fields | Meaning |
|---|---|---|
| `save` | `id` (integer) | Store this socket's edits now. Send it before `POST /api/v1/projects/{id}/compile` and wait for `saved`, so the compile includes the latest keystrokes. |

Later items add chat, comment and notification events on the same
tag.

## Presence

Awareness works as in y-protocols. The server relays a socket's states to
everyone else and removes them when the socket closes. A socket may claim up
to 4 client ids, cannot overwrite ids another socket owns, and each state is
at most 16 KiB. Put a display name in presence, never an email address.

## Several servers

Any server can accept the socket. If another server owns the live
document, the socket is relayed there transparently; the client sees no
difference. When the owner restarts or hands the document over, sockets
close with 1012 or 1013 and the next connection reaches the new owner.

## Close codes

| Code | Meaning | Client action |
|---|---|---|
| 1012 | Server restarting | Reconnect with a new token. |
| 1013 | Document unloading or unavailable | Reconnect with a new token. |
| 4400 | Undecodable message or update | Reload the document. |
| 4403 | Access revoked (removed, banned, project deleted) | Do not reconnect; show the reason. |
| 4408 | Too slow to keep up | Reconnect. |

The server pings every 25 seconds and closes a socket that has been silent
for 75 seconds. Frames are limited to 16 MiB.
