import * as oauth from 'oauth4webapi';

import type { TokenSource } from './client';

/** Where the identity provider is and who this app is to it. */
export interface OidcConfig {
	/** Zitadel issuer, such as `https://auth.tex.ink`. */
	issuer: string;
	clientId: string;
	/** This app's callback URL, registered with the provider. */
	redirectUri: string;
	/** Where the provider sends the browser after sign-out. */
	postLogoutRedirectUri?: string;
	/** Default: `openid profile email offline_access`. */
	scopes?: string[];
	/** Extra scopes or audience claims Zitadel needs for the API. */
	extraScopes?: string[];
}

/** Key-value storage for the session (default: `sessionStorage`). */
export interface SessionStore {
	get(key: string): string | null;
	set(key: string, value: string): void;
	remove(key: string): void;
}

interface Tokens {
	accessToken: string;
	/** Epoch milliseconds. */
	expiresAt: number;
	refreshToken: string | null;
	idToken: string | null;
}

interface Pending {
	state: string;
	nonce: string;
	verifier: string;
	/** Where to go back to after sign-in. */
	returnTo: string;
}

const PENDING_KEY = 'texink.oidc.pending';
const TOKENS_KEY = 'texink.oidc.tokens';
/** Refresh this long before the access token expires. */
const REFRESH_MARGIN_MS = 60_000;
/** A refresh is attempted at most this many times in a row. */
const MAX_REFRESH_ATTEMPTS = 3;
/** And never more often than this. */
const MIN_REFRESH_INTERVAL_MS = 5_000;

function browserStore(): SessionStore {
	return {
		get: (key) => globalThis.sessionStorage?.getItem(key) ?? null,
		set: (key, value) => globalThis.sessionStorage?.setItem(key, value),
		remove: (key) => globalThis.sessionStorage?.removeItem(key)
	};
}

function sleep(ms: number): Promise<void> {
	return new Promise((resolve) => setTimeout(resolve, ms));
}

/**
 * Sign-in with OIDC authorization code + PKCE, and the access token for
 * API calls.
 *
 * Tokens live in this tab's `sessionStorage`, so a reload keeps the session
 * and other tabs sign in on their own (silently while the provider's session
 * lasts). Refresh is single-flight, starts a minute before expiry, is
 * retried at most three times on network errors, and ends the session when
 * the provider refuses the refresh token.
 */
export class OidcSession implements TokenSource {
	private readonly config: OidcConfig;
	private readonly store: SessionStore;
	private readonly fetchImpl: typeof globalThis.fetch | undefined;
	private readonly now: () => number;
	private server: oauth.AuthorizationServer | null = null;
	private tokens: Tokens | null;
	private refreshing: Promise<string | null> | null = null;
	private lastRefresh = 0;
	private readonly listeners = new Set<(signedIn: boolean) => void>();

	constructor(
		config: OidcConfig,
		options: {
			store?: SessionStore;
			fetch?: typeof globalThis.fetch;
			now?: () => number;
		} = {}
	) {
		this.config = config;
		this.store = options.store ?? browserStore();
		this.fetchImpl = options.fetch;
		this.now = options.now ?? Date.now;
		this.tokens = this.load();
	}

	private get client(): oauth.Client {
		return { client_id: this.config.clientId };
	}

	private requestOptions(): {
		[oauth.customFetch]?: (url: string, init: RequestInit) => Promise<Response>;
		[oauth.allowInsecureRequests]?: boolean;
	} {
		const options: {
			[oauth.customFetch]?: (url: string, init: RequestInit) => Promise<Response>;
			[oauth.allowInsecureRequests]?: boolean;
		} = {};
		const fetchImpl = this.fetchImpl;
		if (fetchImpl) options[oauth.customFetch] = (url, init) => fetchImpl(url, init);
		// Development providers run on plain HTTP.
		if (this.config.issuer.startsWith('http://')) options[oauth.allowInsecureRequests] = true;
		return options;
	}

	private async authorizationServer(): Promise<oauth.AuthorizationServer> {
		if (this.server) return this.server;
		const issuer = new URL(this.config.issuer);
		const response = await oauth.discoveryRequest(issuer, {
			algorithm: 'oidc',
			...this.requestOptions()
		});
		this.server = await oauth.processDiscoveryResponse(issuer, response);
		return this.server;
	}

	private load(): Tokens | null {
		const raw = this.store.get(TOKENS_KEY);
		if (!raw) return null;
		try {
			return JSON.parse(raw) as Tokens;
		} catch {
			this.store.remove(TOKENS_KEY);
			return null;
		}
	}

	private save(tokens: Tokens | null): void {
		const was = this.tokens !== null;
		this.tokens = tokens;
		if (tokens) this.store.set(TOKENS_KEY, JSON.stringify(tokens));
		else this.store.remove(TOKENS_KEY);
		if (was !== (tokens !== null)) {
			for (const listener of this.listeners) listener(tokens !== null);
		}
	}

	private fromResponse(response: oauth.TokenEndpointResponse, previous: Tokens | null): Tokens {
		return {
			accessToken: response.access_token,
			expiresAt: this.now() + (response.expires_in ?? 300) * 1000,
			// Providers that do not rotate refresh tokens omit them on refresh.
			refreshToken: response.refresh_token ?? previous?.refreshToken ?? null,
			idToken: response.id_token ?? previous?.idToken ?? null
		};
	}

	get signedIn(): boolean {
		return this.tokens !== null;
	}

	/** Calls `listener` whenever the session starts or ends. */
	onChange(listener: (signedIn: boolean) => void): () => void {
		this.listeners.add(listener);
		return () => this.listeners.delete(listener);
	}

	/**
	 * The URL to send the browser to for sign-in. `prompt: 'create'` opens
	 * the provider's sign-up page instead.
	 */
	async signInUrl(
		returnTo = '/',
		options: { prompt?: 'login' | 'create'; scopes?: string[]; loginHint?: string } = {}
	): Promise<URL> {
		const server = await this.authorizationServer();
		if (!server.authorization_endpoint)
			throw new Error('the provider has no authorization endpoint');
		const verifier = oauth.generateRandomCodeVerifier();
		const pending: Pending = {
			state: oauth.generateRandomState(),
			nonce: oauth.generateRandomNonce(),
			verifier,
			// Only same-site paths, so a crafted link cannot redirect away.
			returnTo: returnTo.startsWith('/') && !returnTo.startsWith('//') ? returnTo : '/'
		};
		this.store.set(PENDING_KEY, JSON.stringify(pending));
		const url = new URL(server.authorization_endpoint);
		const scopes = this.config.scopes ?? ['openid', 'profile', 'email', 'offline_access'];
		url.searchParams.set('client_id', this.config.clientId);
		url.searchParams.set('redirect_uri', this.config.redirectUri);
		url.searchParams.set('response_type', 'code');
		url.searchParams.set(
			'scope',
			[...scopes, ...(this.config.extraScopes ?? []), ...(options.scopes ?? [])].join(' ')
		);
		url.searchParams.set('code_challenge', await oauth.calculatePKCECodeChallenge(verifier));
		url.searchParams.set('code_challenge_method', 'S256');
		url.searchParams.set('state', pending.state);
		url.searchParams.set('nonce', pending.nonce);
		if (options.prompt) url.searchParams.set('prompt', options.prompt);
		if (options.loginHint) url.searchParams.set('login_hint', options.loginHint);
		return url;
	}

	/**
	 * Finishes sign-in on the callback page. Returns the path to continue
	 * to. Throws when the response is not for this browser's request.
	 */
	async completeSignIn(callbackUrl: URL | string): Promise<string> {
		const raw = this.store.get(PENDING_KEY);
		this.store.remove(PENDING_KEY);
		if (!raw) throw new Error('no sign-in is in progress in this tab');
		const pending = JSON.parse(raw) as Pending;
		const server = await this.authorizationServer();
		const params = oauth.validateAuthResponse(
			server,
			this.client,
			new URL(callbackUrl),
			pending.state
		);
		const response = await oauth.authorizationCodeGrantRequest(
			server,
			this.client,
			oauth.None(),
			params,
			this.config.redirectUri,
			pending.verifier,
			this.requestOptions()
		);
		const result = await oauth.processAuthorizationCodeResponse(server, this.client, response, {
			expectedNonce: pending.nonce,
			requireIdToken: true
		});
		this.save(this.fromResponse(result, null));
		return pending.returnTo;
	}

	/**
	 * The ID token of the session. The server reads the profile and how the
	 * user signed in (second factor) from it: Zitadel's access tokens carry
	 * neither. Sent as `x-id-token` beside the access token.
	 */
	idToken(): string | null {
		return this.tokens?.idToken ?? null;
	}

	async token(): Promise<string | null> {
		const tokens = this.tokens;
		if (!tokens) return null;
		if (tokens.expiresAt - this.now() > REFRESH_MARGIN_MS) return tokens.accessToken;
		return this.refresh();
	}

	refresh(): Promise<string | null> {
		this.refreshing ??= this.doRefresh().finally(() => {
			this.refreshing = null;
		});
		return this.refreshing;
	}

	private async doRefresh(): Promise<string | null> {
		const current = this.tokens;
		if (!current?.refreshToken) {
			this.save(null);
			return null;
		}
		const wait = this.lastRefresh + MIN_REFRESH_INTERVAL_MS - this.now();
		if (wait > 0) {
			// Refreshed moments ago: the token is as fresh as it gets.
			if (current.expiresAt > this.now()) return current.accessToken;
			await sleep(wait);
		}
		for (let attempt = 1; attempt <= MAX_REFRESH_ATTEMPTS; attempt++) {
			this.lastRefresh = this.now();
			try {
				const server = await this.authorizationServer();
				const response = await oauth.refreshTokenGrantRequest(
					server,
					this.client,
					oauth.None(),
					current.refreshToken,
					this.requestOptions()
				);
				const result = await oauth.processRefreshTokenResponse(server, this.client, response);
				this.save(this.fromResponse(result, current));
				return result.access_token;
			} catch (error) {
				if (error instanceof oauth.ResponseBodyError) {
					// The provider refused (expired, revoked): the session is over.
					this.save(null);
					return null;
				}
				if (attempt === MAX_REFRESH_ATTEMPTS) break;
				await sleep(1000 * 2 ** (attempt - 1));
			}
		}
		// The provider could not be reached; keep the session for later.
		return current.expiresAt > this.now() ? current.accessToken : null;
	}

	/** Ends the session here and returns the provider's sign-out URL. */
	async signOut(): Promise<URL | null> {
		const idToken = this.tokens?.idToken ?? null;
		this.save(null);
		const server = await this.authorizationServer().catch(() => null);
		if (!server?.end_session_endpoint) return null;
		const url = new URL(server.end_session_endpoint);
		url.searchParams.set('client_id', this.config.clientId);
		if (idToken) url.searchParams.set('id_token_hint', idToken);
		if (this.config.postLogoutRedirectUri) {
			url.searchParams.set('post_logout_redirect_uri', this.config.postLogoutRedirectUri);
		}
		return url;
	}
}
