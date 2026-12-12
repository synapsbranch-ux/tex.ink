<script lang="ts">
	import { page } from '$app/state';
	import type { Schema } from '@texink/api-client';

	import { session } from '#lib/session.svelte.ts';
	import JoinCard from '#lib/sharing/join-card.svelte';
	import { ROLE_SENTENCES } from '#lib/sharing/sharing.ts';

	const token = $derived(page.params.token ?? '');
	let preview = $state<Schema<'InvitationPreview'> | null>(null);
	let problem = $state<string | null>(null);

	$effect(() => {
		void session.start().then(async () => {
			try {
				const { data } = await session.api.GET('/api/v1/invitations/{token}', {
					params: { path: { token } }
				});
				preview = data ?? null;
			} catch {
				problem =
					'The invitation was cancelled, sent again with a new link, already used, or it expired. Ask the owner to invite you again.';
			}
		});
	});

	async function accept(): Promise<string> {
		const { data } = await session.api.POST('/api/v1/invitations/{token}/accept', {
			params: { path: { token } }
		});
		if (!data) throw new Error('The invitation could not be accepted.');
		return data.project_id;
	}
</script>

<svelte:head><title>Invitation · TexInk</title></svelte:head>

<JoinCard
	ready={preview !== null}
	{problem}
	title={preview
		? `${preview.invited_by ?? 'Someone'} invited you to “${preview.project_name}”`
		: ''}
	joinLabel="Accept invitation"
	onJoin={accept}
>
	{#snippet details()}
		{#if preview}
			You will be able to {ROLE_SENTENCES[preview.role]}. The invitation was sent to {preview.email_hint}.
		{/if}
	{/snippet}
</JoinCard>
