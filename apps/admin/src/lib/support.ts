/** Words for the support desk's states. */
export const STATUS_LABEL: Record<string, string> = {
	open: 'Waiting on us',
	pending: 'Waiting on customer',
	closed: 'Closed'
};

export const PRIORITY_LABEL: Record<string, string> = {
	low: 'Low',
	normal: 'Normal',
	high: 'High',
	urgent: 'Urgent'
};

export function statusTone(status: string): 'default' | 'secondary' | 'outline' {
	if (status === 'open') return 'default';
	if (status === 'pending') return 'secondary';
	return 'outline';
}

/** The customer as a list shows them: name and address, or the address. */
export function customerLabel(t: { name?: string | null; email: string }): string {
	return t.name ? `${t.name} <${t.email}>` : t.email;
}
