import createClient, { type Client, type Middleware } from 'openapi-fetch';

import { ApiError } from './errors';
import type { paths } from './schema';

/** Supplies access tokens. `refresh` forces a new one after a 401. */
export interface TokenSource {
	/** A valid access token, or `null` when signed out. */
	token(): Promise<string | null>;
	/** Gets a new token; resolves to `null` when the session is over. */
	refresh(): Promise<string | null>;
	/** The session's ID token, sent as `x-id-token` (profile and `amr`). */
	idToken?(): string | null;
}

/** Sets the bearer token and, when the source has one, the ID token. */
export function setAuthHeaders(headers: Headers, token: string | null, auth?: TokenSource): void {
	if (!token) return;
	headers.set('authorization', `Bearer ${token}`);
	const idToken = auth?.idToken?.();
	if (idToken) headers.set('x-id-token', idToken);
}

export interface ApiClientOptions {
	/** Origin of the server, such as `https://tex.ink`. Empty: same origin. */
	baseUrl?: string;
	auth?: TokenSource;
	/** Per-request time limit. Default 15 s. */
	timeoutMs?: number;
	fetch?: typeof globalThis.fetch;
}

export type ApiClient = Client<paths>;

const DEFAULT_TIMEOUT_MS = 15_000;

/**
 * A typed client for every API route. Requests carry the bearer token,
 * time out, retry once with a fresh token after a 401, and throw
 * {@link ApiError} for any non-2xx answer.
 */
export function createApiClient(options: ApiClientOptions = {}): ApiClient {
	const timeoutMs = options.timeoutMs ?? DEFAULT_TIMEOUT_MS;
	const baseFetch = options.fetch ?? globalThis.fetch.bind(globalThis);
	const auth = options.auth;

	const fetchWithPolicy = async (input: Request): Promise<Response> => {
		const timeout = AbortSignal.timeout(timeoutMs);
		const signal = AbortSignal.any([input.signal, timeout]);
		const send = async (request: Request): Promise<Response> => {
			try {
				return await baseFetch(new Request(request, { signal }));
			} catch (error) {
				if (timeout.aborted) {
					throw new ApiError('timeout', `no answer within ${timeoutMs / 1000} s`, 0);
				}
				if (input.signal.aborted) throw error;
				throw new ApiError('network', 'the server could not be reached', 0);
			}
		};
		// Keep a copy: a body can be read only once, and a 401 retry resends it.
		const retryCopy = auth ? input.clone() : null;
		const response = await send(input);
		if (response.status === 401 && retryCopy) {
			const token = await auth?.refresh();
			if (token) {
				const headers = new Headers(retryCopy.headers);
				setAuthHeaders(headers, token, auth);
				return send(new Request(retryCopy, { headers }));
			}
		}
		return response;
	};

	const client = createClient<paths>({
		baseUrl: options.baseUrl ?? '',
		fetch: fetchWithPolicy
	});

	const middleware: Middleware = {
		async onRequest({ request }) {
			if (auth) {
				setAuthHeaders(request.headers, await auth.token(), auth);
			}
			return request;
		},
		async onResponse({ response }) {
			if (response.ok) return response;
			const body: unknown = await response
				.clone()
				.json()
				.catch(() => null);
			throw ApiError.fromResponse(response, body);
		}
	};
	client.use(middleware);
	return client;
}
