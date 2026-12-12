import { describe, expect, it } from 'vitest';

import { OidcSession, type SessionStore } from './oidc';

const ISSUER = 'http://auth.test';
const CLIENT = 'web-app';

function b64url(value: object): string {
	return Buffer.from(JSON.stringify(value)).toString('base64url');
}

/** A minimal OIDC provider behind a fake `fetch`. */
function provider(now: () => number) {
	const state = {
		codes: new Map<string, { verifierHash: string; nonce: string }>(),
		refreshCalls: 0,
		refuseRefresh: false,
		lastTokenBody: null as URLSearchParams | null,
		issued: 0
	};
	const idToken = (nonce?: string) =>
		`${b64url({ alg: 'RS256', typ: 'JWT' })}.${b64url({
			iss: ISSUER,
			aud: CLIENT,
			sub: 'user-1',
			iat: Math.floor(now() / 1000),
			exp: Math.floor(now() / 1000) + 3600,
			...(nonce ? { nonce } : {})
		})}.c2ln`;
	const json = (body: object, status = 200) =>
		new Response(JSON.stringify(body), {
			status,
			headers: { 'content-type': 'application/json' }
		});
	const fetch = async (input: string | URL | Request, init?: RequestInit): Promise<Response> => {
		const url = new URL(typeof input === 'string' || input instanceof URL ? input : input.url);
		if (url.pathname === '/.well-known/openid-configuration') {
			return json({
				issuer: ISSUER,
				authorization_endpoint: `${ISSUER}/authorize`,
				token_endpoint: `${ISSUER}/token`,
				end_session_endpoint: `${ISSUER}/logout`,
				jwks_uri: `${ISSUER}/keys`
			});
		}
		if (url.pathname === '/token') {
			const body = new URLSearchParams(String(init?.body ?? ''));
			state.lastTokenBody = body;
			if (body.get('grant_type') === 'authorization_code') {
				const code = state.codes.get(body.get('code') ?? '');
				if (!code) return json({ error: 'invalid_grant' }, 400);
				const digest = await crypto.subtle.digest(
					'SHA-256',
					new TextEncoder().encode(body.get('code_verifier') ?? '')
				);
				if (Buffer.from(digest).toString('base64url') !== code.verifierHash) {
					return json({ error: 'invalid_grant', error_description: 'PKCE' }, 400);
				}
				state.issued++;
				return json({
					access_token: `access-${state.issued}`,
					token_type: 'Bearer',
					expires_in: 300,
					refresh_token: `refresh-${state.issued}`,
					id_token: idToken(code.nonce)
				});
			}
			if (body.get('grant_type') === 'refresh_token') {
				state.refreshCalls++;
				if (state.refuseRefresh) return json({ error: 'invalid_grant' }, 400);
				state.issued++;
				return json({
					access_token: `access-${state.issued}`,
					token_type: 'Bearer',
					expires_in: 300,
					refresh_token: `refresh-${state.issued}`
				});
			}
		}
		return new Response('not found', { status: 404 });
	};
	/** The provider's side of the browser redirect: issue a code. */
	const authorize = (url: URL): URL => {
		const code = `code-${Math.random()}`;
		state.codes.set(code, {
			verifierHash: url.searchParams.get('code_challenge') ?? '',
			nonce: url.searchParams.get('nonce') ?? ''
		});
		const back = new URL(url.searchParams.get('redirect_uri') ?? '');
		back.searchParams.set('code', code);
		back.searchParams.set('state', url.searchParams.get('state') ?? '');
		back.searchParams.set('iss', ISSUER);
		return back;
	};
	return { fetch, authorize, state };
}

function memoryStore(): SessionStore {
	const data = new Map<string, string>();
	return {
		get: (k) => data.get(k) ?? null,
		set: (k, v) => void data.set(k, v),
		remove: (k) => void data.delete(k)
	};
}

function setup() {
	let clock = Date.now();
	const now = () => clock;
	const idp = provider(now);
	const store = memoryStore();
	const session = new OidcSession(
		{
			issuer: ISSUER,
			clientId: CLIENT,
			redirectUri: 'http://app.test/auth/callback',
			postLogoutRedirectUri: 'http://app.test/'
		},
		{ store, fetch: idp.fetch, now }
	);
	return {
		idp,
		store,
		session,
		advance: (ms: number) => {
			clock += ms;
		}
	};
}

async function signIn(t: ReturnType<typeof setup>, returnTo = '/projects') {
	const url = await t.session.signInUrl(returnTo);
	return t.session.completeSignIn(t.idp.authorize(url));
}

describe('OidcSession', () => {
	it('signs in with PKCE and returns to the requested page', async () => {
		const t = setup();
		const url = await t.session.signInUrl('/projects/1');
		expect(url.searchParams.get('code_challenge_method')).toBe('S256');
		expect(url.searchParams.get('scope')).toContain('offline_access');
		const back = await t.session.completeSignIn(t.idp.authorize(url));
		expect(back).toBe('/projects/1');
		expect(t.session.signedIn).toBe(true);
		expect(await t.session.token()).toBe('access-1');
		// The verifier went to the token endpoint, never the browser URL.
		expect(t.idp.state.lastTokenBody?.get('code_verifier')).toBeTruthy();
		expect(url.searchParams.get('code_verifier')).toBeNull();
	});

	it('refuses a callback that does not match this tab', async () => {
		const t = setup();
		const url = await t.session.signInUrl();
		const callback = t.idp.authorize(url);
		callback.searchParams.set('state', 'forged');
		await expect(t.session.completeSignIn(callback)).rejects.toThrow();
		expect(t.session.signedIn).toBe(false);
		// The pending request is gone: replaying the real callback fails too.
		await expect(t.session.completeSignIn(t.idp.authorize(url))).rejects.toThrow();
	});

	it('only returns to paths of this site', async () => {
		const t = setup();
		expect(await signIn(t, 'https://evil.test/')).toBe('/');
		expect(await signIn(t, '//evil.test/x')).toBe('/');
	});

	it('refreshes once near expiry, even for concurrent callers', async () => {
		const t = setup();
		await signIn(t);
		t.advance(250_000); // 50 s left: inside the refresh margin.
		const tokens = await Promise.all([t.session.token(), t.session.token(), t.session.refresh()]);
		expect(tokens).toEqual(['access-2', 'access-2', 'access-2']);
		expect(t.idp.state.refreshCalls).toBe(1);
		expect(t.idp.state.lastTokenBody?.get('refresh_token')).toBe('refresh-1');
		// A forced refresh right after does not hit the provider again.
		expect(await t.session.refresh()).toBe('access-2');
		expect(t.idp.state.refreshCalls).toBe(1);
	});

	it('ends the session when the provider refuses the refresh token', async () => {
		const t = setup();
		await signIn(t);
		const changes: boolean[] = [];
		t.session.onChange((signedIn) => changes.push(signedIn));
		t.idp.state.refuseRefresh = true;
		t.advance(301_000);
		expect(await t.session.token()).toBeNull();
		expect(t.session.signedIn).toBe(false);
		expect(changes).toEqual([false]);
		expect(t.store.get('texink.oidc.tokens')).toBeNull();
	});

	it('survives a reload through its store', async () => {
		const t = setup();
		await signIn(t);
		const again = new OidcSession(
			{ issuer: ISSUER, clientId: CLIENT, redirectUri: 'http://app.test/auth/callback' },
			{ store: t.store, fetch: t.idp.fetch }
		);
		expect(again.signedIn).toBe(true);
	});

	it('signs out at the provider with the ID token', async () => {
		const t = setup();
		await signIn(t);
		const url = await t.session.signOut();
		expect(url?.origin + url!.pathname).toBe(`${ISSUER}/logout`);
		expect(url?.searchParams.get('id_token_hint')).toBeTruthy();
		expect(url?.searchParams.get('post_logout_redirect_uri')).toBe('http://app.test/');
		expect(t.session.signedIn).toBe(false);
	});
});
