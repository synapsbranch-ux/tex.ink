import { ApiError } from './errors';
import { setAuthHeaders, type TokenSource } from './client';

/** One server-sent event. */
export interface SseEvent {
	event: string;
	data: string;
}

/** Splits a server-sent event stream into events; feed it text as it arrives. */
export class SseParser {
	private buffer = '';
	private name = '';
	private data: string[] = [];

	push(text: string): SseEvent[] {
		this.buffer += text;
		const events: SseEvent[] = [];
		let end: number;
		while ((end = this.buffer.indexOf('\n')) >= 0) {
			const line = this.buffer.slice(0, end).replace(/\r$/, '');
			this.buffer = this.buffer.slice(end + 1);
			if (line === '') {
				if (this.data.length)
					events.push({ event: this.name || 'message', data: this.data.join('\n') });
				this.name = '';
				this.data = [];
			} else if (line.startsWith('data:')) {
				this.data.push(line.slice(5).replace(/^ /, ''));
			} else if (line.startsWith('event:')) {
				this.name = line.slice(6).trim();
			}
			// Comments (":") and other fields are ignored.
		}
		return events;
	}
}

export interface EventStreamOptions {
	/** Path such as `/api/v1/projects/…/ai/quick`, or a full URL. */
	url: string;
	body: unknown;
	auth?: TokenSource;
	signal?: AbortSignal;
	fetch?: typeof globalThis.fetch;
	/** Time allowed for the response to start. Default 30 s. */
	connectTimeoutMs?: number;
}

/**
 * POSTs JSON and reads a server-sent event stream, calling `onEvent` for
 * each event until the stream ends. A refused request throws {@link ApiError}
 * like the typed client does. Unlike the typed client there is no time limit
 * on the whole stream, only on its start.
 */
export async function postEventStream(
	options: EventStreamOptions,
	onEvent: (event: SseEvent) => void
): Promise<void> {
	const baseFetch = options.fetch ?? globalThis.fetch.bind(globalThis);
	const send = async (token: string | null): Promise<Response> => {
		const headers = new Headers({
			'content-type': 'application/json',
			accept: 'text/event-stream'
		});
		setAuthHeaders(headers, token, options.auth);
		const started = new AbortController();
		const timer = setTimeout(() => started.abort(), options.connectTimeoutMs ?? 30_000);
		const signal = options.signal
			? AbortSignal.any([options.signal, started.signal])
			: started.signal;
		try {
			return await baseFetch(options.url, {
				method: 'POST',
				headers,
				body: JSON.stringify(options.body),
				signal
			});
		} catch (error) {
			if (options.signal?.aborted) throw error;
			if (started.signal.aborted) throw new ApiError('timeout', 'no answer from the server', 0);
			throw new ApiError('network', 'the server could not be reached', 0);
		} finally {
			clearTimeout(timer);
		}
	};
	let response = await send((await options.auth?.token()) ?? null);
	if (response.status === 401 && options.auth) {
		const token = await options.auth.refresh();
		if (token) response = await send(token);
	}
	if (!response.ok || !response.body) {
		const body: unknown = await response.json().catch(() => null);
		throw ApiError.fromResponse(response, body);
	}
	const reader = response.body.pipeThrough(new TextDecoderStream()).getReader();
	const parser = new SseParser();
	for (;;) {
		const { value, done } = await reader.read();
		if (done) break;
		for (const event of parser.push(value)) onEvent(event);
	}
	for (const event of parser.push('\n\n')) onEvent(event);
}
