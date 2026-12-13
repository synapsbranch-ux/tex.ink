<script lang="ts">
	import { page } from '$app/state';
	import type { Schema } from '@texink/api-client';

	import { session } from '#lib/session.svelte.ts';
	import JoinCard from '#lib/sharing/join-card.svelte';

	const token = $derived(page.params.token ?? '');
	let preview = $state<Schema<'TeamInvitationPreview'> | null>(null);
	let problem = $state<string | null>(null);

	$effect(() => {
		void session.start().then(async () => {
			try {
				const { data } = await session.api.GET('/api/v1/team-invitations/{token}', {
					params: { path: { token } }
				});
				preview = data ?? null;
			} catch {
				problem =
					'The invitation was cancelled, replaced by a newer one, already used, or it expired. Ask a team admin to invite you again.';
			}
		});
	});

	async function accept(): Promise<string> {
		const { data } = await session.api.POST('/api/v1/team-invitations/{token}/accept', {
			params: { path: { token } }
		});
		if (!data) throw new Error('The invitation could not be accepted.');
		return `/teams/${data.team_id}`;
	}
</script>

<svelte:head><title>Team invitation · TexInk</title></svelte:head>

<JoinCard
	ready={preview !== null}
	{problem}
	title={preview
		? `${preview.invited_by ?? 'Someone'} invited you to the team “${preview.team_name}”`
		: ''}
	joinLabel="Join the team"
	onJoin={accept}
>
	{#snippet details()}
		{#if preview}
			You will join as {preview.role === 'admin' ? 'an admin' : 'a member'}, see the team's projects
			and templates, and share its storage and AI credits. The invitation was sent to {preview.email_hint}.
		{/if}
	{/snippet}
</JoinCard>
