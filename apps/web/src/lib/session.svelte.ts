import {
	ApiError,
	createApiClient,
	OidcSession,
	postEventStream,
	setAuthHeaders,
	type ApiClient,
	type Schema,
	type SseEvent,
	type TokenSource
} from '@texink/api-client';
import { clearOffline } from '@texink/collab-client';

type Status = 'loading' | 'signed-out' | 'signed-in' | 'error';

/** Where an operator's "view as" session waits in this tab. */
export const VIEW_AS_KEY = 'texink-view-as';

/** An operator seeing the app as a customer: read-only, until a time. */
export interface ViewAs {
	name: string;
	until: string;
}

/** A fixed token: an operator's view-as session. Never refreshed. */
class ViewToken implements TokenSource {
	constructor(private readonly value: string) {}
	token(): Promise<string | null> {
		return Promise.resolve(this.value);
	}
	refresh(): Promise<string | null> {
		return Promise.resolve(null);
	}
}

function storedView(): (ViewAs & { token: string }) | null {
	try {
		const raw = sessionStorage.getItem(VIEW_AS_KEY);
		if (!raw) return null;
		const v = JSON.parse(raw) as ViewAs & { token: string };
		if (!v.token || new Date(v.until).getTime() <= Date.now()) {
			sessionStorage.removeItem(VIEW_AS_KEY);
			return null;
		}
		return v;
	} catch {
		return null;
	}
}

/**
 * The app's connection to the server: sign-in settings, the OIDC session,
 * the typed API client and the signed-in user. One instance per tab.
 */
class AppSession {
	status = $state<Status>('loading');
	me = $state<Schema<'Me'> | null>(null);
	error = $state<string | null>(null);
	config = $state<Schema<'ClientConfig'> | null>(null);
	/** Set while an operator views this account read-only. */
	viewAs = $state<ViewAs | null>(null);

	private oidc: OidcSession | null = null;
	/** The token source requests use: the OIDC session, or a view token. */
	private auth: TokenSource | null = null;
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
		return postEventStream({ url, body, auth: this.auth ?? undefined, signal }, onEvent);
	}

	/**
	 * `fetch` with the signed-in user's token, retried once with a fresh
	 * token on 401. For libraries that bring their own requests (AI SDK).
	 */
	async authedFetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
		const send = (token: string | null) => {
			const headers = new Headers(init?.headers);
			setAuthHeaders(headers, token, this.auth ?? undefined);
			return fetch(input, { ...init, headers });
		};
		let response = await send((await this.auth?.token()) ?? null);
		if (response.status === 401 && this.auth) {
			const token = await this.auth.refresh();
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
			const view = storedView();
			if (view) {
				this.viewAs = { name: view.name, until: view.until };
				this.auth = new ViewToken(view.token);
				this.client = createApiClient({ auth: this.auth });
				await this.loadMe();
				if (this.status !== 'signed-in') this.dropView();
				return;
			}
			const origin = window.location.origin;
			this.oidc = new OidcSession({
				issuer: config.issuer,
				clientId: config.web_client_id,
				redirectUri: `${origin}/auth/callback`,
				postLogoutRedirectUri: `${origin}/`,
				scopes: config.scopes
			});
			this.auth = this.oidc;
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

	/** Ends an operator's view: the server forgets the token, the tab its copy. */
	async endView(): Promise<void> {
		try {
			await this.client?.DELETE('/api/v1/view-as');
		} catch {
			// It ends on its own anyway.
		}
		this.dropView();
		window.close();
		// Tabs a script did not open stay open: show that it ended.
		window.location.replace('/');
	}

	private dropView(): void {
		sessionStorage.removeItem(VIEW_AS_KEY);
		this.viewAs = null;
		this.me = null;
		this.status = 'signed-out';
	}

	/** Ends the session here and at the identity provider. */
	async signOut(): Promise<void> {
		if (this.viewAs) return this.endView();
		// Offline copies of projects must not outlive the session on this browser.
		await clearOffline().catch(() => undefined);
		const url = await this.oidc?.signOut();
		this.me = null;
		this.status = 'signed-out';
		if (url) window.location.assign(url.toString());
	}

	/** Drops the session without visiting the provider (after deletion). */
	forget(): void {
		if (this.viewAs) return this.dropView();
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
