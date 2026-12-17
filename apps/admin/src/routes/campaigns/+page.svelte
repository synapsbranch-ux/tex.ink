<script lang="ts">
	import PlusIcon from '@lucide/svelte/icons/plus';
	import { resolve } from '$app/paths';
	import type { Schema } from '@texink/api-client';
	import { Alert, AlertDescription, Badge, Button } from '@texink/ui';

	import { CAMPAIGN_STATUS, campaignTone, describeFilter } from '#lib/crm.ts';
	import { formatNumber, formatRelative } from '#lib/format.ts';
	import PageHeader from '#lib/page-header.svelte';
	import { message, session } from '#lib/session.svelte.ts';
	import Table from '#lib/table.svelte';

	let campaigns = $state<Schema<'Campaign'>[] | null>(null);
	let error = $state<string | null>(null);

	$effect(() => {
		session.api
			.GET('/api/v1/admin/campaigns')
			.then(({ data }) => (campaigns = data ?? []))
			.catch((e) => (error = message(e)));
	});
</script>

<PageHeader
	title="Campaigns"
	description="One-off emails to a segment. Only people who agreed to product news get them, and every email has an unsubscribe link."
>
	{#snippet actions()}
		<Button size="sm" href={resolve('/campaigns/[id]', { id: 'new' })}>
			<PlusIcon class="size-4" aria-hidden="true" /> New campaign
		</Button>
	{/snippet}
</PageHeader>

{#if error}<Alert variant="destructive" class="mb-3">
		<AlertDescription>{error}</AlertDescription>
	</Alert>{/if}

<Table label="Campaigns">
	<thead>
		<tr>
			<th>Campaign</th>
			<th>Audience</th>
			<th>Status</th>
			<th class="num">Sent</th>
			<th>When</th>
		</tr>
	</thead>
	<tbody>
		{#each campaigns ?? [] as c (c.id)}
			<tr class="hover:bg-muted/40">
				<td class="max-w-72">
					<a
						href={resolve('/campaigns/[id]', { id: c.id })}
						class="block truncate font-medium hover:underline"
					>
						{c.name}
					</a>
					<span class="text-muted-foreground block truncate text-xs">{c.subject}</span>
				</td>
				<td class="text-muted-foreground max-w-56 truncate text-xs">
					{c.segment_name ?? describeFilter(c.filter)}
				</td>
				<td>
					<Badge variant={campaignTone(c.status)}>{CAMPAIGN_STATUS[c.status] ?? c.status}</Badge>
				</td>
				<td class="num">
					{c.status === 'draft' ? '—' : `${formatNumber(c.sent)} / ${formatNumber(c.recipients)}`}
				</td>
				<td class="text-muted-foreground whitespace-nowrap">
					{formatRelative(c.started_at ?? c.created_at)}
				</td>
			</tr>
		{:else}
			<tr>
				<td colspan="5" class="text-muted-foreground py-8 text-center">
					{campaigns ? 'No campaigns yet.' : 'Loading…'}
				</td>
			</tr>
		{/each}
	</tbody>
</Table>
