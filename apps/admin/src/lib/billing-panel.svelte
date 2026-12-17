<script lang="ts">
	import ExternalLinkIcon from '@lucide/svelte/icons/external-link';
	import type { Schema } from '@texink/api-client';
	import { Alert, AlertDescription, Badge, Button, Skeleton } from '@texink/ui';

	import { formatDate, formatDateTime } from './format.ts';
	import { formatMoney, planLabel, statusLabel, statusTone } from './money.ts';
	import RefundButton from './refund-button.svelte';
	import RetryButton from './retry-button.svelte';
	import { message, session } from './session.svelte.ts';
	import StatTile from './stat-tile.svelte';
	import SubscriptionActions from './subscription-actions.svelte';
	import Table from './table.svelte';

	/** A workspace's money: subscription with its actions, invoices,
	 * payments (with refunds), disputes. */
	let { workspace, onChange }: { workspace: string; onChange?: () => void } = $props();

	let data = $state<Schema<'WorkspaceBilling'> | null>(null);
	let error = $state<string | null>(null);

	async function load() {
		try {
			const r = await session.api.GET('/api/v1/admin/workspaces/{id}/billing', {
				params: { path: { id: workspace } }
			});
			data = r.data ?? null;
			error = null;
		} catch (e) {
			error = message(e);
		}
	}

	$effect(() => {
		void workspace;
		void load();
	});

	function changed() {
		void load();
		onChange?.();
	}

	const cur = $derived(data?.currency ?? 'usd');
	const live = $derived(
		data?.subscriptions.filter((s) => !s.ended_at && s.status !== 'canceled') ?? []
	);
	const past = $derived(
		data?.subscriptions.filter((s) => s.ended_at || s.status === 'canceled') ?? []
	);
	const openDisputes = $derived(
		data?.disputes.filter((d) => ['needs_response', 'warning_needs_response'].includes(d.status)) ??
			[]
	);
</script>

{#if error}
	<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
{:else if !data}
	<Skeleton class="h-40" />
{:else}
	<div class="grid grid-cols-2 gap-3 md:grid-cols-4">
		<StatTile
			label="MRR"
			value={formatMoney(data.mrr, cur)}
			hint="what this account pays a month"
		/>
		<StatTile
			label="Paid to date"
			value={formatMoney(data.lifetime_paid - data.lifetime_refunded, cur)}
			hint="{formatMoney(data.lifetime_refunded, cur)} refunded"
		/>
		<StatTile
			label="Invoices"
			value={String(data.invoices.length)}
			hint="{data.invoices.filter((i) => i.status === 'open').length} unpaid"
			tone={data.invoices.some((i) => i.status === 'open' && i.first_failed_at)
				? 'warning'
				: 'default'}
		/>
		<div class="bg-card flex flex-col justify-between rounded-lg border px-4 py-3">
			<div class="text-muted-foreground text-xs font-medium">Stripe customer</div>
			{#if data.stripe_url}
				<Button
					variant="link"
					class="h-auto justify-start p-0 font-mono text-xs"
					href={data.stripe_url}
					target="_blank"
					rel="noreferrer"
				>
					{data.customer_id}<ExternalLinkIcon class="size-3" />
				</Button>
			{:else}
				<div class="text-muted-foreground text-sm">
					{data.configured ? 'Never paid' : 'Stripe not connected'}
				</div>
			{/if}
		</div>
	</div>

	{#if openDisputes.length > 0}
		<Alert variant="destructive" class="mt-3">
			<AlertDescription>
				{openDisputes.length === 1 ? 'A payment is' : `${openDisputes.length} payments are`} disputed.
				Answer in Stripe by {formatDate(
					openDisputes[0]!.evidence_due_by ?? openDisputes[0]!.created_at
				)}.
			</AlertDescription>
		</Alert>
	{/if}

	<h3 class="mt-5 mb-2 text-sm font-semibold">Subscription</h3>
	{#each live as s (s.id)}
		<div class="bg-card flex flex-wrap items-start justify-between gap-3 rounded-lg border p-4">
			<div class="min-w-0">
				<div class="flex flex-wrap items-center gap-2">
					<span class="font-medium capitalize">{s.plan ?? 'Unknown plan'}</span>
					<Badge variant={statusTone(s.status)}>{statusLabel(s.status)}</Badge>
					{#if s.cancel_at_period_end}<Badge variant="destructive">
							Cancels {s.current_period_end ? formatDate(s.current_period_end) : ''}
						</Badge>{/if}
					{#if s.pause_collection}<Badge variant="outline">Charging paused</Badge>{/if}
				</div>
				<p class="text-muted-foreground mt-1 text-sm tabular-nums">
					{formatMoney(s.mrr, s.currency)} a month · billed {s.interval === 'year'
						? 'yearly'
						: 'monthly'}{s.quantity > 1 ? ` · ${s.quantity} seats` : ''} · since {formatDate(
						s.started_at
					)}
				</p>
				<p class="text-muted-foreground text-sm">
					{#if s.status === 'trialing' && s.trial_end}Free until {formatDate(s.trial_end)}
					{:else if s.current_period_end}{s.cancel_at_period_end ? 'Ends' : 'Renews'} on
						{formatDate(s.current_period_end)}{/if}
				</p>
				{#if s.cancellation_feedback || s.cancellation_reason}
					<p class="mt-1 text-sm">
						Reason given: {statusLabel(s.cancellation_feedback ?? s.cancellation_reason ?? '')}
					</p>
				{/if}
			</div>
			<SubscriptionActions subscription={s} plans={data.plans} onDone={changed} />
		</div>
	{:else}
		<p class="text-muted-foreground text-sm">No active subscription.</p>
	{/each}
	{#if past.length > 0}
		<p class="text-muted-foreground mt-2 text-xs">
			Earlier: {past
				.map(
					(s) =>
						`${planLabel(s.plan)} ${formatDate(s.started_at)} – ${s.ended_at ? formatDate(s.ended_at) : '?'}${s.cancellation_feedback ? ` (${statusLabel(s.cancellation_feedback)})` : ''}`
				)
				.join(' · ')}
		</p>
	{/if}

	<h3 class="mt-5 mb-2 text-sm font-semibold">Payments</h3>
	<Table label="Payments">
		<thead>
			<tr><th>Date</th><th>Status</th><th class="num">Amount</th><th>Card</th><th></th></tr>
		</thead>
		<tbody>
			{#each data.charges as c (c.id)}
				<tr>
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
						{#if c.failure_message}<div class="text-muted-foreground text-xs">
								{c.failure_message}
							</div>{/if}
					</td>
					<td class="num">{formatMoney(c.amount, c.currency)}</td>
					<td class="whitespace-nowrap">
						{c.card_brand ?? ''}
						{c.card_last4 ? `•• ${c.card_last4}` : ''}
					</td>
					<td class="text-right"><RefundButton charge={c} onDone={changed} /></td>
				</tr>
			{:else}
				<tr><td colspan="5" class="text-muted-foreground py-6 text-center">No payments.</td></tr>
			{/each}
		</tbody>
	</Table>

	<h3 class="mt-5 mb-2 text-sm font-semibold">Invoices</h3>
	<Table label="Invoices">
		<thead>
			<tr><th>Invoice</th><th>Date</th><th>Status</th><th class="num">Total</th><th></th></tr>
		</thead>
		<tbody>
			{#each data.invoices as inv (inv.id)}
				<tr>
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
					<td class="whitespace-nowrap">{formatDate(inv.created_at)}</td>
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
					</td>
					<td class="num">{formatMoney(inv.total, inv.currency)}</td>
					<td class="text-right"><RetryButton invoice={inv} onDone={changed} /></td>
				</tr>
			{:else}
				<tr><td colspan="5" class="text-muted-foreground py-6 text-center">No invoices.</td></tr>
			{/each}
		</tbody>
	</Table>
{/if}
