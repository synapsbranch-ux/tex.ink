import { describe, expect, it } from 'vitest';

import { formatBytes, formatLimit, formatRelative } from './format';

describe('formatBytes', () => {
	it('picks a readable unit', () => {
		expect(formatBytes(0)).toBe('0 B');
		expect(formatBytes(1536)).toBe('1.5 KB');
		expect(formatBytes(5 * 1024 ** 3)).toBe('5.0 GB');
		expect(formatBytes(20 * 1024 ** 3)).toBe('20 GB');
	});
});

describe('formatRelative', () => {
	const now = Date.parse('2026-12-12T12:00:00Z');
	it('says how long ago', () => {
		expect(formatRelative('2026-12-12T11:59:30Z', now)).toBe('30 seconds ago');
		expect(formatRelative('2026-12-12T10:00:00Z', now)).toBe('2 hours ago');
		expect(formatRelative('2026-12-11T12:00:00Z', now)).toBe('yesterday');
	});
});

describe('formatLimit', () => {
	it('treats null as unlimited', () => {
		expect(formatLimit(null)).toBe('Unlimited');
		expect(formatLimit(3)).toBe('3');
	});
});
