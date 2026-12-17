import { describe, expect, it } from 'vitest';

import { cleanFilter, describeFilter, npsOf } from './crm.ts';

describe('crm helpers', () => {
	it('cleans and describes filters', () => {
		const f = cleanFilter({ q: '', plans: [], paying: true, inactive_for_days: 30 });
		expect(f).toEqual({ paying: true, inactive_for_days: 30 });
		expect(describeFilter(f)).toBe('paying, inactive 30+ days');
		expect(describeFilter({})).toBe('Everyone');
	});

	it('computes NPS', () => {
		expect(npsOf({ responses: 0, promoters: 0, detractors: 0 })).toBeNull();
		expect(npsOf({ responses: 10, promoters: 5, detractors: 2 })).toBe(30);
	});
});
