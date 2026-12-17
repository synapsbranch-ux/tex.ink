<script lang="ts">
	import ExternalLinkIcon from '@lucide/svelte/icons/external-link';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import type { Schema } from '@texink/api-client';
	import { Alert, AlertDescription, Badge, Tabs, TabsList, TabsTrigger } from '@texink/ui';

	import BackLink from '#lib/back-link.svelte';
	import { formatDate, formatDateTime, formatNumber, formatRelative } from '#lib/format.ts';
	import { formatMoney, planLabel, statusLabel, statusTone } from '#lib/money.ts';
	import PageHeader from '#lib/page-header.svelte';
	import Pager from '#lib/pager.svelte';
	import PayerLink from '#lib/payer-link.svelte';
	import { setQuery } from '#lib/query.ts';
	import RefundButton from '#lib/refund-button.svelte';
	import RetryButton from '#lib/retry-button.svelte';
	import SearchBox from '#lib/search-box.svelte';
	import { message, session } from '#lib/session.svelte.ts';
	import Table from '#lib/table.svelte';
	import Select from '#lib/ui/select.svelte';

	type Tab = 'failed' | 'payments' | 'invoices' | 'refunds' | 'disputes' | 'subscriptions';
	const TABS: { value: Tab; label: string }[] = [
		{ value: 'failed', label: 'Failed payments' },
		{ value: 'payments', label: 'Payments' },
		{ value: 'invoices', label: 'Invoices' },
		{ value: 'refunds', label: 'Refunds' },
		{ value: 'disputes', label: 'Disputes' },
		{ value: 'subscriptions', label: 'Subscriptions' }
	];

	let tab = $state<Tab>((page.url.searchParams.get('tab') as Tab | null) ?? 'failed');
	let q = $state(page.url.searchParams.get('q') ?? '');
	let status = $state(page.url.searchParams.get('status') ?? '');
	let pageNo = $state(Number(page.url.searchParams.get('page') ?? 1) || 1);
	let error = $state<string | null>(null);
	let invoices = $state<Schema<'Page_FinanceInvoice'> | null>(null);
	let charges = $state<Schema<'Page_FinanceCharge'> | null>(null);
	let refunds = $state<Schema<'Page_FinanceRefund'> | null>(null);
	let disputes = $state<Schema<'Page_FinanceDispute'> | null>(null);
	let subscriptions = $state<Schema<'Page_FinanceSubscription'> | null>(null);
	let tick = $state(0);

	$effect(() => {
		void tick;
		const query = {
			q: q.trim() || undefined,
			status: status || undefined,
			page: pageNo
		};
		const done = () => (error = null);
		const fail = (e: unknown) => (error = message(e));
		if (tab === 'failed' || tab === 'invoices') {
			invoices = null;
			session.api
				.GET('/api/v1/admin/finance/invoices', {
					params: { query: { ...query, failed: tab === 'failed' || undefined } }
				})
				.then(({ data }) => ((invoices = data ?? null), done()))
				.catch(fail);
		} else if (tab === 'payments') {
			charges = null;
			session.api
				.GET('/api/v1/admin/finance/charges', { params: { query } })
				.then(({ data }) => ((charges = data ?? null), done()))
				.catch(fail);
		} else if (tab === 'refunds') {
			refunds = null;
			session.api
				.GET('/api/v1/admin/finance/refunds', { params: { query } })
				.then(({ data }) => ((refunds = data ?? null), done()))
				.catch(fail);
		} else if (tab === 'disputes') {
			disputes = null;
			session.api
				.GET('/api/v1/admin/finance/disputes', { params: { query: { ...query, open: undefined } } })
				.then(({ data }) => ((disputes = data ?? null), done()))
				.catch(fail);
		} else {
			subscriptions = null;
			session.api
				.GET('/api/v1/admin/finance/subscriptions', { params: { query } })
				.then(({ data }) => ((subscriptions = data ?? null), done()))
				.catch(fail);
		}
	});

	function choose(value: string) {
		tab = value as Tab;
		status = '';
		pageNo = 1;
		setQuery({ tab, q, status: null, page: 1 });
	}

	function search(value: string) {
		q = value;
		pageNo = 1;
		setQuery({ tab, q: value, status, page: 1 });
	}

	const reload = () => (tick += 1);
	const total = $derived(
		{
			failed: invoices?.total,
			invoices: invoices?.total,
			payments: charges?.total,
			refunds: refunds?.total,
			disputes: disputes?.total,
			subscriptions: subscriptions?.total
		}[tab] ?? 0
	);
	const STATUSES: Partial<Record<Tab, [string, string][]>> = {
		payments: [
			['succeeded', 'Succeeded'],
			['failed', 'Failed'],
			['refunded', 'Refunded']
		],
		invoices: [
			['paid', 'Paid'],
			['open', 'Open'],
			['void', 'Void'],
			['uncollectible', 'Uncollectible']
		],
		subscriptions: [
			['active', 'Active'],
			['trialing', 'Trialing'],
			['past_due', 'Past due'],
			['ending', 'Cancels at period end'],
			['trialing_soon', 'Trial ends in 3 days'],
			['canceled', 'Canceled']
		]
	};
</script>

<PageHeader
	title="Payments"
	description="Every payment, invoice, refund, dispute and subscription."
>
	{#snippet back()}<BackLink href={resolve('/finance')} label="Finance" />{/snippet}
</PageHeader>

<Tabs value={tab} onValueChange={choose}>
	<div class="-mx-1 mb-3 overflow-x-auto px-1">
		<TabsList>
			{#each TABS as t (t.value)}
				<TabsTrigger value={t.value}>{t.label}</TabsTrigger>
			{/each}
		</TabsList>
	</div>
</Tabs>

<div class="mb-3 flex flex-wrap items-center gap-3">
	{#if tab !== 'refunds' && tab !== 'disputes' && tab !== 'subscriptions'}
		<SearchBox
			bind:value={q}
			label="Search"
			placeholder={tab === 'payments'
				? 'Email, payment id or last 4 digits'
				: 'Email, invoice number or id'}
			onSearch={search}
		/>
	{/if}
	{#if STATUSES[tab]}
		<Select
			size="sm"
			bind:value={status}
			aria-label="Status"
			onchange={() => {
				pageNo = 1;
				setQuery({ tab, q, status, page: 1 });
			}}
		>
			<option value="">Any status</option>
			{#each STATUSES[tab] ?? [] as [value, label] (value)}
				<option {value}>{label}</option>
			{/each}
		</Select>
	{/if}
</div>

{#if error}
	<Alert variant="destructive" class="mb-3"><AlertDescription>{error}</AlertDescription></Alert>
{/if}

{#if tab === 'failed' || tab === 'invoices'}
	<Table label="Invoices">
		<thead>
			<tr>
				<th>Customer</th>
				<th>Invoice</th>
				<th>Status</th>
				<th class="num">Amount</th>
				<th>{tab === 'failed' ? 'First failure' : 'Date'}</th>
				<th>{tab === 'failed' ? 'Next retry' : 'Paid'}</th>
				<th></th>
			</tr>
		</thead>
		<tbody>
			{#each invoices?.items ?? [] as inv (inv.id)}
				<tr>
					<td><PayerLink payer={inv.payer} /></td>
					<td class="font-mono text-xs">
						{#if inv.hosted_invoice_url}
							<a
								href={inv.hosted_invoice_url}
								target="_blank"
								rel="noreferrer"
								class="hover:underline"
							>
								{inv.number ?? inv.id}<ExternalLinkIcon class="ml-1 inline size-3" />
							</a>
						{:else}{inv.number ?? inv.id}{/if}
					</td>
					<td>
						<Badge
							variant={statusTone(
								inv.first_failed_at && inv.status === 'open' ? 'failed' : inv.status
							)}
						>
							{inv.first_failed_at && inv.status === 'open'
								? 'Payment failed'
								: statusLabel(inv.status)}
						</Badge>
						{#if inv.attempt_count > 1}<span class="text-muted-foreground ml-1 text-xs">
								{inv.attempt_count} tries
							</span>{/if}
					</td>
					<td class="num">
						{formatMoney(
							inv.status === 'paid' ? inv.amount_paid : inv.amount_remaining,
							inv.currency
						)}
					</td>
					<td class="whitespace-nowrap">
						{tab === 'failed' && inv.first_failed_at
							? formatRelative(inv.first_failed_at)
							: formatDate(inv.created_at)}
					</td>
					<td class="whitespace-nowrap">
						{#if tab === 'failed'}
							{inv.next_payment_attempt ? formatDateTime(inv.next_payment_attempt) : 'None left'}
						{:else}
							{inv.paid_at ? formatDate(inv.paid_at) : '–'}
						{/if}
					</td>
					<td class="text-right"><RetryButton invoice={inv} onDone={reload} /></td>
				</tr>
			{:else}
				<tr>
					<td colspan="7" class="text-muted-foreground py-8 text-center">
						{invoices
							? tab === 'failed'
								? 'No failed payments waiting. All invoices are paid.'
								: 'No invoices.'
							: 'Loading…'}
					</td>
				</tr>
			{/each}
		</tbody>
	</Table>
{:else if tab === 'payments'}
	<Table label="Payments">
		<thead>
			<tr>
				<th>Customer</th>
				<th>Date</th>
				<th>Status</th>
				<th class="num">Amount</th>
				<th class="num">Fee</th>
				<th>Card</th>
				<th></th>
			</tr>
		</thead>
		<tbody>
			{#each charges?.items ?? [] as c (c.id)}
				<tr>
					<td><PayerLink payer={c.payer} /></td>
					<td class="whitespace-nowrap">{formatDateTime(c.created_at)}</td>
					<td>
						<Badge variant={statusTone(c.status)}>{statusLabel(c.status)}</Badge>
						{#if c.amount_refunded > 0}
							<Badge variant="outline">
								{c.amount_refunded === c.amount
									? 'Refunded'
									: `${formatMoney(c.amount_refunded, c.currency)} refunded`}
							</Badge>
						{/if}
						{#if c.disputed}<Badge variant="destructive">Disputed</Badge>{/if}
						{#if c.failure_message}
							<div class="text-muted-foreground text-xs">{c.failure_message}</div>
						{/if}
					</td>
					<td class="num">{formatMoney(c.amount, c.currency)}</td>
					<td class="num text-muted-foreground">
						{c.fee === null || c.fee === undefined ? '–' : formatMoney(c.fee, c.currency)}
					</td>
					<td class="whitespace-nowrap">
						{c.card_brand ?? ''}
						{c.card_last4 ? `•• ${c.card_last4}` : ''}
						{c.country ? `· ${c.country}` : ''}
					</td>
					<td class="text-right"><RefundButton charge={c} onDone={reload} /></td>
				</tr>
			{:else}
				<tr>
					<td colspan="7" class="text-muted-foreground py-8 text-center">
						{charges ? 'No payments.' : 'Loading…'}
					</td>
				</tr>
			{/each}
		</tbody>
	</Table>
{:else if tab === 'refunds'}
	<Table label="Refunds">
		<thead>
			<tr>
				<th>Customer</th><th>Date</th><th>Status</th><th class="num">Amount</th><th>Reason</th>
			</tr>
		</thead>
		<tbody>
			{#each refunds?.items ?? [] as r (r.id)}
				<tr>
					<td><PayerLink payer={r.payer} /></td>
					<td class="whitespace-nowrap">{formatDateTime(r.created_at)}</td>
					<td><Badge variant={statusTone(r.status)}>{statusLabel(r.status)}</Badge></td>
					<td class="num">{formatMoney(r.amount, r.currency)}</td>
					<td>{r.reason ? statusLabel(r.reason) : '–'}</td>
				</tr>
			{:else}
				<tr>
					<td colspan="5" class="text-muted-foreground py-8 text-center">
						{refunds ? 'No refunds.' : 'Loading…'}
					</td>
				</tr>
			{/each}
		</tbody>
	</Table>
{:else if tab === 'disputes'}
	<p class="text-muted-foreground mb-3 text-sm">
		Answer a dispute with evidence in Stripe's dashboard before its deadline, or the money is lost.
	</p>
	<Table label="Disputes">
		<thead>
			<tr>
				<th>Customer</th><th>Opened</th><th>Status</th><th class="num">Amount</th><th>
					Reason
				</th><th>Answer by</th>
			</tr>
		</thead>
		<tbody>
			{#each disputes?.items ?? [] as d (d.id)}
				<tr>
					<td><PayerLink payer={d.payer} /></td>
					<td class="whitespace-nowrap">{formatDate(d.created_at)}</td>
					<td><Badge variant={statusTone(d.status)}>{statusLabel(d.status)}</Badge></td>
					<td class="num">{formatMoney(d.amount, d.currency)}</td>
					<td>{d.reason ? statusLabel(d.reason) : '–'}</td>
					<td class="whitespace-nowrap">
						{d.evidence_due_by
							? `${formatDate(d.evidence_due_by)} (${formatRelative(d.evidence_due_by)})`
							: '–'}
					</td>
				</tr>
			{:else}
				<tr>
					<td colspan="6" class="text-muted-foreground py-8 text-center">
						{disputes ? 'No disputes.' : 'Loading…'}
					</td>
				</tr>
			{/each}
		</tbody>
	</Table>
{:else}
	<Table label="Subscriptions">
		<thead>
			<tr>
				<th>Customer</th>
				<th>Plan</th>
				<th>Status</th>
				<th class="num">MRR</th>
				<th>Started</th>
				<th>Renews or ends</th>
			</tr>
		</thead>
		<tbody>
			{#each subscriptions?.items ?? [] as s (s.id)}
				<tr>
					<td><PayerLink payer={s.payer} /></td>
					<td>
						{planLabel(s.plan, '–')}
						<span class="text-muted-foreground text-xs">
							· {s.interval === 'year' ? 'yearly' : 'monthly'}{s.quantity > 1
								? ` · ${s.quantity} seats`
								: ''}
						</span>
					</td>
					<td>
						<Badge variant={statusTone(s.status)}>{statusLabel(s.status)}</Badge>
						{#if s.cancel_at_period_end && !s.ended_at}<Badge variant="outline">Cancels</Badge>{/if}
						{#if s.pause_collection}<Badge variant="outline">Paused</Badge>{/if}
					</td>
					<td class="num">{formatMoney(s.mrr, s.currency)}</td>
					<td class="whitespace-nowrap">{formatDate(s.started_at)}</td>
					<td class="whitespace-nowrap">
						{#if s.ended_at}Ended {formatDate(s.ended_at)}
						{:else if s.status === 'trialing' && s.trial_end}Trial ends {formatDate(s.trial_end)}
						{:else if s.current_period_end}{s.cancel_at_period_end ? 'Ends' : 'Renews'}
							{formatDate(s.current_period_end)}{:else}–{/if}
					</td>
				</tr>
			{:else}
				<tr>
					<td colspan="6" class="text-muted-foreground py-8 text-center">
						{subscriptions ? 'No subscriptions.' : 'Loading…'}
					</td>
				</tr>
			{/each}
		</tbody>
	</Table>
{/if}

{#if total > 0}
	<div class="mt-3">
		<Pager
			page={pageNo}
			{total}
			onPage={(p) => {
				pageNo = p;
				setQuery({ tab, q, status, page: p });
			}}
		/>
	</div>
{/if}

<p class="text-muted-foreground mt-2 text-xs">{formatNumber(total)} in all.</p>
