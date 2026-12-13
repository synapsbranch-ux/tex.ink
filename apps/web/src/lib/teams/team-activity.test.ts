import { describe, expect, it } from 'vitest';
import { activityContext, describeActivity } from './team-activity';

const row = (over: Record<string, unknown>) =>
	({
		created_at: '2026-12-13T10:00:00Z',
		project: null,
		actor: 'Ada',
		action: 'member_invited',
		subject: 'bob@uni.fr',
		role: null,
		detail: null,
		...over
	}) as unknown as Parameters<typeof describeActivity>[0];

describe('team activity', () => {
	it('reads as a sentence', () => {
		expect(describeActivity(row({}))).toBe('Ada invited bob@uni.fr');
		expect(describeActivity(row({ action: 'something_new' }))).toBe('Ada something new');
	});

	it('has no actor for billing changes', () => {
		const a = row({
			actor: null,
			action: 'subscription_changed',
			detail: 'team, active, 12 seats'
		});
		expect(describeActivity(a)).toBe('Billing: the plan changed');
		expect(activityContext(a)).toBe('team, active, 12 seats');
	});

	it('joins project and role', () => {
		expect(activityContext(row({ project: 'Thesis', role: 'editor' }))).toBe(
			'in Thesis · as editor'
		);
	});
});
