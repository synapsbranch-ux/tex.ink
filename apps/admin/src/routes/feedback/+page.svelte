<script lang="ts">
	import { resolve } from '$app/paths';
	import type { Schema } from '@texink/api-client';
	import { Alert, AlertDescription, Badge } from '@texink/ui';

	import BarList from '#lib/bar-list.svelte';
	import { OUTCOME_LABEL, REASON_LABEL } from '#lib/crm.ts';
	import { formatNumber, formatRelative } from '#lib/format.ts';
	import NpsChart from '#lib/nps-chart.svelte';
	import PageHeader from '#lib/page-header.svelte';
	import { message, session } from '#lib/session.svelte.ts';
	import StatTile from '#lib/stat-tile.svelte';
	import Table from '#lib/table.svelte';

	let data = $state<Schema<'FeedbackOverview'> | null>(null);
	let error = $state<string | null>(null);

	$effect(() => {
		session.api
			.GET('/api/v1/admin/feedback')
			.then(({ data: d }) => (data = d ?? null))
			.catch((e) => (error = message(e)));
	});

	const pct = (n: number, of: number) => (of > 0 ? `${Math.round((n * 100) / of)}%` : '–');
	const scoreTone = (s: number) => (s >= 9 ? 'secondary' : s >= 7 ? 'outline' : 'destructive');
	const cancelledTotal = $derived(data?.cancel_outcomes.reduce((a, b) => a + b.count, 0) ?? 0);
	const saved = $derived(
		data?.cancel_outcomes.filter((o) => o.label !== 'canceled').reduce((a, b) => a + b.count, 0) ??
			0
	);
</script>

<PageHeader
	title="Feedback"
	description="What customers say: the NPS question in the app, why people cancel, and feature requests."
/>

{#if error}<Alert variant="destructive" class="mb-3">
		<AlertDescription>{error}</AlertDescription>
	</Alert>{/if}

{#if data}
	<div class="mb-4 grid grid-cols-2 gap-3 md:grid-cols-4">
		<StatTile
			label="NPS, last 90 days"
			value={data.nps === null || data.nps === undefined
				? '–'
				: data.nps > 0
					? `+${data.nps}`
					: String(data.nps)}
			hint="{formatNumber(data.nps_responses_90d)} answers"
		/>
		<StatTile
			label="Promoters (9–10)"
			value={pct(data.promoters_90d, data.nps_responses_90d)}
			hint="{formatNumber(data.promoters_90d)} people"
		/>
		<StatTile
			label="Detractors (0–6)"
			value={pct(data.detractors_90d, data.nps_responses_90d)}
			hint="{formatNumber(data.detractors_90d)} people"
		/>
		<StatTile
			label="Kept at cancel time"
			value={pct(saved, cancelledTotal)}
			hint="{formatNumber(saved)} of {formatNumber(cancelledTotal)} took an offer or stayed"
		/>
	</div>

	<div class="mb-4 grid items-start gap-4 lg:grid-cols-2">
		<NpsChart months={data.nps_months} />
		<section class="bg-card rounded-lg border p-4" aria-labelledby="nps-comments">
			<h2 id="nps-comments" class="text-sm font-medium">Latest NPS answers</h2>
			<ul class="mt-3 grid gap-3">
				{#each data.recent_nps as r (r.id)}
					<li class="flex gap-3 text-sm">
						<Badge
							variant={scoreTone(r.score)}
							class="h-6 w-8 shrink-0 justify-center tabular-nums"
						>
							{r.score}
						</Badge>
						<div class="min-w-0">
							<p class={r.comment ? '' : 'text-muted-foreground italic'}>
								{r.comment ?? 'No comment'}
							</p>
							<p class="text-muted-foreground text-xs">
								{#if r.user_id}<a
										href={resolve('/users/[id]', { id: r.user_id })}
										class="hover:underline"
									>
										{r.email}
									</a>{:else}{r.email ?? 'Deleted account'}{/if} · {formatRelative(r.created_at)}
							</p>
						</div>
					</li>
				{:else}
					<li class="text-muted-foreground text-sm">No answers yet.</li>
				{/each}
			</ul>
		</section>
	</div>

	<div class="mb-4 grid gap-4 lg:grid-cols-2">
		<BarList
			title="Why people cancel, last 90 days"
			rows={data.cancel_reasons.map((r) => ({
				key: r.label,
				label: REASON_LABEL[r.label] ?? r.label,
				value: r.count
			}))}
			format={formatNumber}
			empty="Nobody cancelled."
		/>
		<BarList
			title="What they did after the offer"
			rows={data.cancel_outcomes.map((r) => ({
				key: r.label,
				label: OUTCOME_LABEL[r.label] ?? r.label,
				value: r.count
			}))}
			format={formatNumber}
			empty="Nobody cancelled."
		/>
	</div>

	<h2 class="mb-2 text-sm font-medium">Recent cancellations</h2>
	<div class="mb-6">
		<Table label="Recent cancellations">
			<thead>
				<tr>
					<th>Customer</th>
					<th>Reason</th>
					<th>Their words</th>
					<th>Outcome</th>
					<th>When</th>
				</tr>
			</thead>
			<tbody>
				{#each data.recent_cancellations as c (c.id)}
					<tr>
						<td class="max-w-56 truncate">
							{#if c.user_id}<a
									href={resolve('/users/[id]', { id: c.user_id })}
									class="hover:underline"
								>
									{c.email}
								</a>{:else}{c.email ?? 'Deleted account'}{/if}
						</td>
						<td class="whitespace-nowrap">{REASON_LABEL[c.reason] ?? c.reason}</td>
						<td class="text-muted-foreground max-w-72 truncate">{c.detail ?? '—'}</td>
						<td class="whitespace-nowrap">
							<Badge variant={c.outcome === 'canceled' ? 'outline' : 'secondary'}>
								{OUTCOME_LABEL[c.outcome] ?? c.outcome}
							</Badge>
						</td>
						<td class="text-muted-foreground whitespace-nowrap">{formatRelative(c.created_at)}</td>
					</tr>
				{:else}
					<tr>
						<td colspan="5" class="text-muted-foreground py-6 text-center">Nobody cancelled.</td>
					</tr>
				{/each}
			</tbody>
		</Table>
	</div>

	<h2 class="mb-2 text-sm font-medium">
		Feature requests
		<span class="text-muted-foreground font-normal tabular-nums">
			{formatNumber(data.feature_requests.total)}
		</span>
	</h2>
	<Table label="Feature requests">
		<thead>
			<tr>
				<th>Request</th>
				<th>From</th>
				<th>When</th>
			</tr>
		</thead>
		<tbody>
			{#each data.feature_requests.items as t (t.id)}
				<tr>
					<td class="max-w-md">
						<a href={resolve('/support/[id]', { id: t.id })} class="font-medium hover:underline">
							{t.subject}
						</a>
						<p class="text-muted-foreground truncate text-xs">{t.preview}</p>
					</td>
					<td class="text-muted-foreground max-w-56 truncate">{t.name ?? t.email}</td>
					<td class="text-muted-foreground whitespace-nowrap">{formatRelative(t.created_at)}</td>
				</tr>
			{:else}
				<tr>
					<td colspan="3" class="text-muted-foreground py-6 text-center">
						No feature requests. People pick “Feature request” in the Help dialog.
					</td>
				</tr>
			{/each}
		</tbody>
	</Table>
{:else if !error}
	<p class="text-muted-foreground py-8 text-center text-sm">Loading…</p>
{/if}
