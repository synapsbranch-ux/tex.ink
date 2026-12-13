# Security

This document grows with the build. It states what TexInk protects, from
whom, and how.

## Threat model

- **Documents are hostile.** Anyone can create a project and compile it.
  A LaTeX document is a program: it can try to read host files, write
  outside its project, run shell commands, reach the network, or exhaust
  CPU, memory, disk and processes.
- **Clients are untrusted.** Every API route and the collaboration socket
  check membership and role on the server, from the database, for every
  request. No route trusts an id from the client without that check.
- **Workers are expendable.** A compile worker holds no database access, no
  storage keys and no user tokens: only its worker key and the presigned
  URLs of the job it is running. Taking over a worker yields nothing that
  reaches other projects.

## Accounts and tokens

- Sign-in is Zitadel (OIDC). Access tokens are verified against Zitadel's
  keys; admin routes also require the `admin` role and multi-factor sign-in.
- Personal access tokens are stored as SHA-256 hashes, can be read-only, and
  cannot create or revoke tokens. A read-only token is refused on every
  request that is not a read (the request extractor checks it before any
  handler runs), except a compile, a print quote and a viewer collaboration
  socket.
- Admin routes are never reachable with a token, and every admin change is
  written to `admin_audit` (viewable and exportable in the admin console).
- Database backups (`texink-cli backup`) are encrypted with AES-256-GCM
  under their own key before they leave the machine, in frames whose nonces
  make a cut, reordered or altered file fail to decrypt.
- Team admins see the team's audit trail (membership, sharing, access,
  domain, company sign-in and plan changes) in the team settings, and can
  export it as CSV with spreadsheet formulas defused.
- The MCP server (`/mcp`) accepts personal access tokens only, rate limits
  each token, checks project membership on every call and the `mcp_write`
  plan feature on every write. Text edits from MCP become suggestions; they
  never change a document directly. Requests for another `Host` are refused.
- Collaboration tokens are HMAC-signed, valid 60 seconds, and bound to one
  user, one project and one role. Open sockets are downgraded or closed as
  soon as a role changes, a member is removed, an account is banned or a
  project is deleted (database triggers announce each change).

## Compile sandbox

Every compile runs `latexmk -norc` with shell escape disabled
(`-no-shell-escape`, `shell_escape=f`), `openout_any=p`, a private
temporary directory, and limits on CPU time, address space, file size,
core dumps and processes (`prlimit`). Project `latexmkrc` files are never
run, since they are Perl. The worker kills the whole build when the plan's
time limit is reached or the user stops it, and never reports a PDF left
over from an earlier build.

The worker detects the strongest isolation the host allows and reports it
to the server:

| Tier | Isolation | Used when |
|---|---|---|
| gVisor | One `runsc` sandbox per command (systrap platform, `--network=none`): the build runs on gVisor's user-space kernel, not the host's. Root is an empty read-only directory with the same read-only system mounts as the namespace tier, the project bind-mounted read-write, a private `/tmp`, UID 65534, no capabilities, `no_new_privs`, the same rlimits. The project belongs to UID 65534 only while its build runs. Containers are force-deleted when the build ends or is stopped. | `runsc` is installed, the worker runs as root and a probe sandbox starts. Chosen first by `--sandbox auto`; `--sandbox gvisor` refuses to start without it. |
| Namespaces | `bubblewrap`: new user, mount, PID, network, IPC and UTS namespaces; UID 65534; no capabilities; only `/usr`, the TeX tree and font configuration mounted read-only, the project read-write, a private `/tmp`; no network. | `bwrap` works (needs unprivileged user namespaces). |
| Plain | When the worker runs as root: a UID per running build (from 1,600,000,000 up), the project handed to that UID only while it builds and owned by root with mode 0700 otherwise, cache directories that can be crossed but not listed; a cleared environment, temporary files inside the project, the same rlimits. No network isolation. | Hosts that forbid namespaces. |

Since TeX Live 2026, `openin_any` no longer restricts reads, so the mount
layout is the read barrier: in the namespace tier a document cannot see
host files such as `/etc/hostname` (tested). The plain tier relies on file
permissions only and is the weakest; run it only where nothing else works,
on the compiler image (which removes world-read access from system files),
with `fs.protected_hardlinks=1`, and behind a firewall that blocks the
worker's outbound traffic except to the server and object storage. LuaTeX
does not load its socket library when shell escape is off, which the suite
checks on the namespace tier.

The worker never follows a link a build left behind: outputs are uploaded
only when they are regular files, cache syncs replace links instead of
writing through them, and ownership changes skip links.

Paths in a job's manifest must be relative with plain components only;
anything else fails the job before a file is written. Downloads are
checked against their size and SHA-256.

The malicious-document suite (`tests/sandbox/`) runs in CI on the
namespace tier and, as root, on the plain tier; a failure fails the build.
It covers reading host files (TeX and Lua), reading another project's
cache, writing outside the project (`\openout`, `../`, Lua), shell escape
through every interface, fork bombs, network access, memory and disk
exhaustion, endless compiles and symlinked outputs.
