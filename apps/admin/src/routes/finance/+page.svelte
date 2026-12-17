<script lang="ts">
	import DownloadIcon from '@lucide/svelte/icons/download';
	import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
	import { resolve } from '$app/paths';
	import type { Schema } from '@texink/api-client';
	import {
		Alert,
		AlertDescription,
		AlertTitle,
		Button,
		DropdownMenu,
		DropdownMenuContent,
		DropdownMenuItem,
		DropdownMenuTrigger,
		Skeleton
	} from '@texink/ui';

	import BarList from '#lib/bar-list.svelte';
	import ColumnChart from '#lib/column-chart.svelte';
	import { formatDateTime, formatNumber, formatRelative } from '#lib/format.ts';
	import { formatChange, formatMoney, formatMonth, formatPercent } from '#lib/money.ts';
	import MovementChart from '#lib/movement-chart.svelte';
	import PageHeader from '#lib/page-header.svelte';
	import { message, session } from '#lib/session.svelte.ts';
	import StatTile from '#lib/stat-tile.svelte';
	import Select from '#lib/ui/select.svelte';

	let data = $state<Schema<'FinanceOverview'> | null>(null);
	let error = $state<string | null>(null);
	let months = $state('12');
	let syncing = $state(false);
	let syncNote = $state<string | null>(null);

	async function load() {
		try {
			const r = await session.api.GET('/api/v1/admin/finance', {
				params: { query: { months: Number(months) } }
			});
			data = r.data ?? null;
			error = null;
		} catch (e) {
			error = message(e);
		}
	}

	$effect(() => {
		void months;
		void load();
	});

	async function sync(full: boolean) {
		syncing = true;
		syncNote = null;
		try {
			const { data: r } = await session.api.POST('/api/v1/admin/finance/sync', {
				body: { full }
			});
			syncNote = r
				? r.backfilled
					? `Imported ${formatNumber(r.objects)} objects from Stripe.`
					: `Up to date: ${formatNumber(r.events)} missed events replayed, ${formatNumber(r.fees)} fees filled in.`
				: null;
			await load();
		} catch (e) {
			syncNote = message(e);
		} finally {
			syncing = false;
		}
	}

	async function download(kind: string) {
		const res = await session.authedFetch(`/api/v1/admin/finance/export.csv?kind=${kind}`);
		const blob = await res.blob();
		const url = URL.createObjectURL(blob);
		const a = document.createElement('a');
		a.href = url;
		a.download = `texink-${kind}.csv`;
		a.click();
		URL.revokeObjectURL(url);
	}

	const cur = $derived(data?.currency ?? 'usd');
	const money = (cents: number) => formatMoney(cents, cur, true);
	const thisMonth = $derived(data?.cash.at(-1));
	const lastMonth = $derived(data?.cash.at(-2));
	const trials = $derived(
		data && data.trials_ended_90d > 0 ? data.trials_converted_90d / data.trials_ended_90d : null
	);
	const maxCohort = $derived(Math.max(...(data?.cohorts.map((c) => c.retained.length) ?? [0]), 0));
	const empty = $derived(
		data !== null && data.months.every((m) => m.mrr === 0) && data.cash.every((c) => c.gross === 0)
	);
</script>

<PageHeader
	title="Finance"
	description="Revenue from Stripe: recurring revenue, churn, cash and failed payments."
>
	{#snippet actions()}
		<Select size="sm" bind:value={months} aria-label="Period">
			<option value="6">6 months</option>
			<option value="12">12 months</option>
			<option value="24">24 months</option>
		</Select>
		<DropdownMenu>
			<DropdownMenuTrigger>
				{#snippet child({ props })}
					<Button variant="outline" size="sm" {...props}><DownloadIcon />Export</Button>
				{/snippet}
			</DropdownMenuTrigger>
			<DropdownMenuContent align="end">
				<DropdownMenuItem onclick={() => download('charges')}>Payments (CSV)</DropdownMenuItem>
				<DropdownMenuItem onclick={() => download('invoices')}>Invoices (CSV)</DropdownMenuItem>
				<DropdownMenuItem onclick={() => download('refunds')}>Refunds (CSV)</DropdownMenuItem>
				<DropdownMenuItem onclick={() => download('subscriptions')}>
					Subscriptions (CSV)
				</DropdownMenuItem>
			</DropdownMenuContent>
		</DropdownMenu>
		<Button
			variant="outline"
			size="sm"
			disabled={syncing || !data?.configured}
			onclick={() => sync(false)}
		>
			<RefreshCwIcon class={syncing ? 'animate-spin' : ''} />Sync with Stripe
		</Button>
	{/snippet}
</PageHeader>

{#if error}
	<Alert variant="destructive" class="mb-4"><AlertDescription>{error}</AlertDescription></Alert>
{/if}

{#if !data}
	<div class="grid grid-cols-2 gap-3 md:grid-cols-4">
		{#each Array(8) as _, i (i)}<Skeleton class="h-[86px]" />{/each}
	</div>
{:else}
	{#if !data.configured}
		<Alert class="mb-4">
			<AlertTitle>Stripe is not connected yet</AlertTitle>
			<AlertDescription>
				Set the Stripe secret key and webhook secret on the server. The first sync then imports the
				whole history, and the figures below fill in.
			</AlertDescription>
		</Alert>
	{:else if empty}
		<Alert class="mb-4">
			<AlertTitle>No revenue yet</AlertTitle>
			<AlertDescription>
				Nothing has been paid through Stripe so far. Figures appear with the first subscription.
			</AlertDescription>
		</Alert>
	{/if}

	<div class="grid grid-cols-2 gap-3 md:grid-cols-4">
		<StatTile
			label="MRR"
			value={money(data.mrr)}
			hint="{formatChange(data.mrr_30d_ago, data.mrr)} in 30 days"
		/>
		<StatTile label="ARR" value={money(data.arr)} hint="MRR × 12" />
		<StatTile
			label="Paying customers"
			value={formatNumber(data.paying_customers)}
			hint="ARPA {money(data.arpa)} a month"
		/>
		<StatTile
			label="Lifetime value"
			value={data.ltv === null || data.ltv === undefined ? '–' : money(data.ltv)}
			hint="ARPA over monthly churn, 90 days"
		/>
		<StatTile
			label="Customer churn, 30 days"
			value={formatPercent(data.retention_30d.logo_churn)}
			hint="{formatNumber(data.retention_30d.churned_customers)} of {formatNumber(
				data.retention_30d.customers_start
			)} left"
			tone={(data.retention_30d.logo_churn ?? 0) > 0.05 ? 'warning' : 'default'}
		/>
		<StatTile
			label="Net revenue retention"
			value={formatPercent(data.retention_30d.net_retention, 0)}
			hint="gross {formatPercent(data.retention_30d.gross_retention, 0)} · 30 days"
		/>
		<StatTile
			label="Trial conversion"
			value={formatPercent(trials, 0)}
			hint="{formatNumber(data.trials_converted_90d)} of {formatNumber(
				data.trials_ended_90d
			)} trials · 90 days"
		/>
		<StatTile
			label="Cash this month"
			value={money(thisMonth?.net ?? 0)}
			hint="net · {money(thisMonth?.gross ?? 0)} paid{lastMonth
				? ` · last month ${money(lastMonth.net)}`
				: ''}"
		/>
	</div>

	{#if data.dunning_30d.at_risk_invoices > 0 || data.disputes_open > 0}
		<Alert variant="destructive" class="mt-4">
			<AlertTitle>Money at risk</AlertTitle>
			<AlertDescription>
				<p>
					{#if data.dunning_30d.at_risk_invoices > 0}
						<a class="underline" href="{resolve('/finance/payments')}?tab=failed">
							{formatNumber(data.dunning_30d.at_risk_invoices)} unpaid
							{data.dunning_30d.at_risk_invoices === 1 ? 'invoice' : 'invoices'} ({formatMoney(
								data.dunning_30d.at_risk,
								cur
							)})
						</a>{data.disputes_open > 0 ? ' · ' : ''}
					{/if}
					{#if data.disputes_open > 0}
						<a class="underline" href="{resolve('/finance/payments')}?tab=disputes">
							{formatNumber(data.disputes_open)} open
							{data.disputes_open === 1 ? 'dispute' : 'disputes'}
						</a>
					{/if}
				</p>
			</AlertDescription>
		</Alert>
	{/if}

	<div class="mt-6 grid gap-3 lg:grid-cols-2">
		<ColumnChart
			title="Monthly recurring revenue"
			unit="MRR"
			line
			monthly
			format={money}
			points={data.months.map((m) => ({ day: m.month, value: m.mrr }))}
		/>
		<MovementChart months={data.months} currency={cur} />
		<ColumnChart
			title="Cash collected, net of refunds and fees"
			unit="Net"
			monthly
			format={money}
			points={data.cash.map((c) => ({ day: c.month, value: c.net }))}
		/>
		<ColumnChart
			title="Paying customers"
			unit="Customers"
			line
			monthly
			points={data.months.map((m) => ({ day: m.month, value: m.customers }))}
		/>
	</div>

	<div class="mt-6 grid gap-3 lg:grid-cols-3">
		<section class="bg-card rounded-lg border p-4">
			<h2 class="text-sm font-medium">Failed payments, 30 days</h2>
			<dl class="mt-3 space-y-2 text-sm tabular-nums">
				<div class="flex justify-between gap-2">
					<dt class="text-muted-foreground">Unpaid now</dt>
					<dd>
						{formatMoney(data.dunning_30d.at_risk, cur)} · {formatNumber(
							data.dunning_30d.at_risk_invoices
						)}
					</dd>
				</div>
				<div class="flex justify-between gap-2">
					<dt class="text-muted-foreground">Recovered</dt>
					<dd>
						{formatMoney(data.dunning_30d.recovered, cur)} · {formatNumber(
							data.dunning_30d.recovered_invoices
						)}
					</dd>
				</div>
				<div class="flex justify-between gap-2">
					<dt class="text-muted-foreground">Lost</dt>
					<dd>
						{formatMoney(data.dunning_30d.lost, cur)} · {formatNumber(
							data.dunning_30d.lost_invoices
						)}
					</dd>
				</div>
			</dl>
			<a
				class="text-muted-foreground mt-3 inline-block text-xs underline"
				href="{resolve('/finance/payments')}?tab=failed"
			>
				See failed payments
			</a>
		</section>
		<section class="bg-card rounded-lg border p-4">
			<h2 class="text-sm font-medium">Revenue movements, 30 days</h2>
			<dl class="mt-3 space-y-2 text-sm tabular-nums">
				{#each [['New customers', data.retention_30d.new], ['Upgrades', data.retention_30d.expansion], ['Came back', data.retention_30d.reactivation], ['Downgrades', data.retention_30d.contraction], ['Churn', data.retention_30d.churn]] as [label, value] (label)}
					<div class="flex justify-between gap-2">
						<dt class="text-muted-foreground">{label}</dt>
						<dd>{formatMoney(Number(value), cur)}</dd>
					</div>
				{/each}
			</dl>
		</section>
		<section class="bg-card rounded-lg border p-4">
			<h2 class="text-sm font-medium">This month</h2>
			<dl class="mt-3 space-y-2 text-sm tabular-nums">
				<div class="flex justify-between gap-2">
					<dt class="text-muted-foreground">Payments</dt>
					<dd>
						{formatMoney(thisMonth?.gross ?? 0, cur)} · {formatNumber(thisMonth?.payments ?? 0)}
					</dd>
				</div>
				<div class="flex justify-between gap-2">
					<dt class="text-muted-foreground">Refunds</dt>
					<dd>{formatMoney(thisMonth?.refunds ?? 0, cur)}</dd>
				</div>
				<div class="flex justify-between gap-2">
					<dt class="text-muted-foreground">Stripe fees</dt>
					<dd>{formatMoney(thisMonth?.fees ?? 0, cur)}</dd>
				</div>
				<div class="flex justify-between gap-2">
					<dt class="text-muted-foreground">Disputes lost</dt>
					<dd>{formatMoney(thisMonth?.disputes_lost ?? 0, cur)}</dd>
				</div>
				{#if data.print.length > 0}
					<div class="flex justify-between gap-2">
						<dt class="text-muted-foreground">Printed copies</dt>
						<dd>{formatMoney(data.print.at(-1)?.amount ?? 0, cur)}</dd>
					</div>
				{/if}
			</dl>
		</section>
	</div>

	<div class="mt-6 grid gap-3 lg:grid-cols-3">
		<BarList
			title="MRR by plan"
			format={money}
			empty="No paying customers."
			rows={data.by_plan.map((s) => ({
				key: s.key,
				label: s.key.charAt(0).toUpperCase() + s.key.slice(1),
				value: s.mrr,
				detail: `${formatNumber(s.customers)} paying`
			}))}
		/>
		<BarList
			title="MRR by billing period"
			format={money}
			empty="No paying customers."
			rows={data.by_period.map((s) => ({
				key: s.key,
				label: s.key === 'annual' ? 'Yearly' : 'Monthly',
				value: s.mrr,
				detail: `${formatNumber(s.customers)} paying`
			}))}
		/>
		<BarList
			title="MRR by country"
			format={money}
			empty="No paying customers."
			rows={data.by_country.map((s) => ({
				key: s.key,
				label: s.key === 'unknown' ? 'Unknown' : s.key,
				value: s.mrr,
				detail: `${formatNumber(s.customers)} paying`
			}))}
		/>
	</div>

	<section class="bg-card mt-6 rounded-lg border p-4">
		<h2 class="text-sm font-medium">Customer retention by first month</h2>
		<p class="text-muted-foreground text-xs">
			Of the customers who first paid in a month, the share still paying in each month after.
		</p>
		{#if data.cohorts.every((c) => c.customers === 0)}
			<p class="text-muted-foreground mt-3 text-sm">No customers yet.</p>
		{:else}
			<div class="mt-3 overflow-x-auto">
				<table class="w-full min-w-[36rem] text-xs tabular-nums">
					<thead>
						<tr class="text-muted-foreground">
							<th class="py-1 pr-2 text-left font-medium">First paid</th>
							<th class="py-1 pr-2 text-right font-medium">Customers</th>
							{#each Array(maxCohort) as _, k (k)}
								<th class="py-1 text-center font-medium">M{k}</th>
							{/each}
						</tr>
					</thead>
					<tbody>
						{#each data.cohorts.filter((c) => c.customers > 0) as c (c.month)}
							<tr class="border-t">
								<td class="py-1 pr-2">{formatMonth(c.month)}</td>
								<td class="py-1 pr-2 text-right">{formatNumber(c.customers)}</td>
								{#each c.retained as n, k (k)}
									{@const share = n / c.customers}
									<td class="p-0.5">
										<div
											class="rounded px-1 py-1 text-center"
											style="background: color-mix(in oklab, var(--chart-1) {Math.round(
												share * 70
											)}%, transparent); color: {share > 0.55 ? 'white' : 'var(--foreground)'};"
											title="{n} of {c.customers}"
										>
											{Math.round(share * 100)}%
										</div>
									</td>
								{/each}
							</tr>
						{/each}
					</tbody>
				</table>
			</div>
		{/if}
	</section>

	<p class="text-muted-foreground mt-6 text-xs">
		Amounts in {cur.toUpperCase()}.
		{#if data.other_currencies.length > 0}
			Not counted: {data.other_currencies.map((c) => c.currency.toUpperCase()).join(', ')}.
		{/if}
		{#if data.sync.last_run_at}
			Last sync with Stripe {formatRelative(data.sync.last_run_at)}
			({formatDateTime(data.sync.last_run_at)}).
		{:else if data.configured}
			Not synced with Stripe yet.
		{/if}
		{#if data.sync.last_error}
			<span class="text-destructive">Last sync failed: {data.sync.last_error}</span>
		{/if}
		{#if syncNote}<span class="text-foreground">{syncNote}</span>{/if}
		{#if data.configured}
			<button class="underline" disabled={syncing} onclick={() => sync(true)}>
				Import the whole history again
			</button>
		{/if}
	</p>
{/if}
