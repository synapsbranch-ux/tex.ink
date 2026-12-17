/** Cents in `currency` → `€1,234.50` (`€1.2K` when `compact`). */
export function formatMoney(cents: number, currency = 'usd', compact = false): string {
	const value = cents / 100;
	const code = currency.toUpperCase();
	if (compact && Math.abs(value) >= 10_000) {
		return new Intl.NumberFormat('en-US', {
			style: 'currency',
			currency: code,
			notation: 'compact',
			maximumFractionDigits: 1
		}).format(value);
	}
	return new Intl.NumberFormat('en-US', {
		style: 'currency',
		currency: code,
		minimumFractionDigits: Number.isInteger(value) && compact ? 0 : 2,
		maximumFractionDigits: 2
	}).format(value);
}

/** A signed amount: `+€12.00`, `−€8.00`. */
export function formatSignedMoney(cents: number, currency = 'usd'): string {
	const sign = cents > 0 ? '+' : cents < 0 ? '−' : '';
	return `${sign}${formatMoney(Math.abs(cents), currency)}`;
}

/** A share from 0 to 1 → `4.2 %`; `–` when unknown. */
export function formatPercent(share: number | null | undefined, digits = 1): string {
	if (share === null || share === undefined || Number.isNaN(share)) return '–';
	return `${(share * 100).toFixed(digits)} %`;
}

/** Change between two values as a share of the first: `+12.5 %`. */
export function formatChange(before: number, after: number): string {
	if (before === 0) return after === 0 ? 'no change' : 'new';
	const change = (after - before) / Math.abs(before);
	const sign = change > 0 ? '+' : change < 0 ? '−' : '';
	return `${sign}${Math.abs(change * 100).toFixed(1)} %`;
}

/** `2026-12` → `Dec 2026`. */
export function formatMonth(month: string, short = false): string {
	const date = new Date(`${month}-01T00:00:00Z`);
	return date.toLocaleDateString('en-GB', {
		month: 'short',
		year: short ? '2-digit' : 'numeric',
		timeZone: 'UTC'
	});
}

/** Stripe statuses as people say them. */
export function statusLabel(status: string): string {
	const labels: Record<string, string> = {
		past_due: 'Past due',
		needs_response: 'Needs response',
		under_review: 'Under review',
		warning_needs_response: 'Needs response',
		warning_under_review: 'Under review',
		incomplete_expired: 'Expired',
		uncollectible: 'Uncollectible',
		requested_by_customer: 'Requested by customer'
	};
	return labels[status] ?? status.charAt(0).toUpperCase() + status.slice(1).replaceAll('_', ' ');
}

/** Badge variant for a Stripe status. */
export function statusTone(status: string): 'default' | 'secondary' | 'destructive' | 'outline' {
	if (['active', 'paid', 'succeeded', 'won'].includes(status)) return 'secondary';
	if (
		[
			'past_due',
			'unpaid',
			'failed',
			'uncollectible',
			'lost',
			'needs_response',
			'warning_needs_response'
		].includes(status)
	)
		return 'destructive';
	return 'outline';
}

/** A plan id as people read it: `pro` → `Pro`. */
export function planLabel(plan: string | null | undefined, fallback = 'Plan'): string {
	if (!plan) return fallback;
	return plan.charAt(0).toUpperCase() + plan.slice(1);
}
