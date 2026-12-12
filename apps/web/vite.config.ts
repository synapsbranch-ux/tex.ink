import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import tailwindcss from '@tailwindcss/vite';
import { defineConfig } from 'vitest/config';

export default defineConfig({
	plugins: [
		tailwindcss(),
		// The app is a single-page application served by texink-server, which
		// answers every unknown path with index.html.
		sveltekit({ adapter: adapter({ fallback: 'index.html' }) })
	],
	server: {
		proxy: { '/api': process.env.TEXINK_API ?? 'http://localhost:8080' }
	},
	test: {
		environment: 'jsdom',
		include: ['src/**/*.test.ts']
	}
});
