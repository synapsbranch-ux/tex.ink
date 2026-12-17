import type { Schema } from '@texink/api-client';

/** A filter as the console builds it: any field may be left out. */
export type SegmentFilter = Partial<Schema<'SegmentFilter'>>;

/** The server fills the missing fields with their defaults. */
export const apiFilter = (f: SegmentFilter) => f as Schema<'SegmentFilter'>;

export const REASON_LABEL: Record<string, string> = {
	too_expensive: 'Too expensive',
	missing_feature: 'Missing a feature',
	switched: 'Switched to another tool',
	not_using: 'Not using it enough',
	finished: 'Project finished',
	technical: 'Technical problems',
	other: 'Other'
};

export const OUTCOME_LABEL: Record<string, string> = {
	canceled: 'Canceled',
	paused: 'Paused instead',
	discounted: 'Took the discount',
	kept: 'Kept the plan'
};

export const HEALTH_LABEL: Record<string, string> = {
	good: 'Healthy',
	watch: 'Watch',
	risk: 'At risk'
};

export function healthTone(
	level: string | null | undefined
): 'secondary' | 'outline' | 'destructive' {
	if (level === 'risk') return 'destructive';
	if (level === 'watch') return 'outline';
	return 'secondary';
}

export const LIFECYCLE: Record<string, { title: string; when: string; marketing?: boolean }> = {
	welcome: { title: 'Welcome', when: 'A few minutes after someone signs up.' },
	getting_started: {
		title: 'Getting started',
		when: 'Two days after sign-up, when nothing has been compiled yet. People can turn tips off.'
	},
	trial_ending: { title: 'Trial ending', when: 'Three days before a trial ends.' },
	payment_failed: { title: 'Payment failed', when: 'When a payment fails, once per invoice.' },
	canceled: { title: 'Plan canceled', when: 'When a paid plan has ended.' },
	winback: {
		title: 'Win-back',
		when: 'Thirty days after a plan ended, only to people who agreed to product news.',
		marketing: true
	}
};

export const CATEGORY_LABEL: Record<string, string> = {
	question: 'Question',
	bug: 'Bug',
	feature: 'Feature request',
	billing: 'Billing'
};

/** Drops empty fields so the filter stays small and comparable. */
export function cleanFilter(f: SegmentFilter): SegmentFilter {
	const out: Record<string, unknown> = {};
	for (const [k, v] of Object.entries(f)) {
		if (v === null || v === undefined || v === '') continue;
		if (Array.isArray(v) && v.length === 0) continue;
		if (typeof v === 'number' && Number.isNaN(v)) continue;
		out[k] = v;
	}
	return out as SegmentFilter;
}

/** A short sentence for a filter: `Pro, paying, inactive 30+ days`. */
export function describeFilter(f: SegmentFilter): string {
	const parts: string[] = [];
	if (f.q) parts.push(`“${f.q}”`);
	if (f.plans?.length)
		parts.push(f.plans.map((p) => p.charAt(0).toUpperCase() + p.slice(1)).join(' or '));
	if (f.paying === true) parts.push('paying');
	if (f.paying === false) parts.push('not paying');
	if (f.health?.length) parts.push(f.health.map((h) => HEALTH_LABEL[h] ?? h).join(' or '));
	if (f.joined_within_days != null) parts.push(`joined in the last ${f.joined_within_days} days`);
	if (f.joined_more_than_days != null)
		parts.push(`joined over ${f.joined_more_than_days} days ago`);
	if (f.active_within_days != null) parts.push(`active in the last ${f.active_within_days} days`);
	if (f.inactive_for_days != null) parts.push(`inactive ${f.inactive_for_days}+ days`);
	if (f.product_news === true) parts.push('agreed to news');
	if (f.product_news === false) parts.push('no news consent');
	if (f.email_domain) parts.push(`@${f.email_domain}`);
	if (f.country) parts.push(f.country);
	if (f.canceling === true) parts.push('cancelling');
	if (f.canceling === false) parts.push('not cancelling');
	if (f.open_ticket === true) parts.push('waiting on support');
	return parts.length ? parts.join(', ') : 'Everyone';
}

/** NPS of a month from its counts, or null without answers. */
export function npsOf(m: {
	responses: number;
	promoters: number;
	detractors: number;
}): number | null {
	if (m.responses === 0) return null;
	return Math.round(((m.promoters - m.detractors) * 100) / m.responses);
}

export const CAMPAIGN_STATUS: Record<string, string> = {
	draft: 'Draft',
	sending: 'Sending',
	sent: 'Sent',
	canceled: 'Stopped'
};

export function campaignTone(status: string): 'default' | 'secondary' | 'outline' | 'destructive' {
	if (status === 'sending') return 'default';
	if (status === 'sent') return 'secondary';
	if (status === 'canceled') return 'destructive';
	return 'outline';
}
