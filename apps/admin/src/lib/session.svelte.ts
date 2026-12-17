import { resolve } from '$app/paths';
import {
	ApiError,
	createApiClient,
	OidcSession,
	setAuthHeaders,
	type ApiClient,
	type Schema,
	type SessionStore
} from '@texink/api-client';

type Status = 'loading' | 'signed-out' | 'signed-in' | 'forbidden' | 'needs-mfa' | 'error';

/** sessionStorage under its own prefix, so the console's tokens never mix
 * with the web app's when both are open in one tab. */
const adminStore: SessionStore = {
	get: (key) => globalThis.sessionStorage?.getItem(`admin:${key}`) ?? null,
	set: (key, value) => globalThis.sessionStorage?.setItem(`admin:${key}`, value),
	remove: (key) => globalThis.sessionStorage?.removeItem(`admin:${key}`)
};

/**
 * The console's connection to the server. The admin API refuses sessions
 * without the `admin` role or without a second factor; `status` tells the
 * layout which of those applies.
 */
class AdminSession {
	status = $state<Status>('loading');
	me = $state<Schema<'Me'> | null>(null);
	error = $state<string | null>(null);

	private oidc: OidcSession | null = null;
	private client: ApiClient | null = null;
	private started: Promise<void> | null = null;

	get api(): ApiClient {
		if (!this.client) throw new Error('the session has not started');
		return this.client;
	}

	/** `fetch` with the operator's token, for downloads such as CSV. */
	async authedFetch(url: string, init: RequestInit = {}): Promise<Response> {
		const headers = new Headers(init.headers);
		setAuthHeaders(headers, (await this.oidc?.token()) ?? null, this.oidc ?? undefined);
		return fetch(url, { ...init, headers });
	}

	start(): Promise<void> {
		this.started ??= this.boot();
		return this.started;
	}

	private async boot(): Promise<void> {
		try {
			const { data: config } = await createApiClient().GET('/api/v1/client-config');
			if (!config) throw new Error('no sign-in settings');
			const origin = window.location.origin;
			this.oidc = new OidcSession(
				{
					issuer: config.issuer,
					clientId: config.web_client_id,
					redirectUri: `${origin}${resolve('/auth/callback')}`,
					postLogoutRedirectUri: `${origin}${resolve('/')}`,
					scopes: config.scopes
				},
				{ store: adminStore }
			);
			this.client = createApiClient({ auth: this.oidc });
			this.oidc.onChange((signedIn) => {
				if (!signedIn) {
					this.me = null;
					this.status = 'signed-out';
				}
			});
			if (this.oidc.signedIn) await this.check();
			else this.status = 'signed-out';
		} catch (error) {
			this.status = 'error';
			this.error = message(error);
		}
	}

	/** Loads the operator and asks the admin API whether it lets them in. */
	async check(): Promise<void> {
		try {
			const { data } = await this.api.GET('/api/v1/me');
			this.me = data ?? null;
			if (!data) {
				this.status = 'signed-out';
				return;
			}
			if (data.admin) {
				this.status = 'signed-in';
				return;
			}
			// Not admin in this session: no role at all, or no second factor.
			try {
				await this.api.GET('/api/v1/admin/overview');
				this.status = 'signed-in';
			} catch (error) {
				this.status =
					error instanceof ApiError && /second factor/i.test(error.message)
						? 'needs-mfa'
						: 'forbidden';
			}
		} catch (error) {
			if (error instanceof ApiError && error.status === 401) {
				this.status = 'signed-out';
				return;
			}
			this.status = 'error';
			this.error = message(error);
		}
	}

	/** Sends the browser to the identity provider. `fresh` asks it to sign
	 * in again (to add a second factor). */
	async signIn(returnTo = window.location.pathname + window.location.search, fresh = false) {
		await this.start();
		if (!this.oidc) return;
		const url = await this.oidc.signInUrl(returnTo, fresh ? { prompt: 'login' } : {});
		window.location.assign(url.toString());
	}

	async completeSignIn(url: URL): Promise<string> {
		await this.start();
		if (!this.oidc) throw new Error(this.error ?? 'sign-in is not available');
		const returnTo = await this.oidc.completeSignIn(url);
		await this.check();
		return returnTo;
	}

	async signOut(): Promise<void> {
		const url = await this.oidc?.signOut();
		this.me = null;
		this.status = 'signed-out';
		if (url) window.location.assign(url.toString());
	}
}

/** A readable message for any thrown value. */
export function message(error: unknown): string {
	if (error instanceof ApiError) return error.message;
	if (error instanceof Error) return error.message;
	return String(error);
}

export const session = new AdminSession();
