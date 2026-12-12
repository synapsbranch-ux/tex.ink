import { describe, expect, it } from 'vitest';

import { ApiError } from './errors';
import { postEventStream, SseParser, type SseEvent } from './sse';

describe('SseParser', () => {
	it('parses events split anywhere, skipping comments', () => {
		const text =
			': keep-alive\n\nevent: delta\ndata: {"a":1}\n\nevent: done\r\ndata: x\r\ndata: y\r\n\r\n';
		for (let i = 0; i <= text.length; i++) {
			const p = new SseParser();
			const events = [...p.push(text.slice(0, i)), ...p.push(text.slice(i))];
			expect(events).toEqual([
				{ event: 'delta', data: '{"a":1}' },
				{ event: 'done', data: 'x\ny' }
			]);
		}
	});
});

function streamResponse(chunks: string[], status = 200): Response {
	const body = new ReadableStream<Uint8Array>({
		start(controller) {
			for (const c of chunks) controller.enqueue(new TextEncoder().encode(c));
			controller.close();
		}
	});
	return new Response(body, { status, headers: { 'content-type': 'text/event-stream' } });
}

describe('postEventStream', () => {
	it('sends the token and delivers events', async () => {
		const seen: Request[] = [];
		const events: SseEvent[] = [];
		await postEventStream(
			{
				url: 'http://x/api',
				body: { a: 1 },
				auth: { token: async () => 't1', refresh: async () => null },
				fetch: async (input, init) => {
					seen.push(new Request(input, init));
					return streamResponse(['event: delta\nda', 'ta: hi\n\nevent: done\ndata: {}\n\n']);
				}
			},
			(e) => events.push(e)
		);
		expect(seen[0]?.headers.get('authorization')).toBe('Bearer t1');
		expect(await seen[0]?.json()).toEqual({ a: 1 });
		expect(events.map((e) => e.event)).toEqual(['delta', 'done']);
	});

	it('refreshes once after a 401 and throws API errors', async () => {
		let calls = 0;
		const auth = { token: async () => 'old', refresh: async () => 'new' };
		await expect(
			postEventStream(
				{
					url: 'http://x/api',
					body: {},
					auth,
					fetch: async (_input, init) => {
						calls++;
						const token = new Headers(init?.headers).get('authorization');
						if (token === 'Bearer old') return new Response(null, { status: 401 });
						return new Response(
							JSON.stringify({ error: { code: 'insufficient_credits', message: 'no credits' } }),
							{ status: 402 }
						);
					}
				},
				() => undefined
			)
		).rejects.toMatchObject({
			code: 'insufficient_credits',
			status: 402
		} satisfies Partial<ApiError>);
		expect(calls).toBe(2);
	});
});
