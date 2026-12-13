import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import tailwindcss from '@tailwindcss/vite';
import { defineConfig } from 'vitest/config';

export default defineConfig({
	plugins: [
		tailwindcss(),
		// A single-page application served by texink-server under /admin, which
		// answers every unknown path there with index.html. Asset paths are
		// absolute so deep links load them from the right place.
		sveltekit({
			adapter: adapter({ fallback: 'index.html' }),
			paths: { base: '/admin', relative: false }
		})
	],
	server: {
		proxy: { '/api': process.env.TEXINK_API ?? 'http://localhost:8080' }
	},
	test: {
		environment: 'jsdom',
		include: ['src/**/*.test.ts']
	}
});
