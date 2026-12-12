import { defineConfig } from '@playwright/test';

import base from './playwright.config.ts';

// Records the product walkthrough video: `pnpm exec playwright test -c demo.config.ts`.
// Not part of the test suite; the video lands in demo-output/.
export default defineConfig({
	...base,
	testDir: './demo',
	outputDir: './demo-output',
	timeout: 600_000,
	use: {
		...base.use,
		viewport: { width: 1440, height: 900 },
		video: { mode: 'on', size: { width: 1440, height: 900 } },
		launchOptions: {
			...(base.use?.launchOptions ?? {}),
			slowMo: 60
		}
	},
	projects: [{ name: 'chromium' }]
});
