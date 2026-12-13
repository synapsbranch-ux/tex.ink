# Performance

The targets come from the build specification. `tests/load/measure.mjs`
measures all of them against a local stack (release builds of
`texink-server` and `texink-compiler`, PostgreSQL, the fake sign-in
provider from the browser tests) and prints a JSON report; the API part runs
`tests/load/api.js` with [k6](https://k6.io).

```sh
cargo build --release -p texink-server -p texink-compiler
cargo build -p texink-cli          # grants the test account a plan
cd tests/load && DATABASE_URL=postgres://texink:texink@localhost:5432/texink node measure.mjs
```

## Results (13 December 2026)

Machine: 4 vCPU Intel Xeon at 2.3 GHz, 16 GB RAM, PostgreSQL 16 on the same
machine, one compile worker in the namespace sandbox (bubblewrap). Everything,
including the five simulated collaborators and k6, ran on that one machine, so
the numbers include their CPU use.

| Target | Measured | Met |
| --- | --- | --- |
| Server idles under 100 MB with no open documents | 35.1 MiB idle | yes |
| Memory grows with open projects, not total projects | 36.4 MiB with 200 stored projects, 39.5 MiB with 20 open | yes |
| Remote edits appear in under 200 ms, 10,000-line document, five collaborators | p50 1.2 ms, p95 2.8 ms, p99 3.8 ms, max 6.3 ms over 2,660 remote edits; all copies converged | yes |
| A warm recompile of a small article takes a few seconds | 0.2 s on the worker, 0.21 s from request to PDF (cold: 0.43 s) | yes |

The API under k6 (20 virtual users reading `/me`, the project list and a
file tree in a loop for 30 seconds): 1,310 requests per second, no errors,
95th percentile 40 to 43 ms. After that run the server held 91 MiB, mostly
allocator caches that it reuses.

Fixed by this measurement: the first run showed remote edits plateauing at
about 44 ms (p95). That was Nagle's algorithm holding small WebSocket frames
until the peer's delayed acknowledgement. The server now sets `TCP_NODELAY`
on every accepted connection, and relayed sockets and compile workers
disable Nagle too; p95 dropped from 44 ms to 2.8 ms.

How each number is taken:

- **Memory**: resident set size of the server process (`VmRSS`), 3 seconds
  after sign-in, after creating 200 projects nobody opens, and with one live
  collaboration socket on each of 20 projects.
- **Typing latency**: five Yjs clients (the editor's own libraries) on one
  document of 10,015 lines, each inserting a marked edit at a random place
  every 150 ms for 20 seconds; latency is the time from the edit to its
  arrival at each other client, through the server.
- **Compiles**: the starter article (`main.tex` of a blank project) compiled
  four times; the first is cold, the next three use the worker's project
  cache.

## Running it elsewhere

Point `LOAD_BIN_DIR` at other binaries, set `LOAD_SANDBOX` (`gvisor`,
`namespaces`) to force a sandbox tier, and `LOAD_REPORT` for the output path.
`k6 run -e BASE=… -e TOKEN=… -e PROJECT=… -e VUS=100 -e DURATION=5m api.js`
loads any installation with a real access token.
