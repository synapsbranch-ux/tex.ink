<script lang="ts">
	import type { Schema } from '@texink/api-client';
	import { Button } from '@texink/ui';

	import { formatRelative } from '#lib/format.ts';
	import { session } from '#lib/session.svelte.ts';
	import { activityContext, describeActivity } from './team-activity.ts';

	// The latest entries of the team's audit trail, in plain sentences.
	// The full trail is the CSV export next to it.

	let { teamId }: { teamId: string } = $props();

	const SHOWN = 8;

	let rows = $state<Schema<'TeamActivity'>[] | null>(null);
	let expanded = $state(false);
	let visible = $derived(rows ? (expanded ? rows : rows.slice(0, SHOWN)) : []);

	$effect(() => {
		void teamId;
		session.api
			.GET('/api/v1/teams/{id}/audit', { params: { path: { id: teamId } } })
			.then(({ data }) => (rows = data ?? []))
			.catch(() => (rows = []));
	});
</script>

{#if rows === null}
	<p class="text-muted-foreground text-sm">Loading activity…</p>
{:else if rows.length === 0}
	<p class="text-muted-foreground text-sm">Nothing has happened in this team yet.</p>
{:else}
	<ol
		class="divide-y rounded-lg border"
		aria-label="Recent team activity"
		data-testid="team-activity"
	>
		{#each visible as a, i (i)}
			<li class="grid gap-0.5 px-4 py-2.5 text-sm">
				<div class="flex items-baseline justify-between gap-3">
					<span class="min-w-0">{describeActivity(a)}</span>
					<time
						class="text-muted-foreground shrink-0 text-xs"
						datetime={a.created_at}
						title={new Date(a.created_at).toLocaleString()}
					>
						{formatRelative(a.created_at)}
					</time>
				</div>
				{#if activityContext(a)}
					<span class="text-muted-foreground truncate text-xs">{activityContext(a)}</span>
				{/if}
			</li>
		{/each}
	</ol>
	{#if rows.length > SHOWN}
		<Button
			variant="ghost"
			size="sm"
			class="justify-self-start"
			onclick={() => (expanded = !expanded)}
		>
			{expanded ? 'Show less' : `Show ${rows.length - SHOWN} more`}
		</Button>
	{/if}
{/if}
