import type { Schema } from '@texink/api-client';

const ACTIONS: Record<string, string> = {
	'user.ban': 'Banned',
	'user.unban': 'Lifted the ban on',
	'credits.grant': 'Granted credits to',
	'plan.grant': 'Granted a plan to',
	'plan.revoke': 'Revoked a plan grant of',
	'plan.update': 'Changed the plan',
	'plan.create': 'Created the plan',
	'banner.publish': 'Published a banner:',
	'banner.end': 'Ended the banner:',
	'user.view_as': 'Viewed the app as',
	'note.add': 'Added a note on',
	'note.edit': 'Edited a note on',
	'note.delete': 'Deleted a note on'
};

/** A readable name for an action: `user.ban` → `Banned`. */
export function actionName(action: string): string {
	return ACTIONS[action] ?? action;
}

function str(value: unknown): string {
	return typeof value === 'string' || typeof value === 'number' ? String(value) : '';
}

/** One sentence for an audit row. */
export function describe(e: Schema<'AuditEntry'>): string {
	const d = (e.detail ?? {}) as Record<string, unknown>;
	const target = e.target_label || e.target_id;
	switch (e.action) {
		case 'user.ban':
			return `Banned ${target}: ${str(d.reason)}`;
		case 'credits.grant':
			return `Granted ${str(d.credits)} credits to ${target}: ${str(d.reason)}`;
		case 'plan.grant':
			return `Granted ${str(d.plan)} to ${target}: ${str(d.reason)}`;
		case 'plan.revoke':
			return `Revoked the ${str(d.plan)} grant of ${target}`;
		case 'plan.update': {
			const changed = Object.keys(d);
			return `Changed ${target}: ${changed.length ? changed.join(', ').replaceAll('_', ' ') : 'no changes'}`;
		}
		case 'banner.publish':
			return `Published a ${str(d.level)} banner: “${target}”`;
		case 'banner.end':
			return `Ended the banner “${target}”`;
		case 'user.view_as':
			return `Viewed the app as ${target} for ${str(d.minutes)} minutes: ${str(d.reason)}`;
		default:
			return `${actionName(e.action)} ${target}`;
	}
}
