import { execFileSync } from 'node:child_process';

// Runs after the web servers are up (so migrations have run): loads a small
// extract of the real TeX Live catalog for package search and hints.
export default function globalSetup() {
	const root = new URL('../..', import.meta.url).pathname;
	const fixture = new URL('./fixtures/catalog.tlpdb', import.meta.url).pathname;
	const bin = process.env.E2E_CLI_BIN;
	const [cmd, args] = bin
		? [bin, [] as string[]]
		: ['cargo', ['run', '-q', '-p', 'texink-cli', '--']];
	execFileSync(cmd, [...args, 'packages', 'import', fixture, '--min-packages', '5'], {
		cwd: root,
		stdio: 'inherit',
		env: {
			...process.env,
			TEXINK_CONFIG: '/nonexistent/texink.toml',
			TEXINK_DATABASE__URL:
				process.env.E2E_DATABASE_URL ?? 'postgres://texink:texink@localhost:5432/texink',
			SQLX_OFFLINE: 'true'
		}
	});
}
