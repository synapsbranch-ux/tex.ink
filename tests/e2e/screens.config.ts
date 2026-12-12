import { defineConfig } from '@playwright/test';

import base from './playwright.config.ts';

// Takes product screenshots: `pnpm exec playwright test -c screens.config.ts`.
// Not part of the test suite; images land in SCREENS_DIR (default screens-output/).
export default defineConfig({
	...base,
	testDir: './screens',
	outputDir: './screens-output/results',
	timeout: 300_000,
	use: { ...base.use, viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2 },
	projects: [{ name: 'chromium' }]
});
