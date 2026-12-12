<script lang="ts">
	import { page } from '$app/state';
	import type { Schema } from '@texink/api-client';

	import { session } from '#lib/session.svelte.ts';
	import JoinCard from '#lib/sharing/join-card.svelte';
	import { ROLE_SENTENCES } from '#lib/sharing/sharing.ts';

	const token = $derived(page.params.token ?? '');
	let preview = $state<Schema<'LinkPreview'> | null>(null);
	let problem = $state<string | null>(null);

	$effect(() => {
		void session.start().then(async () => {
			try {
				const { data } = await session.api.GET('/api/v1/links/{token}', {
					params: { path: { token } }
				});
				preview = data ?? null;
			} catch {
				problem = 'The owner turned this link off or replaced it with a new one.';
			}
		});
	});

	async function join(): Promise<string> {
		const { data } = await session.api.POST('/api/v1/links/{token}/join', {
			params: { path: { token } }
		});
		if (!data) throw new Error('Could not join the project.');
		return data.project_id;
	}
</script>

<svelte:head><title>Join a project · TexInk</title></svelte:head>

<JoinCard
	ready={preview !== null}
	{problem}
	title={preview ? `Join “${preview.project_name}”` : ''}
	joinLabel="Join project"
	onJoin={join}
>
	{#snippet details()}
		{#if preview}
			{preview.owner_name} shared this project. You will be able to {ROLE_SENTENCES[preview.role]}.
		{/if}
	{/snippet}
</JoinCard>
