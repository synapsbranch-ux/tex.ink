// Starts a local TexInk for measurements: the fake OIDC provider from the
// browser tests, texink-server and one compile worker (release builds by
// default), against DATABASE_URL. Also signs people in without a browser.

import { spawn } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
import { setTimeout as sleep } from 'node:timers/promises';

const root = new URL('../..', import.meta.url).pathname;
export const serverPort = 8099;
const oidcPort = 4456;
export const base = `http://127.0.0.1:${serverPort}`;
const issuer = `http://127.0.0.1:${oidcPort}`;
const bin = process.env.LOAD_BIN_DIR ?? `${root}target/release`;
const workerKey = randomBytes(24).toString('hex');
const children = [];

function start(name, command, args, env, cwd = root) {
	const child = spawn(command, args, {
		cwd,
		env: { ...process.env, NO_PROXY: '127.0.0.1,localhost', ...env },
		stdio: ['ignore', 'pipe', 'pipe']
	});
	let log = '';
	const keep = (chunk) => {
		log = (log + chunk).slice(-20_000);
	};
	child.stdout.on('data', keep);
	child.stderr.on('data', keep);
	child.on('exit', (code) => {
		if (code && !stopping) console.error(`${name} exited with ${code}\n${log}`);
	});
	children.push(child);
	return child;
}

async function waitFor(url, what) {
	for (let i = 0; i < 300; i++) {
		try {
			if ((await fetch(url)).ok) return;
		} catch {
			// not up yet
		}
		await sleep(200);
	}
	throw new Error(`${what} did not start`);
}

let stopping = false;
export function stop() {
	stopping = true;
	for (const c of children) c.kill('SIGTERM');
}

/** Starts the stack; returns the server's process id. */
export async function startStack() {
	start('fake-oidc', 'node', ['tests/e2e/fake-oidc.mjs'], {
		FAKE_OIDC_PORT: String(oidcPort),
		FAKE_OIDC_AUDIENCE: 'texink-load'
	});
	await waitFor(`${issuer}/.well-known/openid-configuration`, 'fake OIDC');
	const server = start('server', `${bin}/texink-server`, ['--migrate'], {
		TEXINK_CONFIG: '/nonexistent/texink.toml',
		TEXINK_SERVER__BIND: `127.0.0.1:${serverPort}`,
		TEXINK_SERVER__PUBLIC_URL: base,
		TEXINK_AUTH__ISSUER: issuer,
		TEXINK_AUTH__AUDIENCES: '["texink-load"]',
		TEXINK_AUTH__WEB_CLIENT_ID: 'texink-web',
		TEXINK_DATABASE__URL: process.env.DATABASE_URL,
		TEXINK_STORAGE__BACKEND: 'local',
		TEXINK_STORAGE__LOCAL_PATH: '/tmp/texink-load-storage',
		TEXINK_COMPILE__WORKER_KEY: workerKey,
		TEXINK_TELEMETRY__LOG_FILTER: 'warn'
	});
	await waitFor(`${base}/health/ready`, 'texink-server');
	start('compiler', `${bin}/texink-compiler`, ['--cache-dir', '/tmp/texink-load-cache'], {
		TEXINK_COMPILER_SERVER_URL: base,
		TEXINK_COMPILER_KEY: workerKey,
		TEXINK_COMPILER_NAME: 'load',
		TEXINK_COMPILER_SANDBOX: process.env.LOAD_SANDBOX ?? 'auto'
	});
	return server.pid;
}

/** An access token for `user` from the fake provider (code flow with PKCE). */
export async function signIn(user) {
	const verifier = randomBytes(32).toString('base64url');
	const challenge = createHash('sha256').update(verifier).digest('base64url');
	const redirect = `${base}/auth/callback`;
	const form = new URLSearchParams({
		user,
		client_id: 'texink-web',
		redirect_uri: redirect,
		code_challenge: challenge,
		code_challenge_method: 'S256',
		state: 's',
		nonce: 'n',
		response_type: 'code',
		scope: 'openid profile email'
	});
	const auth = await fetch(`${issuer}/authorize`, {
		method: 'POST',
		body: form,
		redirect: 'manual'
	});
	const code = new URL(auth.headers.get('location')).searchParams.get('code');
	const token = await fetch(`${issuer}/token`, {
		method: 'POST',
		body: new URLSearchParams({
			grant_type: 'authorization_code',
			code,
			code_verifier: verifier,
			redirect_uri: redirect,
			client_id: 'texink-web'
		})
	});
	return (await token.json()).access_token;
}

/** Calls the API as `token`; throws on an error status. */
export async function api(token, method, path, body) {
	const response = await fetch(`${base}/api/v1${path}`, {
		method,
		headers: {
			authorization: `Bearer ${token}`,
			...(body ? { 'content-type': 'application/json' } : {})
		},
		body: body ? JSON.stringify(body) : undefined
	});
	if (!response.ok)
		throw new Error(`${method} ${path}: ${response.status} ${await response.text()}`);
	return response.status === 204 ? null : response.json();
}
