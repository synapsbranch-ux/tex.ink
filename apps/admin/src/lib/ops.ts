/** Labels for the operations pages. */

export const FEATURE_LABEL: Record<string, string> = {
	assistant: 'AI assistant',
	comments: 'Comments',
	chat: 'Project chat',
	sharing: 'Sharing',
	github: 'GitHub sync',
	zotero: 'Zotero',
	print: 'Printed copies',
	teams: 'Teams'
};

export const COMPONENT_LABEL: Record<string, string> = {
	app: 'Editor and projects',
	compile: 'PDF compiles',
	'sign-in': 'Sign-in',
	assistant: 'AI assistant'
};

export const IMPACT_LABEL: Record<string, string> = {
	minor: 'Partial disruption',
	major: 'Major outage',
	maintenance: 'Planned maintenance'
};

export const INCIDENT_STATUS_LABEL: Record<string, string> = {
	investigating: 'Investigating',
	identified: 'Identified',
	monitoring: 'Monitoring',
	resolved: 'Resolved'
};

export const COMPONENT_STATUS_LABEL: Record<string, string> = {
	operational: 'Operational',
	degraded: 'Degraded',
	outage: 'Outage',
	maintenance: 'Maintenance'
};

export const PRIVACY_STATUS_LABEL: Record<string, string> = {
	open: 'To do',
	processing: 'Building',
	done: 'Done',
	failed: 'Failed',
	canceled: 'Canceled'
};

export const FRAUD_LABEL: Record<string, string> = {
	card_never_received: 'Card never received',
	fraudulent_card_application: 'Fraudulent card application',
	made_with_counterfeit_card: 'Counterfeit card',
	made_with_lost_card: 'Lost card',
	made_with_stolen_card: 'Stolen card',
	misc: 'Other fraud',
	unauthorized_use_of_card: 'Unauthorized card use'
};

/** Whole days until an ISO date; negative when past. */
export function daysUntil(iso: string, now: number = Date.now()): number {
	return Math.floor((new Date(iso).getTime() - now) / 86_400_000);
}

/** A share as a whole percent, or a dash when there is nothing to share. */
export function percentOf(part: number, whole: number): string {
	return whole > 0 ? `${Math.round((part * 100) / whole)}%` : '–';
}

/** Describes a flag's rules in one line. */
export function describeRules(f: {
	everyone: boolean;
	percent: number;
	plans: string[];
	forced_on: number;
	forced_off: number;
}): string {
	if (f.everyone) return 'Everyone';
	const parts: string[] = [];
	if (f.plans.length > 0) parts.push(`Plans: ${f.plans.join(', ')}`);
	if (f.percent > 0) parts.push(`${f.percent}% of accounts`);
	if (f.forced_on > 0) parts.push(`${f.forced_on} account${f.forced_on > 1 ? 's' : ''} forced on`);
	return parts.length > 0 ? parts.join(' · ') : 'Nobody yet';
}
