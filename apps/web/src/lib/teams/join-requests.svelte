<script lang="ts">
	import type { Schema } from '@texink/api-client';
	import { Alert, AlertDescription, Button } from '@texink/ui';

	import { formatRelative } from '#lib/format.ts';
	import { message, session } from '#lib/session.svelte.ts';

	// People on a verified domain who asked to join; admins approve or decline.

	let { teamId, onchange }: { teamId: string; onchange: () => void } = $props();

	let requests = $state<Schema<'JoinRequestView'>[]>([]);
	let busy = $state<string | null>(null);
	let error = $state<string | null>(null);

	async function load() {
		const { data } = await session.api.GET('/api/v1/teams/{id}/join-requests', {
			params: { path: { id: teamId } }
		});
		requests = data ?? [];
	}

	$effect(() => {
		void teamId;
		load().catch(() => (requests = []));
	});

	async function decide(r: Schema<'JoinRequestView'>, approve: boolean) {
		busy = r.user_id;
		error = null;
		try {
			const params = { params: { path: { id: teamId, user: r.user_id } } };
			if (approve) await session.api.POST('/api/v1/teams/{id}/join-requests/{user}', params);
			else await session.api.DELETE('/api/v1/teams/{id}/join-requests/{user}', params);
			await load();
			if (approve) onchange();
		} catch (e) {
			error = message(e);
		} finally {
			busy = null;
		}
	}
</script>

{#if requests.length > 0}
	<section class="grid gap-2" aria-label="Requests to join" data-testid="join-requests">
		<h2 class="text-muted-foreground text-xs font-medium tracking-wide uppercase">
			Requests to join
		</h2>
		{#if error}
			<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
		{/if}
		<ul class="divide-y rounded-lg border">
			{#each requests as r (r.user_id)}
				<li class="flex flex-wrap items-center gap-x-3 gap-y-2 px-4 py-2.5 text-sm">
					<div class="grid min-w-0 flex-1 basis-48 gap-0.5">
						<span class="truncate font-medium">{r.name}</span>
						<span class="text-muted-foreground truncate text-xs">
							{r.email} · asked {formatRelative(r.created_at)}
						</span>
					</div>
					<div class="flex gap-2">
						<Button size="sm" disabled={busy === r.user_id} onclick={() => decide(r, true)}>
							Approve
						</Button>
						<Button
							size="sm"
							variant="ghost"
							disabled={busy === r.user_id}
							onclick={() => decide(r, false)}
						>
							Decline
						</Button>
					</div>
				</li>
			{/each}
		</ul>
	</section>
{/if}
