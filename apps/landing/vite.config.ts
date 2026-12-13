import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import tailwindcss from '@tailwindcss/vite';
import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vite';

// The public site is fully prerendered at build time. Where it links into
// the app, the API it reads plans from, and its own address come from the
// environment of the build.
const env = (name: string, fallback: string) => JSON.stringify(process.env[name] || fallback);

export default defineConfig({
	plugins: [
		tailwindcss(),
		sveltekit({
			adapter: adapter({ strict: true }),
			prerender: { entries: ['*', '/sitemap.xml', '/robots.txt'] }
		})
	],
	define: {
		__APP_URL__: env('TEXINK_APP_URL', 'https://app.tex.ink'),
		__SITE_URL__: env('TEXINK_SITE_URL', 'https://tex.ink'),
		__CONTACT_EMAIL__: env('TEXINK_CONTACT_EMAIL', 'hello@tex.ink'),
		__TEMPLATES_DIR__: JSON.stringify(fileURLToPath(new URL('../../templates', import.meta.url)))
	}
});
