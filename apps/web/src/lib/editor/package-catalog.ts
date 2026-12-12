import type { CatalogPackage } from '@texink/editor';

import { session } from '#lib/session.svelte.ts';

const cache = new Map<string, Promise<CatalogPackage[]>>();

/**
 * `\usepackage{` completion from the TeX Live catalog: the `.sty` names that
 * start with what was typed, each with its package's title. Answers are kept
 * for the session (the catalog changes only when an operator re-imports it).
 */
export function searchPackageCatalog(prefix: string): Promise<CatalogPackage[]> {
	const key = prefix.toLowerCase();
	let found = cache.get(key);
	if (!found) {
		found = fetchPackages(key);
		cache.set(key, found);
		found.catch(() => cache.delete(key));
	}
	return found;
}

async function fetchPackages(prefix: string): Promise<CatalogPackage[]> {
	const { data, error } = await session.api.GET('/api/v1/tex-packages', {
		params: { query: { q: prefix, limit: 30 } }
	});
	if (error || !data) throw new Error('catalog search failed');
	const out = new Map<string, CatalogPackage>();
	for (const p of data) {
		for (const file of p.provides) {
			if (!file.endsWith('.sty')) continue;
			const name = file.slice(0, -4);
			if (!name.toLowerCase().startsWith(prefix) || out.has(name)) continue;
			out.set(name, {
				name,
				detail: name === p.name ? p.title : `${p.name}: ${p.title}`,
				info: p.description
			});
		}
	}
	return [...out.values()];
}
