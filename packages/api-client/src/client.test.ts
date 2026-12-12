import { describe, expect, it } from 'vitest';

import { createApiClient, type TokenSource } from './client';
import { ApiError } from './errors';

function tokens(initial: string, next: string | null): TokenSource & { refreshed: number } {
	let current = initial;
	const source = {
		refreshed: 0,
		token: async () => current,
		refresh: async () => {
			source.refreshed++;
			if (next) current = next;
			return next;
		}
	};
	return source;
}

const ok = (body: unknown) =>
	new Response(JSON.stringify(body), {
		status: 200,
		headers: { 'content-type': 'application/json' }
	});

describe('createApiClient', () => {
	it('sends the bearer token and returns typed data', async () => {
		const seen: string[] = [];
		const client = createApiClient({
			baseUrl: 'http://api.test',
			auth: tokens('t1', null),
			fetch: async (input) => {
				const request = input as Request;
				seen.push(request.headers.get('authorization') ?? '');
				return ok({ items: [] });
			}
		});
		const { data } = await client.GET('/api/v1/plans');
		expect(data).toEqual({ items: [] });
		expect(seen).toEqual(['Bearer t1']);
	});

	it('retries once with a fresh token after a 401, resending the body', async () => {
		const seen: { auth: string | null; body: string }[] = [];
		const auth = tokens('old', 'new');
		const client = createApiClient({
			baseUrl: 'http://api.test',
			auth,
			fetch: async (input) => {
				const request = input as Request;
				seen.push({ auth: request.headers.get('authorization'), body: await request.text() });
				return request.headers.get('authorization') === 'Bearer new'
					? ok({ id: 'p1' })
					: new Response(
							JSON.stringify({ error: { code: 'unauthenticated', message: 'expired' } }),
							{ status: 401, headers: { 'content-type': 'application/json' } }
						);
			}
		});
		const { data } = await client.POST('/api/v1/projects', { body: { name: 'Thesis' } });
		expect(data).toEqual({ id: 'p1' });
		expect(auth.refreshed).toBe(1);
		expect(seen.map((s) => s.auth)).toEqual(['Bearer old', 'Bearer new']);
		expect(seen[1]?.body).toContain('Thesis');
	});

	it('throws ApiError with the stable code', async () => {
		const client = createApiClient({
			baseUrl: 'http://api.test',
			fetch: async () =>
				new Response(
					JSON.stringify({
						error: { code: 'limit_reached', message: 'too many', limit: 'max_projects' }
					}),
					{ status: 403, headers: { 'content-type': 'application/json' } }
				)
		});
		const error = await client.GET('/api/v1/plans').catch((e: unknown) => e);
		expect(error).toBeInstanceOf(ApiError);
		expect((error as ApiError).code).toBe('limit_reached');
		expect((error as ApiError).limit).toBe('max_projects');
		expect((error as ApiError).status).toBe(403);
	});

	it('times out slow requests', async () => {
		const client = createApiClient({
			baseUrl: 'http://api.test',
			timeoutMs: 50,
			fetch: (input) =>
				new Promise((_, reject) => {
					(input as Request).signal.addEventListener('abort', () =>
						reject(new DOMException('aborted', 'AbortError'))
					);
				})
		});
		const error = await client.GET('/api/v1/plans').catch((e: unknown) => e);
		expect((error as ApiError).code).toBe('timeout');
	});

	it('reports unreachable servers as network errors', async () => {
		const client = createApiClient({
			baseUrl: 'http://api.test',
			fetch: async () => {
				throw new TypeError('fetch failed');
			}
		});
		const error = await client.GET('/api/v1/plans').catch((e: unknown) => e);
		expect((error as ApiError).code).toBe('network');
	});
});
