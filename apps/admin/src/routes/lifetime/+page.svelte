<script lang="ts">
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import type { Schema } from '@texink/api-client';
	import { Alert, AlertDescription, Badge, Button, Skeleton } from '@texink/ui';

	import { formatDate, formatNumber } from '#lib/format.ts';
	import LifetimeRevoke from '#lib/lifetime-revoke.svelte';
	import PageHeader from '#lib/page-header.svelte';
	import { message, session } from '#lib/session.svelte.ts';
	import StatTile from '#lib/stat-tile.svelte';
	import Table from '#lib/table.svelte';

	type Row = Schema<'AdminLifetimeRow'>;

	let report = $state<Schema<'AdminLifetimeReport'> | null>(null);
	let error = $state<string | null>(null);
	let revoking = $state<Row | null>(null);
	let revokeOpen = $state(false);

	async function load() {
		try {
			const { data } = await session.api.GET('/api/v1/admin/lifetime');
			report = data ?? null;
		} catch (e) {
			error = message(e);
		}
	}

	$effect(() => {
		void load();
	});

	const money = (cents: number) =>
		(cents / 100).toLocaleString('en-US', {
			style: 'currency',
			currency: (report?.currency ?? 'usd').toUpperCase()
		});
	const tierName = { solo: 'Solo', duo: 'Duo', team: 'Team' } as const;
</script>

<PageHeader
	title="Lifetime deals"
	description="One-time licences: sales against the cap, money in and out, and every licence. Grant one from a user's page."
/>

{#if error}
	<Alert variant="destructive" class="mb-3"><AlertDescription>{error}</AlertDescription></Alert>
{/if}

{#if !report}
	<div class="grid grid-cols-2 gap-3 md:grid-cols-4">
		{#each Array(4) as _, i (i)}<Skeleton class="h-[86px]" />{/each}
	</div>
{:else}
	<div class="grid grid-cols-2 gap-3 md:grid-cols-4">
		<StatTile
			label="Sold"
			value={formatNumber(report.sold)}
			hint="of {formatNumber(report.cap)} · {formatNumber(report.remaining)} left"
			tone={report.cap > 0 && report.remaining / report.cap < 0.1 ? 'warning' : 'default'}
		/>
		<StatTile
			label="Revenue"
			value={money(report.revenue_cents - report.refunded_cents)}
			hint="{money(report.revenue_cents)} taken · {money(report.refunded_cents)} refunded"
		/>
		<StatTile
			label="Active licences"
			value={formatNumber(report.active)}
			hint="{formatNumber(report.granted)} granted by hand"
		/>
		<StatTile label="Refunded" value={formatNumber(report.refunded)} hint="licences" />
	</div>

	<div class="mt-6">
		<Table label="Lifetime licences">
			<thead>
				<tr>
					<th>Holder</th>
					<th>Tier</th>
					<th>Workspace</th>
					<th>Status</th>
					<th class="num">Paid</th>
					<th>Date</th>
					<th><span class="sr-only">Actions</span></th>
				</tr>
			</thead>
			<tbody>
				{#each report.licenses as l (l.id)}
					<tr
						data-href={l.buyer_id ? 'user' : undefined}
						onclick={() => {
							if (l.buyer_id) void goto(resolve('/users/[id]', { id: l.buyer_id }));
						}}
					>
						<td class="max-w-56 truncate">{l.buyer_email ?? '—'}</td>
						<td>
							<span class="font-medium">{tierName[l.tier]}</span>
							<span class="text-muted-foreground text-xs">· {l.seats}</span>
						</td>
						<td class="max-w-48 truncate">{l.personal ? 'Personal' : l.workspace_name}</td>
						<td>
							<Badge
								variant={l.status === 'active'
									? 'success'
									: l.status === 'upgraded'
										? 'outline'
										: 'warning'}
							>
								{l.status}
							</Badge>
							{#if l.source === 'admin'}<Badge variant="outline">granted</Badge>{/if}
						</td>
						<td class="num whitespace-nowrap">
							{l.source === 'admin' ? '—' : money(l.amount_cents)}
							{#if l.refunded_cents > 0}
								<div class="text-muted-foreground text-xs">−{money(l.refunded_cents)}</div>
							{/if}
						</td>
						<td class="whitespace-nowrap">{formatDate(l.created_at)}</td>
						<td>
							{#if l.status === 'active'}
								<Button
									variant="ghost"
									size="sm"
									class="h-7"
									onclick={(e) => {
										e.stopPropagation();
										revoking = l;
										revokeOpen = true;
									}}
								>
									Revoke
								</Button>
							{/if}
						</td>
					</tr>
				{:else}
					<tr><td colspan="7" class="text-muted-foreground">No licence yet.</td></tr>
				{/each}
			</tbody>
		</Table>
	</div>
{/if}

<LifetimeRevoke bind:open={revokeOpen} license={revoking} onDone={load} />
