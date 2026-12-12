import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import tailwindcss from '@tailwindcss/vite';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';
import type { Plugin } from 'vite';
import { defineConfig } from 'vitest/config';

/**
 * Serves and emits the spellcheck dictionaries as
 * `/dictionaries/<lang>-<version>.{aff,dic}`, straight from their npm
 * packages. The version in the name lets them be cached for good.
 */
function dictionaries(): Plugin {
	const require = createRequire(import.meta.url);
	const files = new Map<string, string>();
	for (const lang of ['en', 'fr']) {
		const pkg = `dictionary-${lang}`;
		const dir = dirname(require.resolve(pkg));
		const { version } = JSON.parse(readFileSync(join(dir, 'package.json'), 'utf8')) as {
			version: string;
		};
		for (const ext of ['aff', 'dic']) {
			files.set(`dictionaries/${lang}-${version}.${ext}`, join(dir, `index.${ext}`));
		}
	}
	let ssr = false;
	return {
		name: 'texink-dictionaries',
		configResolved(config) {
			ssr = !!config.build.ssr;
		},
		resolveId(id) {
			return id === 'virtual:dictionaries' ? '\0virtual:dictionaries' : null;
		},
		load(id) {
			if (id !== '\0virtual:dictionaries') return null;
			const urls: Record<string, { aff: string; dic: string }> = {};
			for (const name of files.keys()) {
				const [, lang, ext] = /dictionaries\/(\w+)-.*\.(aff|dic)$/.exec(name) ?? [];
				if (!lang || !ext) continue;
				urls[lang] ??= { aff: '', dic: '' };
				urls[lang][ext as 'aff' | 'dic'] = `/${name}`;
			}
			return `export default ${JSON.stringify(urls)};`;
		},
		configureServer(server) {
			server.middlewares.use((req, res, next) => {
				const file = files.get((req.url ?? '').replace(/^\//, '').split('?')[0] ?? '');
				if (!file) return next();
				res.setHeader('content-type', 'text/plain; charset=utf-8');
				res.end(readFileSync(file));
			});
		},
		generateBundle() {
			if (ssr) return;
			for (const [fileName, file] of files) {
				this.emitFile({ type: 'asset', fileName, source: readFileSync(file) });
			}
		}
	};
}

export default defineConfig({
	plugins: [
		tailwindcss(),
		dictionaries(),
		// The app is a single-page application served by texink-server, which
		// answers every unknown path with index.html.
		sveltekit({ adapter: adapter({ fallback: 'index.html' }) })
	],
	worker: { format: 'es', plugins: () => [dictionaries()] },
	server: {
		proxy: { '/api': process.env.TEXINK_API ?? 'http://localhost:8080' }
	},
	test: {
		environment: 'jsdom',
		include: ['src/**/*.test.ts']
	}
});
