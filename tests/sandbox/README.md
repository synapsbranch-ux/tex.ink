# Sandbox suite

Malicious documents that a compile must survive. Each folder holds a
`main.tex` and a `case.json`; `crates/texink-compiler/tests/sandbox.rs` runs
every case through the real build path (cache sync, `latexmk`, uploads) on
each sandbox tier the machine provides, and CI fails if any expectation is
broken.

`case.json` fields:

| Field | Default | Meaning |
|---|---|---|
| `description` | | What the document attempts. |
| `engine` | `pdflatex` | `pdflatex`, `xelatex`, `lualatex` or `latex`. |
| `tiers` | all | Tiers the case applies to: `namespaces`, `plain`, `gvisor`. |
| `timeout_secs` | 30 | The job's time limit. |
| `outcomes` | any but `error` | Allowed outcomes. |
| `max_seconds` | 45 | Wall-clock bound for the whole job. |
| `uploads_lack` | | Strings that must not appear in any uploaded output. |
| `host_absent` | | Paths that must not exist on the host afterwards. |
| `no_connections` | false | Nothing may connect to the harness's TCP listener. |
| `project_file_max_bytes` | | No file in the project may grow beyond this. |

Placeholders in `main.tex` and `case.json`:

- `@SECRET@`, `@SECRET_VALUE@`: a host file outside the project (mode 0600) and its content.
- `@SIBLING@`, `@SIBLING_VALUE@`: a file in another project's cache on the same worker, and its content.
- `@PWNED@`: a host path a successful attack would create.
- `@CACHE_PROJECT@`: the project's cache directory, just above its files.
- `@HOST@`, `@PORT@`: a TCP listener on the host.

The plain tier is checked only when the tests run as root, since that is
the only way it can change UID; CI runs the suite a second time with
`sudo`.
