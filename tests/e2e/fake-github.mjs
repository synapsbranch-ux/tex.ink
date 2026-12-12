// A small fake of GitHub for tests: OAuth sign-in for a GitHub App, the
// installations and repositories of the signed-in user, and the Git data
// API (refs, commits, trees, blobs). Blob ids are real Git ids; tree and
// commit ids are opaque. Branch moves send a signed `push` webhook when
// FAKE_GITHUB_WEBHOOK_URL is set, like the real App.
//
// Test helpers: POST /_test/commit commits files to a branch ("someone
// else pushed"), GET /_test/files reads a branch, GET /_test/log lists its
// commits, POST /_test/reset restores the starting repositories.

import { createServer } from 'node:http';
import { createHash, createHmac, randomBytes, randomUUID } from 'node:crypto';

const port = Number(process.env.FAKE_GITHUB_PORT ?? 4477);
const clientId = process.env.FAKE_GITHUB_CLIENT_ID ?? 'Iv1.texink-e2e';
const clientSecret = process.env.FAKE_GITHUB_CLIENT_SECRET ?? 'e2e-github-client-secret';
const callback = process.env.FAKE_GITHUB_CALLBACK ?? '';
const webhookUrl = process.env.FAKE_GITHUB_WEBHOOK_URL ?? '';
const webhookSecret = process.env.FAKE_GITHUB_WEBHOOK_SECRET ?? '';

const user = { id: 4242, login: 'octo-writer', name: 'Octo Writer' };
const installation = { id: 100, account: { login: user.login, type: 'User' } };

let codes, tokens, refreshTokens, repos, objects, counter;

const sha1 = (data) => createHash('sha1').update(data).digest('hex');
const blobSha = (buf) => sha1(Buffer.concat([Buffer.from(`blob ${buf.length}\0`), buf]));

function putBlob(buf) {
	const sha = blobSha(buf);
	objects.set(sha, { type: 'blob', data: buf });
	return sha;
}

function putTree(files) {
	const sorted = Object.fromEntries(Object.entries(files).sort(([a], [b]) => a.localeCompare(b)));
	const sha = sha1('tree ' + JSON.stringify(sorted));
	objects.set(sha, { type: 'tree', files: sorted });
	return sha;
}

function putCommit(tree, parents, message, author) {
	counter += 1;
	const sha = sha1(`commit ${tree} ${parents.join(',')} ${message} ${counter}`);
	objects.set(sha, {
		type: 'commit',
		tree,
		parents,
		message,
		author: author ?? { name: 'Someone', email: 'someone@example.com' }
	});
	return sha;
}

function textFiles(map) {
	const files = {};
	for (const [path, content] of Object.entries(map)) {
		files[path] = { mode: '100644', sha: putBlob(Buffer.from(content)) };
	}
	return files;
}

function reset() {
	codes = new Map();
	tokens = new Map();
	refreshTokens = new Map();
	objects = new Map();
	counter = 0;
	const tree = putTree(
		textFiles({
			'README.md': '# Thesis\n\nWritten with TexInk.\n',
			'chapters/intro.tex': '\\section{Introduction}\nOur question.\n'
		})
	);
	const first = putCommit(tree, [], 'Initial commit');
	repos = new Map([
		[
			'octo-writer/thesis',
			{
				id: 9001,
				owner: user.login,
				name: 'thesis',
				default_branch: 'main',
				branches: new Map([['main', first]])
			}
		],
		[
			'octo-writer/notes',
			{
				id: 9002,
				owner: user.login,
				name: 'notes',
				default_branch: 'main',
				branches: new Map([
					['main', putCommit(putTree(textFiles({ 'notes.md': 'x\n' })), [], 'Init')]
				])
			}
		]
	]);
}
reset();

function repoJson(r) {
	return {
		id: r.id,
		name: r.name,
		full_name: `${r.owner}/${r.name}`,
		owner: { login: r.owner },
		private: true,
		default_branch: r.default_branch,
		permissions: { push: true }
	};
}

async function sendWebhook(repo, branch, before, after) {
	if (!webhookUrl) return;
	const body = JSON.stringify({
		ref: `refs/heads/${branch}`,
		before,
		after,
		deleted: false,
		repository: { id: repo.id, full_name: `${repo.owner}/${repo.name}` },
		installation: { id: installation.id },
		sender: { id: user.id }
	});
	const signature = 'sha256=' + createHmac('sha256', webhookSecret).update(body).digest('hex');
	try {
		await fetch(webhookUrl, {
			method: 'POST',
			headers: {
				'content-type': 'application/json',
				'x-github-event': 'push',
				'x-github-delivery': randomUUID(),
				'x-hub-signature-256': signature
			},
			body
		});
	} catch (error) {
		console.error('webhook failed', error.message);
	}
}

function moveBranch(repo, branch, sha) {
	const before = repo.branches.get(branch);
	repo.branches.set(branch, sha);
	void sendWebhook(repo, branch, before, sha);
}

function issueTokens() {
	const access = 'ghu_' + randomBytes(12).toString('hex');
	const refresh = 'ghr_' + randomBytes(12).toString('hex');
	tokens.set(access, { user, expires: Date.now() + 8 * 3600_000 });
	refreshTokens.set(refresh, user);
	return {
		access_token: access,
		expires_in: 28800,
		refresh_token: refresh,
		refresh_token_expires_in: 15897600,
		token_type: 'bearer',
		scope: ''
	};
}

function readBody(req) {
	return new Promise((resolve) => {
		const chunks = [];
		req.on('data', (c) => chunks.push(c));
		req.on('end', () => resolve(Buffer.concat(chunks)));
	});
}

function send(res, status, body, headers = {}) {
	res.writeHead(status, { 'content-type': 'application/json', ...headers });
	res.end(body === undefined ? '' : JSON.stringify(body));
}

const notFound = (res) => send(res, 404, { message: 'Not Found' });

function treeEntries(files) {
	const dirs = new Set();
	const out = [];
	for (const [path, f] of Object.entries(files)) {
		const parts = path.split('/');
		for (let i = 1; i < parts.length; i++) dirs.add(parts.slice(0, i).join('/'));
		const blob = objects.get(f.sha);
		out.push({
			path,
			mode: f.mode,
			type: f.mode === '160000' ? 'commit' : 'blob',
			sha: f.sha,
			size: blob?.data?.length ?? 0
		});
	}
	for (const d of dirs) out.push({ path: d, mode: '040000', type: 'tree', sha: sha1('dir' + d) });
	return out.sort((a, b) => a.path.localeCompare(b.path));
}

function branchFiles(repo, branch) {
	const head = repo.branches.get(branch);
	if (!head) return null;
	const tree = objects.get(objects.get(head).tree);
	return Object.fromEntries(
		Object.entries(tree.files).map(([p, f]) => [p, objects.get(f.sha).data.toString('utf8')])
	);
}

async function api(req, res, url, body) {
	const auth = req.headers.authorization ?? '';
	const token = tokens.get(auth.replace(/^Bearer /, ''));
	if (!token || token.expires < Date.now()) return send(res, 401, { message: 'Bad credentials' });
	const path = url.pathname.slice('/api'.length);
	const method = req.method;

	if (method === 'GET' && path === '/user') return send(res, 200, user);
	if (method === 'GET' && path === '/user/installations')
		return send(res, 200, { total_count: 1, installations: [installation] });
	let m = path.match(/^\/user\/installations\/(\d+)\/repositories$/);
	if (method === 'GET' && m) {
		if (Number(m[1]) !== installation.id) return notFound(res);
		const page = Number(url.searchParams.get('page') ?? 1);
		const list = page === 1 ? [...repos.values()].map(repoJson) : [];
		return send(res, 200, { total_count: repos.size, repositories: list });
	}
	m = path.match(/^\/repos\/([^/]+)\/([^/]+)(\/.*)?$/);
	if (!m) return notFound(res);
	const repo = repos.get(`${decodeURIComponent(m[1])}/${decodeURIComponent(m[2])}`);
	if (!repo) return notFound(res);
	const rest = m[3] ?? '';
	const json = () => JSON.parse(body.toString() || '{}');

	if (method === 'GET' && rest === '') return send(res, 200, repoJson(repo));
	if (method === 'GET' && rest === '/branches') {
		const page = Number(url.searchParams.get('page') ?? 1);
		const list =
			page === 1
				? [...repo.branches.entries()].map(([name, sha]) => ({ name, commit: { sha } }))
				: [];
		return send(res, 200, list);
	}
	m = rest.match(/^\/git\/ref\/heads\/(.+)$/);
	if (method === 'GET' && m) {
		const sha = repo.branches.get(decodeURIComponent(m[1]));
		if (!sha) return notFound(res);
		return send(res, 200, { ref: `refs/heads/${m[1]}`, object: { sha, type: 'commit' } });
	}
	m = rest.match(/^\/git\/refs\/heads\/(.+)$/);
	if (method === 'PATCH' && m) {
		const branch = decodeURIComponent(m[1]);
		const current = repo.branches.get(branch);
		if (!current) return send(res, 422, { message: 'Reference does not exist' });
		const { sha, force } = json();
		const commit = objects.get(sha);
		if (!commit || commit.type !== 'commit')
			return send(res, 422, { message: 'Object does not exist' });
		if (!force && !commit.parents.includes(current))
			return send(res, 422, { message: 'Update is not a fast forward' });
		moveBranch(repo, branch, sha);
		return send(res, 200, { ref: `refs/heads/${branch}`, object: { sha, type: 'commit' } });
	}
	m = rest.match(/^\/git\/commits\/([0-9a-f]+)$/);
	if (method === 'GET' && m) {
		const c = objects.get(m[1]);
		if (!c || c.type !== 'commit') return notFound(res);
		return send(res, 200, {
			sha: m[1],
			tree: { sha: c.tree },
			message: c.message,
			parents: c.parents.map((sha) => ({ sha }))
		});
	}
	if (method === 'POST' && rest === '/git/commits') {
		const { message, tree, parents, author } = json();
		if (!objects.has(tree) || !Array.isArray(parents) || !message)
			return send(res, 422, { message: 'Invalid commit' });
		return send(res, 201, { sha: putCommit(tree, parents, message, author) });
	}
	m = rest.match(/^\/git\/trees\/([0-9a-f]+)$/);
	if (method === 'GET' && m) {
		const t = objects.get(m[1]);
		if (!t || t.type !== 'tree') return notFound(res);
		return send(res, 200, { sha: m[1], tree: treeEntries(t.files), truncated: false });
	}
	if (method === 'POST' && rest === '/git/trees') {
		const { base_tree, tree } = json();
		const base = base_tree ? objects.get(base_tree) : { files: {} };
		if (!base || base.type === 'blob') return send(res, 422, { message: 'Invalid base_tree' });
		const files = { ...base.files };
		for (const change of tree ?? []) {
			if (change.sha === null) delete files[change.path];
			else if (objects.get(change.sha)?.type === 'blob')
				files[change.path] = { mode: change.mode, sha: change.sha };
			else return send(res, 422, { message: 'Invalid tree entry' });
		}
		return send(res, 201, { sha: putTree(files) });
	}
	m = rest.match(/^\/git\/blobs\/([0-9a-f]+)$/);
	if (method === 'GET' && m) {
		const b = objects.get(m[1]);
		if (!b || b.type !== 'blob') return notFound(res);
		const encoded = b.data.toString('base64').replace(/(.{60})/g, '$1\n');
		return send(res, 200, {
			sha: m[1],
			size: b.data.length,
			encoding: 'base64',
			content: encoded
		});
	}
	if (method === 'POST' && rest === '/git/blobs') {
		const { content, encoding } = json();
		const data = Buffer.from(content ?? '', encoding === 'base64' ? 'base64' : 'utf8');
		return send(res, 201, { sha: putBlob(data) });
	}
	return notFound(res);
}

const server = createServer(async (req, res) => {
	const url = new URL(req.url, `http://127.0.0.1:${port}`);
	const body = await readBody(req);
	try {
		if (url.pathname.startsWith('/api/')) return await api(req, res, url, body);

		if (req.method === 'GET' && url.pathname === '/login/oauth/authorize') {
			if (url.searchParams.get('client_id') !== clientId)
				return send(res, 400, { message: 'bad client' });
			const code = randomBytes(8).toString('hex');
			codes.set(code, user);
			const back = new URL(url.searchParams.get('redirect_uri') || callback);
			back.searchParams.set('code', code);
			back.searchParams.set('state', url.searchParams.get('state') ?? '');
			return send(res, 302, undefined, { location: back.toString() });
		}
		if (req.method === 'GET' && /^\/apps\/[^/]+\/installations\/new$/.test(url.pathname)) {
			// Installing with "request user authorization during installation".
			const code = randomBytes(8).toString('hex');
			codes.set(code, user);
			const back = new URL(callback);
			back.searchParams.set('code', code);
			back.searchParams.set('installation_id', String(installation.id));
			back.searchParams.set('setup_action', 'install');
			const state = url.searchParams.get('state');
			if (state) back.searchParams.set('state', state);
			return send(res, 302, undefined, { location: back.toString() });
		}
		if (req.method === 'POST' && url.pathname === '/login/oauth/access_token') {
			const form = new URLSearchParams(body.toString());
			if (form.get('client_id') !== clientId || form.get('client_secret') !== clientSecret)
				return send(res, 200, { error: 'incorrect_client_credentials' });
			if (form.get('grant_type') === 'refresh_token') {
				const r = form.get('refresh_token');
				if (!refreshTokens.delete(r)) return send(res, 200, { error: 'bad_refresh_token' });
				return send(res, 200, issueTokens());
			}
			const code = form.get('code');
			if (!codes.delete(code)) return send(res, 200, { error: 'bad_verification_code' });
			return send(res, 200, issueTokens());
		}

		// Test helpers.
		if (req.method === 'POST' && url.pathname === '/_test/reset') {
			reset();
			return send(res, 200, { ok: true });
		}
		if (req.method === 'POST' && url.pathname === '/_test/expire-tokens') {
			for (const t of tokens.values()) t.expires = 0;
			return send(res, 200, { ok: true });
		}
		if (req.method === 'POST' && url.pathname === '/_test/commit') {
			const {
				repo: name = 'octo-writer/thesis',
				branch = 'main',
				files = {},
				message
			} = JSON.parse(body.toString());
			const repo = repos.get(name);
			const head = repo?.branches.get(branch);
			if (!head) return notFound(res);
			const current = { ...objects.get(objects.get(head).tree).files };
			for (const [path, content] of Object.entries(files)) {
				if (content === null) delete current[path];
				else current[path] = { mode: '100644', sha: putBlob(Buffer.from(content)) };
			}
			const sha = putCommit(putTree(current), [head], message ?? 'Edit on GitHub');
			moveBranch(repo, branch, sha);
			return send(res, 200, { sha });
		}
		if (req.method === 'GET' && url.pathname === '/_test/files') {
			const repo = repos.get(url.searchParams.get('repo') ?? 'octo-writer/thesis');
			const files = repo && branchFiles(repo, url.searchParams.get('branch') ?? 'main');
			return files ? send(res, 200, files) : notFound(res);
		}
		if (req.method === 'GET' && url.pathname === '/_test/log') {
			const repo = repos.get(url.searchParams.get('repo') ?? 'octo-writer/thesis');
			let sha = repo?.branches.get(url.searchParams.get('branch') ?? 'main');
			const log = [];
			while (sha) {
				const c = objects.get(sha);
				log.push({ sha, message: c.message, author: c.author });
				sha = c.parents[0];
			}
			return send(res, 200, log);
		}
		return notFound(res);
	} catch (error) {
		console.error(error);
		return send(res, 500, { message: String(error) });
	}
});

server.listen(port, '127.0.0.1', () => console.log(`fake GitHub on ${port}`));
