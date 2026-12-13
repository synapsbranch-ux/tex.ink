import { describe as group, expect, it } from 'vitest';
import { actionName, describe } from './audit';
import { formatCompact, formatCredits, formatDuration, formatUsd } from './format';

group('format', () => {
	it('keeps small counts in full and compacts large ones', () => {
		expect(formatCompact(9_999)).toBe('9,999');
		expect(formatCompact(12_900)).toBe('12.9K');
	});

	it('formats money, durations and credits', () => {
		expect(formatUsd(12_340_000)).toBe('$12.34');
		expect(formatUsd(4_200)).toBe('$0.0042');
		expect(formatDuration(850)).toBe('850 ms');
		expect(formatDuration(4_200)).toBe('4.2 s');
		expect(formatDuration(null)).toBe('–');
		expect(formatCredits(1_500)).toBe('1.5');
	});
});

group('audit', () => {
	it('names actions and describes rows', () => {
		expect(actionName('user.ban')).toBe('Banned');
		expect(actionName('something.else')).toBe('something.else');
		const row = {
			action: 'credits.grant',
			target_label: 'ada@example.com',
			target_id: 'x',
			detail: { credits: 50, reason: 'Support' }
		} as unknown as Parameters<typeof describe>[0];
		expect(describe(row)).toBe('Granted 50 credits to ada@example.com: Support');
	});
});
