import {
	ApiError,
	createApiClient,
	OidcSession,
	postEventStream,
	setAuthHeaders,
	type ApiClient,
	type Schema,
	type SseEvent
} from '@texink/api-client';
import { clearOffline } from '@texink/collab-client';

type Status = 'loading' | 'signed-out' | 'signed-in' | 'error';

/**
 * The app's connection to the server: sign-in settings, the OIDC session,
 * the typed API client and the signed-in user. One instance per tab.
 */
class AppSession {
	status = $state<Status>('loading');
	me = $state<Schema<'Me'> | null>(null);
	error = $state<string | null>(null);
	config = $state<Schema<'ClientConfig'> | null>(null);

	private oidc: OidcSession | null = null;
	private client: ApiClient | null = null;
	private started: Promise<void> | null = null;

	get api(): ApiClient {
		if (!this.client) throw new Error('the session has not started');
		return this.client;
	}

	/** POSTs to a route that answers with server-sent events. */
	stream(
		url: string,
		body: unknown,
		onEvent: (event: SseEvent) => void,
		signal?: AbortSignal
	): Promise<void> {
		return postEventStream({ url, body, auth: this.oidc ?? undefined, signal }, onEvent);
	}

	/**
	 * `fetch` with the signed-in user's token, retried once with a fresh
	 * token on 401. For libraries that bring their own requests (AI SDK).
	 */
	async authedFetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
		const send = (token: string | null) => {
			const headers = new Headers(init?.headers);
			setAuthHeaders(headers, token, this.oidc ?? undefined);
			return fetch(input, { ...init, headers });
		};
		let response = await send((await this.oidc?.token()) ?? null);
		if (response.status === 401 && this.oidc) {
			const token = await this.oidc.refresh();
			if (token) response = await send(token);
		}
		return response;
	}

	/** Loads the sign-in settings once and restores the session. */
	start(): Promise<void> {
		this.started ??= this.boot();
		return this.started;
	}

	private async boot(): Promise<void> {
		try {
			const anonymous = createApiClient();
			const { data: config } = await anonymous.GET('/api/v1/client-config');
			if (!config) throw new Error('no sign-in settings');
			this.config = config;
			const origin = window.location.origin;
			this.oidc = new OidcSession({
				issuer: config.issuer,
				clientId: config.web_client_id,
				redirectUri: `${origin}/auth/callback`,
				postLogoutRedirectUri: `${origin}/`,
				scopes: config.scopes
			});
			this.client = createApiClient({ auth: this.oidc });
			this.oidc.onChange((signedIn) => {
				if (!signedIn) {
					this.me = null;
					this.status = 'signed-out';
				}
			});
			if (this.oidc.signedIn) {
				await this.loadMe();
			} else {
				this.status = 'signed-out';
			}
		} catch (error) {
			this.status = 'error';
			this.error = message(error);
		}
	}

	async loadMe(): Promise<void> {
		try {
			const { data } = await this.api.GET('/api/v1/me');
			this.me = data ?? null;
			this.status = data ? 'signed-in' : 'signed-out';
		} catch (error) {
			if (error instanceof ApiError && error.status === 401) {
				this.status = 'signed-out';
				return;
			}
			this.status = 'error';
			this.error = message(error);
		}
	}

	/** Sends the browser to the identity provider. */
	async signIn(
		returnTo = window.location.pathname + window.location.search,
		prompt?: 'create',
		company?: { scopes: string[]; email: string }
	): Promise<void> {
		await this.start();
		if (!this.oidc) return;
		const url = await this.oidc.signInUrl(returnTo, {
			prompt,
			scopes: company?.scopes,
			loginHint: company?.email
		});
		window.location.assign(url.toString());
	}

	/** Finishes sign-in on the callback page; returns where to go next. */
	async completeSignIn(url: URL): Promise<string> {
		await this.start();
		if (!this.oidc) throw new Error(this.error ?? 'sign-in is not available');
		const returnTo = await this.oidc.completeSignIn(url);
		await this.loadMe();
		return returnTo;
	}

	/** Ends the session here and at the identity provider. */
	async signOut(): Promise<void> {
		// Offline copies of projects must not outlive the session on this browser.
		await clearOffline().catch(() => undefined);
		const url = await this.oidc?.signOut();
		this.me = null;
		this.status = 'signed-out';
		if (url) window.location.assign(url.toString());
	}

	/** Drops the session without visiting the provider (after deletion). */
	forget(): void {
		void clearOffline().catch(() => undefined);
		void this.oidc?.signOut();
		this.me = null;
		this.status = 'signed-out';
	}
}

/** A readable message for any thrown value. */
export function message(error: unknown): string {
	if (error instanceof ApiError) return error.message;
	if (error instanceof Error) return error.message;
	return String(error);
}

export const session = new AppSession();
