// A minimal OpenID Connect provider for browser tests: authorization code
// with PKCE, refresh tokens, RS256 tokens shaped like Zitadel's, and
// end-session. The sign-in page asks only for a user name. Never use it
// outside tests.
import { createHash, generateKeyPairSync, randomBytes, randomUUID, sign } from 'node:crypto';
import { createServer } from 'node:http';

const port = Number(process.env.FAKE_OIDC_PORT ?? 4455);
const issuer = `http://127.0.0.1:${port}`;
const audience = process.env.FAKE_OIDC_AUDIENCE ?? 'texink-e2e';
const lifetime = Number(process.env.FAKE_OIDC_TOKEN_SECONDS ?? 300);

const { privateKey, publicKey } = generateKeyPairSync('rsa', { modulusLength: 2048 });
const kid = randomUUID();
const jwk = { ...publicKey.export({ format: 'jwk' }), kid, alg: 'RS256', use: 'sig' };

const codes = new Map();
const refreshTokens = new Map();

const b64url = (data) => Buffer.from(data).toString('base64url');

function jwt(claims) {
	const header = b64url(JSON.stringify({ alg: 'RS256', typ: 'JWT', kid }));
	const body = b64url(JSON.stringify(claims));
	const signature = sign('RSA-SHA256', Buffer.from(`${header}.${body}`), privateKey);
	return `${header}.${body}.${b64url(signature)}`;
}

// Users named `ops…` are platform admins who signed in with a second
// factor; `ops-nomfa…` have the role but no second factor.
function adminClaims(user) {
	if (!user.startsWith('ops')) return {};
	return {
		'urn:zitadel:iam:org:project:roles': { admin: { texink: 'texink' } },
		amr: user.startsWith('ops-nomfa') ? ['pwd'] : ['pwd', 'mfa', 'otp']
	};
}

// `name` signs in as name@example.com; a full address signs in with it.
function profile(user) {
	const [local, domain] = user.includes('@') ? user.split('@') : [user, 'example.com'];
	return {
		sub: `user-${user}`,
		email: `${local}@${domain}`,
		email_verified: true,
		name: local.charAt(0).toUpperCase() + local.slice(1)
	};
}

function tokens(grant) {
	const now = Math.floor(Date.now() / 1000);
	const base = { iss: issuer, iat: now, exp: now + lifetime, ...profile(grant.user) };
	const refresh = randomBytes(24).toString('base64url');
	refreshTokens.set(refresh, grant);
	return {
		access_token: jwt({
			...base,
			aud: [audience, grant.clientId],
			amr: ['pwd'],
			...adminClaims(grant.user)
		}),
		id_token: jwt({ ...base, aud: grant.clientId, nonce: grant.nonce, azp: grant.clientId }),
		refresh_token: refresh,
		token_type: 'Bearer',
		expires_in: lifetime
	};
}

function send(res, status, body, headers = {}) {
	res.writeHead(status, {
		'access-control-allow-origin': '*',
		'access-control-allow-headers': '*',
		'cache-control': 'no-store',
		...headers
	});
	res.end(body);
}

const json = (res, status, value) =>
	send(res, status, JSON.stringify(value), { 'content-type': 'application/json' });

async function readForm(req) {
	let raw = '';
	for await (const chunk of req) raw += chunk;
	return new URLSearchParams(raw);
}

// Zitadel management stand-ins (organizations, identity providers, login
// policy, domains) and a DNS-over-HTTPS resolver for domain checks.
const txtRecords = new Map();
const managementCalls = [];
const runId = Date.now().toString(36);
let nextId = 1;

async function readJson(req) {
	let raw = '';
	for await (const chunk of req) raw += chunk;
	try {
		return raw ? JSON.parse(raw) : null;
	} catch {
		return null;
	}
}

async function management(req, res, url) {
	const body = await readJson(req);
	managementCalls.push({
		call: `${req.method} ${url.pathname}`,
		org: req.headers['x-zitadel-orgid'] ?? '',
		body
	});
	if (url.pathname === '/v2/organizations') {
		return json(res, 200, { organizationId: `org-${runId}-${nextId++}` });
	}
	if (url.pathname.startsWith('/management/v1/idps/') && req.method === 'POST') {
		return json(res, 200, { id: `idp-${runId}-${nextId++}` });
	}
	return json(res, 200, {});
}

createServer(async (req, res) => {
	const url = new URL(req.url, issuer);
	if (req.method === 'OPTIONS') return send(res, 204, '');

	if (url.pathname === '/v2/organizations' || url.pathname.startsWith('/management/v1/')) {
		return management(req, res, url);
	}
	if (url.pathname === '/dns-query') {
		const name = url.searchParams.get('name') ?? '';
		const value = txtRecords.get(name);
		return json(res, 200, {
			Status: 0,
			Answer: value ? [{ name, type: 16, data: `"${value}"` }] : []
		});
	}
	if (url.pathname === '/_test/txt' && req.method === 'POST') {
		const { name, value } = await readJson(req);
		txtRecords.set(name, value);
		return json(res, 200, {});
	}
	if (url.pathname === '/_test/management') return json(res, 200, managementCalls);

	if (url.pathname === '/.well-known/openid-configuration') {
		return json(res, 200, {
			issuer,
			authorization_endpoint: `${issuer}/authorize`,
			token_endpoint: `${issuer}/token`,
			jwks_uri: `${issuer}/keys`,
			end_session_endpoint: `${issuer}/end_session`,
			response_types_supported: ['code'],
			grant_types_supported: ['authorization_code', 'refresh_token'],
			code_challenge_methods_supported: ['S256'],
			id_token_signing_alg_values_supported: ['RS256'],
			token_endpoint_auth_methods_supported: ['none']
		});
	}
	if (url.pathname === '/favicon.ico') return send(res, 204, '');
	if (url.pathname === '/keys') return json(res, 200, { keys: [jwk] });

	if (url.pathname === '/authorize' && req.method === 'GET') {
		const hidden = [...url.searchParams]
			.map(
				([k, v]) => `<input type="hidden" name="${k}" value="${v.replace(/"/g, '&quot;')}">`
			)
			.join('');
		return send(
			res,
			200,
			`<!doctype html><title>Fake sign-in</title>${
				/urn:zitadel:iam:org:id:(\S+)/.exec(url.searchParams.get('scope') ?? '')
					? `<p data-org="${/urn:zitadel:iam:org:id:(\S+)/.exec(url.searchParams.get('scope'))[1]}">Company login</p>`
					: ''
			}<form method="post" action="/authorize">${hidden}
			<label>User <input name="user" autofocus></label><button>Continue</button></form>`,
			{ 'content-type': 'text/html' }
		);
	}
	if (url.pathname === '/authorize' && req.method === 'POST') {
		const form = await readForm(req);
		const code = randomBytes(16).toString('base64url');
		codes.set(code, {
			user: (form.get('user') || 'ada').toLowerCase(),
			clientId: form.get('client_id'),
			nonce: form.get('nonce'),
			challenge: form.get('code_challenge'),
			redirectUri: form.get('redirect_uri')
		});
		const back = new URL(form.get('redirect_uri'));
		back.searchParams.set('code', code);
		back.searchParams.set('state', form.get('state') ?? '');
		back.searchParams.set('iss', issuer);
		return send(res, 302, '', { location: back.toString() });
	}

	if (url.pathname === '/token' && req.method === 'POST') {
		const form = await readForm(req);
		if (form.get('grant_type') === 'authorization_code') {
			const grant = codes.get(form.get('code'));
			codes.delete(form.get('code'));
			const verifier = form.get('code_verifier') ?? '';
			const challenge = createHash('sha256').update(verifier).digest('base64url');
			if (
				!grant ||
				grant.challenge !== challenge ||
				grant.redirectUri !== form.get('redirect_uri')
			) {
				return json(res, 400, { error: 'invalid_grant' });
			}
			return json(res, 200, tokens(grant));
		}
		if (form.get('grant_type') === 'refresh_token') {
			const grant = refreshTokens.get(form.get('refresh_token'));
			refreshTokens.delete(form.get('refresh_token'));
			if (!grant) return json(res, 400, { error: 'invalid_grant' });
			return json(res, 200, tokens({ ...grant, nonce: undefined }));
		}
		return json(res, 400, { error: 'unsupported_grant_type' });
	}

	if (url.pathname === '/end_session') {
		const target = url.searchParams.get('post_logout_redirect_uri');
		return target ? send(res, 302, '', { location: target }) : send(res, 200, 'Signed out');
	}
	send(res, 404, 'not found');
}).listen(port, '127.0.0.1', () => console.log(`fake OIDC provider on ${issuer}`));
