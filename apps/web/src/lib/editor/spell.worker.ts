// Hunspell (WebAssembly) in a worker: loads a language's dictionary on
// first use and answers check/suggest requests from the editor.
import { Hunspell } from 'hunspell-wasm';
import initializer from 'hunspell-wasm/wasm/hunspell.js';
import wasmUrl from 'hunspell-wasm/wasm/hunspell.wasm?url';
import urls from 'virtual:dictionaries';

export type SpellRequest =
	| { id: number; type: 'check'; lang: string; words: string[] }
	| { id: number; type: 'suggest'; lang: string; word: string }
	| { id: number; type: 'personal'; words: string[] };

export type SpellResponse = { id: number; result?: string[]; error?: string };

let wasm: Promise<unknown> | null = null;
const spellers = new Map<string, Promise<Hunspell>>();
let personal: string[] = [];

async function speller(lang: string): Promise<Hunspell> {
	let found = spellers.get(lang);
	if (!found) {
		const files = urls[lang];
		if (!files) throw new Error(`no dictionary for ${lang}`);
		found = (async () => {
			wasm ??= initializer({ locateFile: () => wasmUrl });
			const [module, aff, dic] = await Promise.all([
				wasm,
				fetch(files.aff).then((r) => r.text()),
				fetch(files.dic).then((r) => r.text())
			]);
			const h = new Hunspell(module as never, aff, dic);
			for (const w of personal) h.addWord(w);
			return h;
		})();
		spellers.set(lang, found);
	}
	return found;
}

self.onmessage = async (event: MessageEvent<SpellRequest>) => {
	const req = event.data;
	try {
		let result: string[] = [];
		if (req.type === 'check') {
			const h = await speller(req.lang);
			result = req.words.filter((w) => !h.testSpelling(w));
		} else if (req.type === 'suggest') {
			const h = await speller(req.lang);
			result = h.getSpellingSuggestions(req.word).slice(0, 8);
		} else {
			const added = req.words.filter((w) => !personal.includes(w));
			personal = [...personal, ...added];
			for (const h of spellers.values()) {
				const ready = await h;
				for (const w of added) ready.addWord(w);
			}
		}
		self.postMessage({ id: req.id, result } satisfies SpellResponse);
	} catch (e) {
		self.postMessage({ id: req.id, error: String(e) } satisfies SpellResponse);
	}
};
