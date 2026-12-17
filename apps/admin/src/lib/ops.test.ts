import { describe, expect, it } from 'vitest';

import { daysUntil, describeRules, percentOf } from './ops.ts';

describe('ops helpers', () => {
	it('describes flag rules', () => {
		const base = { everyone: false, percent: 0, plans: [], forced_on: 0, forced_off: 0 };
		expect(describeRules(base)).toBe('Nobody yet');
		expect(describeRules({ ...base, everyone: true })).toBe('Everyone');
		expect(describeRules({ ...base, plans: ['pro'], percent: 10, forced_on: 2 })).toBe(
			'Plans: pro · 10% of accounts · 2 accounts forced on'
		);
	});

	it('counts days and shares', () => {
		const now = Date.parse('2026-12-17T12:00:00Z');
		expect(daysUntil('2026-12-20T13:00:00Z', now)).toBe(3);
		expect(daysUntil('2026-12-16T12:00:00Z', now)).toBe(-1);
		expect(percentOf(1, 4)).toBe('25%');
		expect(percentOf(1, 0)).toBe('–');
	});
});
