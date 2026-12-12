// The editor's spellchecker: Hunspell in a worker, plus the member's
// personal dictionary kept on the server.
import type { SpellChecker } from '@texink/editor';

import { session } from '#lib/session.svelte.ts';

import type { SpellRequest, SpellResponse } from './spell.worker.ts';

type Pending = { resolve: (v: string[]) => void; reject: (e: Error) => void };

let worker: Worker | null = null;
let seq = 0;
const pending = new Map<number, Pending>();
const listeners = new Set<() => void>();
let personalLoaded: Promise<void> | null = null;

type Body = SpellRequest extends infer R
	? R extends { id: number }
		? Omit<R, 'id'>
		: never
	: never;

function call(body: Body): Promise<string[]> {
	if (!worker) {
		worker = new Worker(new URL('./spell.worker.ts', import.meta.url), { type: 'module' });
		worker.onmessage = (event: MessageEvent<SpellResponse>) => {
			const p = pending.get(event.data.id);
			if (!p) return;
			pending.delete(event.data.id);
			if (event.data.error) p.reject(new Error(event.data.error));
			else p.resolve(event.data.result ?? []);
		};
	}
	const id = ++seq;
	return new Promise((resolve, reject) => {
		pending.set(id, { resolve, reject });
		worker?.postMessage({ ...body, id });
	});
}

/** Loads the personal dictionary into the worker once per page. */
function loadPersonal(): Promise<void> {
	personalLoaded ??= session.api
		.GET('/api/v1/me/dictionary')
		.then(({ data }) => call({ type: 'personal', words: data?.words ?? [] }))
		.then(() => undefined)
		.catch(() => undefined);
	return personalLoaded;
}

/** A spellchecker for `lang` (`en` or `fr`). */
export function spellChecker(lang: string): SpellChecker {
	return {
		async check(words) {
			await loadPersonal();
			return call({ type: 'check', lang, words });
		},
		suggest: (word) => call({ type: 'suggest', lang, word }),
		async add(word) {
			await call({ type: 'personal', words: [word] });
			await session.api.POST('/api/v1/me/dictionary', { body: { word } }).catch(() => undefined);
			for (const l of listeners) l();
		},
		onChange(listener) {
			listeners.add(listener);
			return () => listeners.delete(listener);
		}
	};
}
