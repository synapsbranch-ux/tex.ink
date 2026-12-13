// Measures the performance targets of docs/performance.md against a local
// stack (stack.mjs): server memory idle and with open projects, typing
// latency between five collaborators in a 10,000-line document, cold and
// warm compiles, and the API under k6. Prints a JSON report and writes it to
// LOAD_REPORT (default results.json).
//
//   DATABASE_URL=postgres://... node measure.mjs
// Needs release builds (cargo build --release -p texink-server -p
// texink-compiler), latexmk, and k6 on the PATH for the API part.

import { execFileSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';
import { setTimeout as sleep } from 'node:timers/promises';

import { CollabClient } from './collab.mjs';
import { api, base, signIn, startStack, stop } from './stack.mjs';

const rssMiB = (pid) =>
	Number(/VmRSS:\s+(\d+)/.exec(readFileSync(`/proc/${pid}/status`, 'utf8'))[1]) / 1024;
const percentile = (values, p) => {
	const sorted = [...values].sort((a, b) => a - b);
	return sorted[Math.min(sorted.length - 1, Math.floor((p / 100) * sorted.length))];
};
const round = (n) => Math.round(n * 10) / 10;
const report = { at: new Date().toISOString(), machine: machine() };

function machine() {
	const cpu = /model name\s*:\s*(.*)/.exec(readFileSync('/proc/cpuinfo', 'utf8'))?.[1];
	const cores = readFileSync('/proc/cpuinfo', 'utf8').match(/^processor/gm)?.length;
	const mem = Number(/MemTotal:\s+(\d+)/.exec(readFileSync('/proc/meminfo', 'utf8'))[1]);
	return { cpu, cores, memory_gib: round(mem / 1024 / 1024) };
}

async function openProject(token, name) {
	const project = await api(token, 'POST', '/projects', { name });
	return project;
}

async function collabUrl(token, projectId) {
	const { token: t } = await api(token, 'POST', `/projects/${projectId}/collab-token`);
	return `ws://127.0.0.1:${new URL(base).port}/collab?token=${t}`;
}

const serverPid = await startStack();
try {
	const run = Date.now().toString(36);
	const owner = `load-owner-${run}`;
	const token = await signIn(owner);
	await api(token, 'GET', '/me');
	await sleep(3000);
	report.memory = { idle_mib: round(rssMiB(serverPid)) };

	// Many projects that nobody opens must not cost memory.
	const projects = [];
	for (let i = 0; i < 200; i++) projects.push(await openProject(token, `Stored ${i}`));
	await sleep(2000);
	report.memory.with_200_closed_projects_mib = round(rssMiB(serverPid));

	// Open 20 of them (one live client each).
	const open = [];
	for (const p of projects.slice(0, 20)) {
		const c = new CollabClient(p.main_document_id);
		await c.connect(await collabUrl(token, p.id));
		open.push(c);
	}
	await sleep(2000);
	report.memory.with_20_open_projects_mib = round(rssMiB(serverPid));
	for (const c of open) c.close();

	// ------------------------------------------------ five collaborators
	const people = [owner];
	const tokens = [token];
	for (let i = 1; i < 5; i++) {
		people.push(`load-coauthor${i}-${run}`);
		tokens.push(await signIn(people[i]));
		await api(tokens[i], 'GET', '/me');
	}
	// A paid plan allows four co-authors; they join through an edit link.
	execFileSync(
		process.env.LOAD_CLI_BIN ??
			new URL('../../target/debug/texink-cli', import.meta.url).pathname,
		['plans', 'grant', `${owner}@example.com`, 'pro', '--reason', 'load test'],
		{
			env: {
				...process.env,
				TEXINK_CONFIG: '/nonexistent/texink.toml',
				TEXINK_DATABASE__URL: process.env.DATABASE_URL
			},
			stdio: 'pipe'
		}
	);
	const paper = await openProject(token, 'Ten thousand lines');
	const link = await api(token, 'PUT', `/projects/${paper.id}/links/edit`);
	const linkToken = link.url.split('/').pop();
	for (const t of tokens.slice(1)) await api(t, 'POST', `/links/${linkToken}/join`);
	const writers = [];
	for (let i = 0; i < 5; i++) {
		const c = new CollabClient(paper.main_document_id);
		await c.connect(await collabUrl(tokens[i], paper.id));
		writers.push(c);
	}
	const body = Array.from(
		{ length: 10_000 },
		(_, i) => `Line ${i}: ${'lorem ipsum '.repeat(3)}`
	).join('\n');
	writers[0].text.insert(writers[0].text.length, `\n${body}`);
	await waitUntil(() => writers.every((w) => w.text.length === writers[0].text.length), 30_000);
	report.collab = { document_lines: writers[0].text.toString().split('\n').length };

	const latencies = [];
	for (const [i, w] of writers.entries()) {
		w.text.observe((event) => {
			for (const op of event.delta) {
				if (typeof op.insert !== 'string') continue;
				for (const m of op.insert.matchAll(/⟦(\d)\|(\d+(?:\.\d+)?)⟧/g)) {
					if (Number(m[1]) !== i) latencies.push(performance.now() - Number(m[2]));
				}
			}
		});
	}
	// Each person types a short marked edit every 150 ms for 20 seconds,
	// somewhere in the document.
	const until = performance.now() + 20_000;
	await Promise.all(
		writers.map(async (w, i) => {
			while (performance.now() < until) {
				const at = Math.floor(Math.random() * w.text.length);
				w.text.insert(at, `⟦${i}|${performance.now()}⟧`);
				await sleep(150);
			}
		})
	);
	await sleep(1500);
	report.collab.remote_edits_seen = latencies.length;
	report.collab.remote_edit_latency_ms = {
		p50: round(percentile(latencies, 50)),
		p95: round(percentile(latencies, 95)),
		p99: round(percentile(latencies, 99)),
		max: round(Math.max(...latencies))
	};
	const texts = new Set(writers.map((w) => w.text.toString()));
	report.collab.converged = texts.size === 1;
	for (const w of writers) w.close();

	// ------------------------------------------------------- compiles
	const article = await openProject(token, 'Small article');
	const timings = [];
	for (let i = 0; i < 4; i++) {
		const started = performance.now();
		const info = await api(token, 'POST', `/projects/${article.id}/compile`, {
			auto: false,
			clean: false
		});
		let done = info;
		while (['queued', 'running'].includes(done.status)) {
			await sleep(100);
			done = await api(token, 'GET', `/projects/${article.id}/compiles/${info.id}`);
		}
		timings.push({
			status: done.status,
			wall_ms: Math.round(performance.now() - started),
			worker_ms: done.duration_ms
		});
	}
	report.compile = { cold: timings[0], warm: timings.slice(1) };

	// ------------------------------------------------------------ API
	try {
		const out = '/tmp/texink-k6-summary.json';
		execFileSync(
			'k6',
			[
				'run',
				'--quiet',
				'--summary-export',
				out,
				'-e',
				`BASE=${base}`,
				'-e',
				`TOKEN=${token}`,
				'-e',
				`PROJECT=${article.id}`,
				new URL('./api.js', import.meta.url).pathname
			],
			{ stdio: ['ignore', 'ignore', 'inherit'] }
		);
		const summary = JSON.parse(readFileSync(out, 'utf8'));
		const metric = (name) => summary.metrics[`http_req_duration{name:${name}}`];
		report.api = {
			requests_per_second: round(summary.metrics.http_reqs.rate),
			failed_rate: summary.metrics.http_req_failed.value,
			p95_ms: {
				me: round(metric('me')['p(95)']),
				projects: round(metric('projects')['p(95)']),
				files: round(metric('files')['p(95)'])
			}
		};
	} catch (error) {
		report.api = { error: String(error.message ?? error).slice(0, 300) };
	}
	report.memory.after_load_mib = round(rssMiB(serverPid));
} finally {
	stop();
}

console.log(JSON.stringify(report, null, 2));
writeFileSync(process.env.LOAD_REPORT ?? 'results.json', JSON.stringify(report, null, 2) + '\n');
process.exit(0);

async function waitUntil(test, ms) {
	const end = Date.now() + ms;
	while (!test()) {
		if (Date.now() > end) throw new Error('timed out');
		await sleep(50);
	}
}
