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
  cannot create other tokens.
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
| gVisor | One `runsc` sandbox per job. | `runsc` is installed and works (K5). |
| Namespaces | `bubblewrap`: new user, mount, PID, network, IPC and UTS namespaces; UID 65534; no capabilities; only `/usr`, the TeX tree and font configuration mounted read-only, the project read-write, a private `/tmp`; no network. | `bwrap` works (needs unprivileged user namespaces). |
| Plain | Separate UID 65534 when the worker runs as root, cleared environment, temporary files inside the project, the same rlimits. | Hosts that forbid namespaces. |

Since TeX Live 2026, `openin_any` no longer restricts reads, so the mount
layout is the read barrier: in the namespace tier a document cannot see
host files such as `/etc/hostname` (tested). The plain tier relies on file
permissions only and is the weakest; run it only where nothing else works.

Paths in a job's manifest must be relative with plain components only;
anything else fails the job before a file is written. Downloads are
checked against their size and SHA-256.

The malicious-document suite (`tests/sandbox/`, K5) runs in CI against
every tier CI provides.
