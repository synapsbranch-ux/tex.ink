<script lang="ts">
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import type { Schema } from '@texink/api-client';
	import {
		Alert,
		AlertDescription,
		Badge,
		Card,
		CardContent,
		CardHeader,
		CardTitle,
		Skeleton
	} from '@texink/ui';

	import AuditList from '#lib/audit-list.svelte';
	import BackLink from '#lib/back-link.svelte';
	import BillingPanel from '#lib/billing-panel.svelte';
	import CustomerNotes from '#lib/customer-notes.svelte';
	import { formatDate, formatNumber, formatRelative, formatUsd } from '#lib/format.ts';
	import GrantsCard from '#lib/grants-card.svelte';
	import PageHeader from '#lib/page-header.svelte';
	import PlanSummary from '#lib/plan-summary.svelte';
	import ProjectTable from '#lib/project-table.svelte';
	import { message, session } from '#lib/session.svelte.ts';
	import Table from '#lib/table.svelte';
	import Timeline from '#lib/timeline.svelte';
	import WorkspaceActions from '#lib/workspace-actions.svelte';

	const id = $derived(page.params.id ?? '');
	let detail = $state<Schema<'AdminTeamDetail'> | null>(null);
	let error = $state<string | null>(null);

	async function load() {
		try {
			const { data } = await session.api.GET('/api/v1/admin/teams/{id}', {
				params: { path: { id } }
			});
			detail = data ?? null;
		} catch (e) {
			error = message(e);
		}
	}

	$effect(() => {
		void id;
		void load();
	});
</script>

{#if error}
	<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
{:else if !detail}
	<Skeleton class="mb-4 h-12 w-72" />
	<Skeleton class="h-64" />
{:else}
	{@const t = detail.team}
	<PageHeader
		title={t.name}
		description="{formatNumber(t.members)} members · {formatNumber(
			t.projects
		)} projects · created {formatDate(t.created_at)}"
	>
		{#snippet back()}<BackLink href={resolve('/teams')} label="Organizations" />{/snippet}
		{#snippet actions()}
			<WorkspaceActions workspace={t.id} name={t.name} onChange={load} />
		{/snippet}
	</PageHeader>

	<div class="grid gap-4 lg:grid-cols-3">
		<div class="lg:col-span-2">
			<PlanSummary
				entitlements={detail.entitlements}
				usage={detail.usage}
				credits={detail.credits}
				showTokens={false}
			/>
		</div>
		<Card>
			<CardHeader><CardTitle class="text-base">Organization</CardTitle></CardHeader>
			<CardContent>
				<dl class="space-y-2 text-sm">
					<div class="flex justify-between gap-2">
						<dt class="text-muted-foreground">Seats</dt>
						<dd class="tabular-nums">{t.seats ?? detail.entitlements.seats}</dd>
					</div>
					<div class="flex justify-between gap-2">
						<dt class="text-muted-foreground">AI this month</dt>
						<dd class="tabular-nums">
							{formatNumber(detail.usage.ai_calls_month)} calls · {formatUsd(
								detail.usage.ai_cost_month_micro_usd
							)}
						</dd>
					</div>
					<div>
						<dt class="text-muted-foreground mb-1">Verified domains</dt>
						<dd class="flex flex-wrap gap-1">
							{#each t.domains as d (d)}<Badge variant="secondary">{d}</Badge>{:else}<span
									class="text-muted-foreground"
								>
									None
								</span>{/each}
						</dd>
					</div>
					<div class="flex justify-between gap-2">
						<dt class="text-muted-foreground">Company sign-in</dt>
						<dd>{t.sso ? 'Set up' : 'Not set up'}</dd>
					</div>
				</dl>
			</CardContent>
		</Card>
	</div>

	<h2 class="mt-8 mb-3 text-base font-semibold">Billing</h2>
	<BillingPanel workspace={t.id} onChange={load} />

	<h2 class="mt-8 mb-3 text-base font-semibold">Members</h2>
	<Table label="Members">
		<thead><tr><th>Member</th><th>Role</th><th>Joined</th><th>Last seen</th></tr></thead>
		<tbody>
			{#each detail.members as m (m.user_id)}
				<tr>
					<td>
						<a href={resolve('/users/[id]', { id: m.user_id })} class="font-medium hover:underline">
							{m.display_name}
						</a>
						<div class="text-muted-foreground text-xs">{m.email}</div>
					</td>
					<td class="capitalize">{m.role}</td>
					<td class="whitespace-nowrap">{formatDate(m.joined_at)}</td>
					<td class="text-muted-foreground whitespace-nowrap">
						{m.last_seen_at ? formatRelative(m.last_seen_at) : 'Never'}
					</td>
				</tr>
			{/each}
		</tbody>
	</Table>

	<div class="mt-8 max-w-2xl"><CustomerNotes workspace={t.id} /></div>

	<h2 class="mt-8 mb-3 text-base font-semibold">Timeline</h2>
	<Timeline workspace={t.id} />

	<h2 class="mt-8 mb-3 text-base font-semibold">Projects</h2>
	<ProjectTable projects={detail.projects} empty="No team projects." />

	<div class="mt-8 grid gap-4 lg:grid-cols-2">
		<GrantsCard
			workspace={t.id}
			subscriptions={detail.subscriptions}
			grants={detail.grants}
			creditGrants={detail.credit_grants}
			onChange={load}
		/>
		<Card>
			<CardHeader>
				<CardTitle class="text-base">Admin actions on this organization</CardTitle>
			</CardHeader>
			<CardContent><AuditList entries={detail.audit} /></CardContent>
		</Card>
	</div>
{/if}
