import { describe, expect, it } from 'vitest';

import { browserName } from './help.svelte.ts';

describe('browserName', () => {
	it('names the browser and system without the full string', () => {
		expect(
			browserName('Mozilla/5.0 (Macintosh; Intel Mac OS X 14_5) Gecko/20100101 Firefox/133.0')
		).toBe('Firefox 133 on macOS');
		expect(
			browserName(
				'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/131.0 Safari/537.36 Edg/131.0'
			)
		).toBe('Edge 131 on Windows');
		expect(browserName('curl/8')).toBe('Another browser on another system');
	});
});
