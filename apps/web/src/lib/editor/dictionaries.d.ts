declare module 'virtual:dictionaries' {
	/** URLs of each language's Hunspell files. */
	const urls: Record<string, { aff: string; dic: string }>;
	export default urls;
}

declare module 'hunspell-wasm/wasm/hunspell.js' {
	export default function initializer(options?: {
		locateFile?: (path: string) => string;
	}): Promise<unknown>;
}
