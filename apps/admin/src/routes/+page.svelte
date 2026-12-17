<script lang="ts">
	import CheckIcon from '@lucide/svelte/icons/circle-check';
	import { resolve } from '$app/paths';
	import type { Schema } from '@texink/api-client';
	import { Alert, AlertDescription, Badge, Skeleton } from '@texink/ui';
	import type { Snippet } from 'svelte';

	import {
		formatBytes,
		formatCompact,
		formatDate,
		formatDuration,
		formatNumber,
		formatRelative,
		formatUsd
	} from '#lib/format.ts';
	import { apiFilter, HEALTH_LABEL, type SegmentFilter } from '#lib/crm.ts';
	import { formatChange, formatMoney, planLabel, statusLabel } from '#lib/money.ts';
	import PageHeader from '#lib/page-header.svelte';
	import PayerLink from '#lib/payer-link.svelte';
	import { message, session } from '#lib/session.svelte.ts';
	import StatTile from '#lib/stat-tile.svelte';

	let overview = $state<Schema<'Overview'> | null>(null);
	let finance = $state<Schema<'FinanceOverview'> | null>(null);
	let failed = $state<Schema<'Page_FinanceInvoice'> | null>(null);
	let disputes = $state<Schema<'Page_FinanceDispute'> | null>(null);
	let ending = $state<Schema<'Page_FinanceSubscription'> | null>(null);
	let trials = $state<Schema<'Page_FinanceSubscription'> | null>(null);
	let support = $state<Schema<'Page_SupportTicket'> | null>(null);
	let atRisk = $state<Schema<'SegmentPreview'> | null>(null);
	let ops = $state<Schema<'OpsSummary'> | null>(null);
	let error = $state<string | null>(null);

	/** Paying customers whose health score dropped below 40. */
	const AT_RISK: SegmentFilter = { paying: true, health: ['risk'] };

	async function load() {
		try {
			const api = session.api;
			const [o, f, inv, d, e, t, s, r, x] = await Promise.all([
				api.GET('/api/v1/admin/overview'),
				api.GET('/api/v1/admin/finance', { params: { query: { months: 3 } } }),
				api.GET('/api/v1/admin/finance/invoices', { params: { query: { failed: true } } }),
				api.GET('/api/v1/admin/finance/disputes', { params: { query: { open: true } } }),
				api.GET('/api/v1/admin/finance/subscriptions', { params: { query: { status: 'ending' } } }),
				api.GET('/api/v1/admin/finance/subscriptions', {
					params: { query: { status: 'trialing_soon' } }
				}),
				api.GET('/api/v1/admin/support/tickets', { params: { query: { status: 'open' } } }),
				api.POST('/api/v1/admin/segments/preview', {
					body: { filter: apiFilter(AT_RISK), page: 1 }
				}),
				api.GET('/api/v1/admin/ops/summary')
			]);
			overview = o.data ?? null;
			finance = f.data ?? null;
			failed = inv.data ?? null;
			disputes = d.data ?? null;
			ending = e.data ?? null;
			trials = t.data ?? null;
			support = s.data ?? null;
			atRisk = r.data ?? null;
			ops = x.data ?? null;
			error = null;
		} catch (e) {
			error = message(e);
		}
	}

	$effect(() => {
		void load();
		const timer = setInterval(load, 60_000);
		return () => clearInterval(timer);
	});

	const cur = $derived(finance?.currency ?? 'usd');
	const month = $derived(finance?.months.at(-1));
	const cash = $derived(finance?.cash.at(-1));
	const queueBacking = $derived((overview?.queue_wait_p95_ms ?? 0) > 10_000);
	const todo = $derived(
		(failed?.total ?? 0) +
			(disputes?.total ?? 0) +
			(ending?.total ?? 0) +
			(trials?.total ?? 0) +
			(support?.total ?? 0) +
			(atRisk?.members.total ?? 0)
	);
	/** Operations that need a decision, each with the page that handles it. */
	const opsAlerts = $derived(
		ops
			? [
					ops.maintenance && {
						text: 'Maintenance mode is on: only operators can change anything.',
						href: resolve('/status')
					},
					ops.active_incidents > 0 && {
						text: `${ops.active_incidents} open incident${ops.active_incidents > 1 ? 's' : ''} on the status page.`,
						href: resolve('/status')
					},
					ops.privacy_overdue > 0 && {
						text: `${ops.privacy_overdue} privacy request${ops.privacy_overdue > 1 ? 's are' : ' is'} past the 30-day deadline.`,
						href: resolve('/privacy')
					},
					ops.privacy_open > 0 &&
						ops.privacy_overdue === 0 && {
							text: `${ops.privacy_open} privacy request${ops.privacy_open > 1 ? 's' : ''} to answer.`,
							href: resolve('/privacy')
						},
					ops.fraud_warnings > 0 && {
						text: `${ops.fraud_warnings} early fraud warning${ops.fraud_warnings > 1 ? 's' : ''} from Stripe to review.`,
						href: resolve('/abuse')
					},
					ops.dead_jobs > 0 && {
						text: `${ops.dead_jobs} background job${ops.dead_jobs > 1 ? 's' : ''} gave up.`,
						href: resolve('/jobs')
					}
				].filter((a) => a !== false)
			: []
	);
	const platformAlerts = $derived(
		overview
			? [
					overview.workers === 0 && 'No compile worker is connected: compiles wait.',
					queueBacking &&
						`Compiles wait ${formatDuration(overview.queue_wait_p95_ms)} (p95) before starting.`,
					overview.compiles_24h > 20 &&
						overview.compile_failures_24h / overview.compiles_24h > 0.3 &&
						`${formatNumber(overview.compile_failures_24h)} of ${formatNumber(overview.compiles_24h)} compiles failed in 24 hours.`,
					finance?.sync.last_error && `The last Stripe sync failed: ${finance.sync.last_error}`
				].filter((a): a is string => Boolean(a))
			: []
	);
</script>

{#snippet card(title: string, href: string, count: number, body: Snippet)}
	<section class="bg-card rounded-lg border">
		<header class="flex items-center justify-between gap-2 border-b px-4 py-2.5">
			<h2 class="text-sm font-medium">
				{title}
				{#if count > 0}<Badge variant="secondary" class="ml-1 tabular-nums">{count}</Badge>{/if}
			</h2>
			<a class="text-muted-foreground text-xs hover:underline" {href}>See all</a>
		</header>
		<div class="px-4 py-2">{@render body()}</div>
	</section>
{/snippet}

{#snippet none(text: string)}
	<p class="text-muted-foreground flex items-center gap-2 py-2 text-sm">
		<CheckIcon class="text-success size-4" />{text}
	</p>
{/snippet}

<PageHeader
	title="Today"
	description="What needs you now, and how the business and the platform are doing."
/>

{#if error}
	<Alert variant="destructive" class="mb-4"><AlertDescription>{error}</AlertDescription></Alert>
{/if}

{#if !overview || !finance}
	<div class="grid grid-cols-2 gap-3 md:grid-cols-4">
		{#each Array(4) as _, i (i)}<Skeleton class="h-[86px]" />{/each}
	</div>
	<div class="mt-6 grid gap-3 lg:grid-cols-2">
		{#each Array(4) as _, i (i)}<Skeleton class="h-40" />{/each}
	</div>
{:else}
	<div class="grid grid-cols-2 gap-3 md:grid-cols-4">
		<StatTile
			label="MRR"
			value={formatMoney(finance.mrr, cur, true)}
			hint="{formatChange(finance.mrr_30d_ago, finance.mrr)} in 30 days"
		/>
		<StatTile
			label="New MRR this month"
			value={formatMoney(
				(month?.new ?? 0) + (month?.reactivation ?? 0) + (month?.expansion ?? 0),
				cur,
				true
			)}
			hint="new customers, returns and upgrades"
		/>
		<StatTile
			label="Lost MRR this month"
			value={formatMoney(-((month?.churn ?? 0) + (month?.contraction ?? 0)), cur, true)}
			hint="churn and downgrades"
			tone={(month?.churn ?? 0) < 0 ? 'warning' : 'default'}
		/>
		<StatTile
			label="Cash this month"
			value={formatMoney(cash?.net ?? 0, cur, true)}
			hint="net of refunds and Stripe fees"
		/>
	</div>

	{#if platformAlerts.length > 0}
		<Alert variant="destructive" class="mt-4">
			<AlertDescription>
				<ul class="list-disc pl-4">
					{#each platformAlerts as a (a)}<li>{a}</li>{/each}
				</ul>
			</AlertDescription>
		</Alert>
	{/if}

	{#if opsAlerts.length > 0}
		<Alert class="border-warning mt-4">
			<AlertDescription>
				<ul class="list-disc pl-4">
					{#each opsAlerts as a (a.text)}
						<li><a href={a.href} class="hover:underline">{a.text}</a></li>
					{/each}
				</ul>
			</AlertDescription>
		</Alert>
	{/if}

	<h2 class="mt-6 mb-3 text-base font-semibold">
		To do {#if todo === 0}<span class="text-muted-foreground text-sm font-normal">
				· nothing waiting
			</span>{/if}
	</h2>
	<div class="grid gap-3 lg:grid-cols-2">
		{#snippet supportBody()}
			{#each support?.items.slice(0, 5) ?? [] as t (t.id)}
				<a
					href={resolve('/support/[id]', { id: t.id })}
					class="hover:bg-muted/40 -mx-2 flex items-start justify-between gap-3 rounded border-b px-2 py-2 text-sm last:border-0"
				>
					<div class="min-w-0">
						<div class="truncate font-medium">{t.subject}</div>
						<div class="text-muted-foreground truncate text-xs">{t.name ?? t.email}</div>
					</div>
					<div class="text-muted-foreground shrink-0 text-right text-xs">
						waiting {formatRelative(t.last_customer_at)}
						{#if t.priority === 'high' || t.priority === 'urgent'}
							<div><Badge variant="destructive">{t.priority}</Badge></div>
						{/if}
					</div>
				</a>
			{:else}
				{@render none('Every customer has an answer.')}
			{/each}
		{/snippet}
		{@render card('Customers waiting', resolve('/support'), support?.total ?? 0, supportBody)}

		{#snippet failedBody()}
			{#each failed?.items.slice(0, 5) ?? [] as inv (inv.id)}
				<div class="flex items-start justify-between gap-3 border-b py-2 text-sm last:border-0">
					<div class="min-w-0"><PayerLink payer={inv.payer} /></div>
					<div class="shrink-0 text-right">
						<div class="font-medium tabular-nums">
							{formatMoney(inv.amount_remaining, inv.currency)}
						</div>
						<div class="text-muted-foreground text-xs">
							{inv.first_failed_at ? `failed ${formatRelative(inv.first_failed_at)}` : ''}
							{inv.attempt_count > 1 ? ` · ${inv.attempt_count} tries` : ''}
						</div>
					</div>
				</div>
			{:else}
				{@render none('Every invoice is paid.')}
			{/each}
		{/snippet}
		{@render card(
			'Failed payments',
			`${resolve('/finance/payments')}?tab=failed`,
			failed?.total ?? 0,
			failedBody
		)}

		{#snippet disputeBody()}
			{#each disputes?.items.slice(0, 5) ?? [] as d (d.id)}
				<div class="flex items-start justify-between gap-3 border-b py-2 text-sm last:border-0">
					<div class="min-w-0">
						<PayerLink payer={d.payer} />
						<div class="text-muted-foreground text-xs">
							{statusLabel(d.reason ?? 'dispute')} · {statusLabel(d.status)}
						</div>
					</div>
					<div class="shrink-0 text-right">
						<div class="font-medium tabular-nums">{formatMoney(d.amount, d.currency)}</div>
						{#if d.evidence_due_by}<div class="text-destructive text-xs">
								answer by {formatDate(d.evidence_due_by)}
							</div>{/if}
					</div>
				</div>
			{:else}
				{@render none('No open disputes.')}
			{/each}
		{/snippet}
		{@render card(
			'Disputes to answer',
			`${resolve('/finance/payments')}?tab=disputes`,
			disputes?.total ?? 0,
			disputeBody
		)}

		{#snippet endingBody()}
			{#each ending?.items.slice(0, 5) ?? [] as s (s.id)}
				<div class="flex items-start justify-between gap-3 border-b py-2 text-sm last:border-0">
					<div class="min-w-0">
						<PayerLink payer={s.payer} />
						<div class="text-muted-foreground text-xs">
							{planLabel(s.plan)}{s.cancellation_feedback
								? ` · ${statusLabel(s.cancellation_feedback)}`
								: ''}
						</div>
					</div>
					<div class="shrink-0 text-right">
						<div class="font-medium tabular-nums">{formatMoney(s.mrr, s.currency)}/mo</div>
						{#if s.current_period_end}<div class="text-muted-foreground text-xs">
								ends {formatDate(s.current_period_end)}
							</div>{/if}
					</div>
				</div>
			{:else}
				{@render none('Nobody is about to leave.')}
			{/each}
		{/snippet}
		{@render card(
			'Cancelling at period end',
			`${resolve('/finance/payments')}?tab=subscriptions&status=ending`,
			ending?.total ?? 0,
			endingBody
		)}

		{#snippet trialBody()}
			{#each trials?.items.slice(0, 5) ?? [] as s (s.id)}
				<div class="flex items-start justify-between gap-3 border-b py-2 text-sm last:border-0">
					<div class="min-w-0">
						<PayerLink payer={s.payer} />
						<div class="text-muted-foreground text-xs">{planLabel(s.plan)}</div>
					</div>
					<div class="text-muted-foreground shrink-0 text-right text-xs">
						{s.trial_end ? `trial ends ${formatRelative(s.trial_end)}` : ''}
					</div>
				</div>
			{:else}
				{@render none('No trial ends in the next 3 days.')}
			{/each}
		{/snippet}
		{#snippet riskBody()}
			{#each atRisk?.members.items.slice(0, 5) ?? [] as m (m.user_id)}
				<a
					href={resolve('/users/[id]', { id: m.user_id })}
					class="hover:bg-muted/40 -mx-2 flex items-start justify-between gap-3 rounded border-b px-2 py-2 text-sm last:border-0"
				>
					<div class="min-w-0">
						<div class="truncate font-medium">{m.display_name}</div>
						<div class="text-muted-foreground truncate text-xs">
							{planLabel(m.plan)} · {m.last_active_at
								? `active ${formatRelative(m.last_active_at)}`
								: 'never active'}
						</div>
					</div>
					<Badge variant="destructive" class="shrink-0 tabular-nums">
						{HEALTH_LABEL.risk} · {m.health_score}
					</Badge>
				</a>
			{:else}
				{@render none('No paying customer is at risk.')}
			{/each}
		{/snippet}
		{@render card(
			'Paying customers at risk',
			`${resolve('/segments')}?filter=${encodeURIComponent(JSON.stringify(AT_RISK))}`,
			atRisk?.members.total ?? 0,
			riskBody
		)}

		{@render card(
			'Trials ending in 3 days',
			`${resolve('/finance/payments')}?tab=subscriptions&status=trialing_soon`,
			trials?.total ?? 0,
			trialBody
		)}
	</div>

	<h2 class="mt-8 mb-3 text-base font-semibold">Platform</h2>
	<div class="grid grid-cols-2 gap-3 md:grid-cols-4">
		<StatTile
			label="Users"
			value={formatCompact(overview.users)}
			hint="{formatNumber(overview.signups_7d)} new this week · {formatNumber(
				overview.active_today
			)} active today"
		/>
		<StatTile
			label="Compiles, 24 h"
			value={formatCompact(overview.compiles_24h)}
			hint="{formatNumber(overview.compile_failures_24h)} failed · p50 wait {formatDuration(
				overview.queue_wait_p50_ms
			)}"
			tone={queueBacking ? 'warning' : 'default'}
		/>
		<StatTile
			label="Compile workers"
			value={formatNumber(overview.workers)}
			hint="{formatNumber(overview.worker_slots)} slots · {overview.compiles_running} running"
			tone={overview.workers === 0 ? 'warning' : 'default'}
		/>
		<StatTile
			label="AI spend this month"
			value={formatUsd(overview.ai_cost_month_micro_usd)}
			hint="{formatNumber(overview.ai_calls_month)} calls · {formatBytes(
				overview.storage_bytes
			)} stored"
		/>
	</div>
	<p class="text-muted-foreground mt-3 text-sm">
		Charts over time are on <a class="underline" href={resolve('/stats')}>Statistics</a> and
		<a class="underline" href={resolve('/finance')}>Finance</a>.
	</p>
{/if}
