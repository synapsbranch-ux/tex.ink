import type { Schema } from '@texink/api-client';

export type LinkKind = Schema<'LinkKind'>;
type Role = Schema<'ProjectRole'>;

export const ROLE_LABELS: Record<Role, string> = {
	viewer: 'Can view',
	reviewer: 'Can comment',
	editor: 'Can edit',
	owner: 'Owner'
};

/** What each role lets someone do, in a sentence. */
export const ROLE_SENTENCES: Record<Role, string> = {
	viewer: 'read and compile it',
	reviewer: 'comment and suggest changes',
	editor: 'edit it',
	owner: 'manage it'
};

export const LINK_TEXT: Record<LinkKind, { title: string; description: string }> = {
	read: {
		title: 'View link',
		description: 'Anyone with the link who signs in joins as a viewer.'
	},
	edit: {
		title: 'Edit link',
		description: 'Anyone with the link who signs in joins as an editor.'
	},
	public: {
		title: 'Public page',
		description: 'Anyone with the link can read the files and the PDF, without an account.'
	}
};

const LINK_NAMES: Record<string, string> = {
	read: 'the view link',
	edit: 'the edit link',
	public: 'the public page'
};

export function initials(name: string): string {
	return (
		name
			.split(/\s+/)
			.filter(Boolean)
			.slice(0, 2)
			.map((w) => w[0]?.toUpperCase() ?? '')
			.join('') || '?'
	);
}

/** One audit row as a sentence, after the actor's name. */
export function describe(event: Schema<'SharingEvent'>): string {
	const role = event.role ? ` (${ROLE_LABELS[event.role].toLowerCase()})` : '';
	const who = event.subject ?? 'someone';
	const link = LINK_NAMES[event.detail ?? ''] ?? 'a link';
	switch (event.action) {
		case 'invited':
			return `invited ${who}${role}`;
		case 'invitation_resent':
			return `sent the invitation to ${who} again`;
		case 'invitation_cancelled':
			return `cancelled the invitation to ${who}`;
		case 'invitation_accepted':
			return `accepted an invitation${role}`;
		case 'invitation_declined':
			return 'declined an invitation';
		case 'joined_by_link':
			return `joined with ${link}${role}`;
		case 'link_enabled':
			return `turned on ${link}`;
		case 'link_regenerated':
			return `made a new address for ${link}`;
		case 'link_disabled':
			return `turned off ${link}`;
		case 'role_changed':
			return `changed the role of ${who} to ${event.role ? ROLE_LABELS[event.role].toLowerCase() : '?'}`;
		case 'removed':
			return `removed ${who}`;
		case 'left':
			return 'left the project';
		case 'transferred':
			return `made ${who} the owner`;
		default:
			return event.action;
	}
}
