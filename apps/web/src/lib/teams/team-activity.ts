import type { Schema } from '@texink/api-client';

type Activity = Schema<'TeamActivity'>;

const ACTIONS: Record<string, string> = {
	team_created: 'created the team',
	team_renamed: 'renamed the team',
	member_invited: 'invited {subject}',
	invitation_cancelled: 'cancelled the invitation of {subject}',
	invitation_declined: 'declined the invitation',
	invitation_accepted: 'accepted the invitation',
	invitation_resent: 'resent the invitation to {subject}',
	member_joined: 'joined the team',
	member_joined_by_domain: 'joined with their school or company email',
	member_left: 'left the team',
	member_removed: 'removed {subject}',
	role_changed: 'changed the role of {subject}',
	request_approved: 'approved the request of {subject}',
	request_denied: 'declined the request of {subject}',
	domain_added: 'added a domain',
	domain_verified: 'verified a domain',
	domain_removed: 'removed a domain',
	domain_policy_changed: 'changed who can join from a domain',
	sso_connected: 'connected company sign-in',
	sso_removed: 'removed company sign-in',
	subscription_changed: 'Billing: the plan changed',
	invited: 'invited {subject}',
	joined_by_link: 'joined with a link',
	link_enabled: 'turned on the share link',
	link_regenerated: 'made a new share link',
	link_disabled: 'turned off the share link',
	removed: 'removed {subject}',
	left: 'left',
	transferred: 'gave ownership to {subject}',
	team_access_changed: 'changed team access'
};

/** One plain sentence for an audit row: `Ada invited bob@uni.fr`. */
export function describeActivity(a: Activity): string {
	const subject = a.subject || 'someone';
	const template = ACTIONS[a.action] ?? a.action.replaceAll('_', ' ');
	const text = template.replaceAll('{subject}', subject);
	// Billing changes have no person behind them.
	if (!a.actor) return text.charAt(0).toUpperCase() + text.slice(1);
	return `${a.actor} ${text}`;
}

/** Project, role and detail, joined for the second line. */
export function activityContext(a: Activity): string {
	return [a.project && `in ${a.project}`, a.role && `as ${a.role}`, a.detail]
		.filter(Boolean)
		.join(' · ');
}
