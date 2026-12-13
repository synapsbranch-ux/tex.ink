import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

import { parse } from 'smol-toml';

// The starter templates, read from the repository's `templates/` folder at
// build time (the same folder the server embeds).

export interface Template {
	slug: string;
	name: string;
	description: string;
	category: string;
	tags: string[];
	compiler: string;
	pages: number;
	/** Project files, for the "What's inside" list. */
	files: string[];
}

function filesOf(dir: string, prefix = ''): string[] {
	return readdirSync(dir, { withFileTypes: true }).flatMap((entry) =>
		entry.isDirectory()
			? filesOf(join(dir, entry.name), `${prefix}${entry.name}/`)
			: [`${prefix}${entry.name}`]
	);
}

let cache: Template[] | null = null;

export function templates(): Template[] {
	cache ??= readdirSync(__TEMPLATES_DIR__, { withFileTypes: true })
		.filter((entry) => entry.isDirectory())
		.map((entry) => {
			const dir = join(__TEMPLATES_DIR__, entry.name);
			const meta = parse(readFileSync(join(dir, 'template.toml'), 'utf8')) as Record<
				string,
				unknown
			>;
			const preview = JSON.parse(readFileSync(join(dir, 'preview.json'), 'utf8')) as {
				pages: number;
			};
			return {
				slug: entry.name,
				name: String(meta.name),
				description: String(meta.description),
				category: String(meta.category),
				tags: Array.isArray(meta.tags) ? meta.tags.map(String) : [],
				compiler: String(meta.compiler ?? 'pdflatex'),
				pages: preview.pages,
				files: filesOf(join(dir, 'files')).sort()
			};
		})
		.sort((a, b) => a.category.localeCompare(b.category) || a.name.localeCompare(b.name));
	return cache;
}

export function template(slug: string): Template | undefined {
	return templates().find((t) => t.slug === slug);
}

/** A template's built asset (`thumbnail.png` or `preview.pdf`). */
export function templateAsset(slug: string, name: 'thumbnail.png' | 'preview.pdf'): Buffer {
	if (!template(slug)) throw new Error(`unknown template ${slug}`);
	return readFileSync(join(__TEMPLATES_DIR__, slug, name));
}
