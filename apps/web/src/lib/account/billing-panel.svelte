<script lang="ts">
	import CheckIcon from '@lucide/svelte/icons/check';
	import CreditCardIcon from '@lucide/svelte/icons/credit-card';
	import TriangleAlertIcon from '@lucide/svelte/icons/triangle-alert';
	import { page } from '$app/state';
	import type { Schema } from '@texink/api-client';
	import {
		Alert,
		AlertDescription,
		AlertTitle,
		Badge,
		Button,
		Card,
		CardContent,
		CardDescription,
		CardHeader,
		CardTitle,
		cn,
		Spinner
	} from '@texink/ui';

	import CancelDialog from '#lib/account/cancel-dialog.svelte';
	import { formatBytes, formatDate } from '#lib/format.ts';
	import { message, session } from '#lib/session.svelte.ts';

	// The current plan with its billing state, and the plans one can buy.

	type Entitlements = Schema<'Entitlements'>;
	type Billing = Schema<'BillingInfo'>;
	type Plan = Schema<'PlanInfo'>;

	let {
		entitlements,
		onchange
	}: { entitlements: Entitlements; onchange: () => Promise<Entitlements | null> } = $props();

	let billing = $state<Billing | null>(null);
	let plans = $state<Plan[]>([]);
	let annual = $state(true);
	let busy = $state<string | null>(null);
	let error = $state<string | null>(null);
	let activating = $state(page.url.searchParams.get('checkout') === 'success');
	let cancelOpen = $state(false);
	let notice = $state<string | null>(null);

	const NOTICE: Record<string, string> = {
		cancel: 'Your plan is cancelled. You keep everything until the end of the period.',
		pause: 'Your plan is paused. Billing starts again on its own; nothing is lost.',
		discount: 'The discount is applied to your next invoices. Thank you for staying!',
		keep: 'Glad you’re staying.'
	};

	async function resume() {
		busy = 'resume';
		error = null;
		try {
			const { data } = await session.api.POST('/api/v1/me/billing/resume', {});
			if (data) billing = data;
			notice = 'Your plan renews as usual again.';
			await onchange();
		} catch (e) {
			error = message(e);
		} finally {
			busy = null;
		}
	}

	async function load() {
		const [b, p] = await Promise.all([
			session.api.GET('/api/v1/me/billing'),
			session.api.GET('/api/v1/plans')
		]);
		billing = b.data ?? null;
		plans = p.data ?? [];
	}

	$effect(() => {
		load().catch((e) => (error = message(e)));
	});

	// Back from Checkout: Stripe's webhook sets the plan within moments.
	$effect(() => {
		if (!activating) return;
		let tries = 0;
		const timer = setInterval(async () => {
			tries += 1;
			const e = await onchange();
			if ((e && e.plan !== 'free') || tries >= 20) {
				clearInterval(timer);
				activating = false;
				await load();
			}
		}, 1500);
		return () => clearInterval(timer);
	});

	const sub = $derived(billing?.subscription ?? null);
	const live = $derived(sub != null && sub.status !== 'canceled');
	const buyable = $derived(
		plans.filter((p) => !p.per_seat && p.price_monthly_cents > 0 && p.plan !== entitlements.plan)
	);
	const money = (cents: number) =>
		cents % 100 === 0 ? `$${cents / 100}` : `$${(cents / 100).toFixed(2)}`;

	const status = $derived.by(() => {
		const s = entitlements.source;
		if (sub && live) {
			const end = formatDate(sub.current_period_end);
			const period = sub.period === 'annual' ? 'Billed yearly' : 'Billed monthly';
			if (sub.status === 'past_due' || sub.status === 'unpaid') return `${period}. Payment failed.`;
			return sub.cancel_at_period_end
				? `${period}. Ends on ${end}.`
				: `${period}. Renews on ${end}.`;
		}
		if (!s || s.kind === 'default') return 'Free plan.';
		if (s.kind === 'subscription') {
			const end = formatDate(s.current_period_end);
			return s.cancel_at_period_end ? `Ends on ${end}.` : `Renews on ${end}.`;
		}
		if (s.kind === 'lifetime')
			return s.licenses > 1
				? `Lifetime licence (${s.licenses} stacked). Paid once, no renewals.`
				: 'Lifetime licence. Paid once, no renewals.';
		return s.ends_at ? `Granted until ${formatDate(s.ends_at)}.` : 'Granted by TexInk.';
	});

	async function go(
		path: '/api/v1/me/billing/portal' | '/api/v1/me/billing/checkout',
		body?: object
	) {
		error = null;
		try {
			const { data } =
				path === '/api/v1/me/billing/portal'
					? await session.api.POST(path, {})
					: await session.api.POST(path, {
							body: body as Schema<'CheckoutRequest'>
						});
			if (data?.url) window.location.assign(data.url);
			else busy = null;
		} catch (e) {
			error = message(e);
			busy = null;
		}
	}

	function manage() {
		busy = 'portal';
		void go('/api/v1/me/billing/portal');
	}

	function buy(plan: Plan) {
		busy = plan.plan;
		void go('/api/v1/me/billing/checkout', {
			plan: plan.plan,
			period: annual ? 'annual' : 'monthly'
		});
	}

	function highlights(p: Plan): string[] {
		return [
			p.collaborators_per_project == null
				? 'Unlimited collaborators'
				: `${p.collaborators_per_project} collaborators per project`,
			`${formatBytes(p.storage_bytes)} of storage`,
			`${p.ai_credits_monthly.toLocaleString('en-US')} AI credits a month`,
			`Compiles up to ${p.compile_timeout_secs >= 60 ? `${p.compile_timeout_secs / 60} min` : `${p.compile_timeout_secs} s`}`,
			...(p.github_sync ? ['GitHub sync'] : [])
		];
	}
</script>

{#if activating}
	<Alert data-testid="billing-activating">
		<Spinner class="size-4" />
		<AlertTitle>Thank you!</AlertTitle>
		<AlertDescription>
			Your new plan is being switched on. This takes a few seconds.
		</AlertDescription>
	</Alert>
{/if}

{#if sub && live && (sub.status === 'past_due' || sub.status === 'unpaid')}
	<Alert variant="destructive" data-testid="billing-past-due">
		<TriangleAlertIcon />
		<AlertTitle>A payment failed</AlertTitle>
		<AlertDescription>
			<p>
				Update your card{sub.grace_until ? ` by ${formatDate(sub.grace_until)}` : ''} to keep {sub.plan_name}.
				After that, your workspace moves to the Free plan. Your projects stay safe either way.
			</p>
			<Button size="sm" class="mt-2" onclick={manage} disabled={busy != null}>
				Update payment
			</Button>
		</AlertDescription>
	</Alert>
{/if}

<Card>
	<CardHeader>
		<div class="flex flex-wrap items-start justify-between gap-3">
			<div class="grid gap-1.5">
				<CardTitle class="flex items-center gap-2">
					{entitlements.plan_name}
					<Badge variant="secondary">Current plan</Badge>
				</CardTitle>
				<CardDescription data-testid="billing-status">{status}</CardDescription>
			</div>
			{#if billing?.can_manage}
				<Button variant="outline" size="sm" onclick={manage} disabled={busy != null}>
					{#if busy === 'portal'}<Spinner class="size-4" />{:else}<CreditCardIcon />{/if}
					Manage billing
				</Button>
			{/if}
		</div>
	</CardHeader>
	{#if billing?.can_manage}
		<CardContent class="text-muted-foreground -mt-2 grid gap-3 text-sm">
			<p>Change plan, update your card or download invoices, on Stripe's secure page.</p>
			{#if sub && live && sub.status !== 'past_due' && sub.status !== 'unpaid'}
				<div>
					{#if sub.cancel_at_period_end}
						<Button size="sm" onclick={resume} disabled={busy != null}>
							{#if busy === 'resume'}<Spinner class="size-4" />{/if}
							Keep my plan
						</Button>
					{:else}
						<Button
							variant="ghost"
							size="sm"
							class="text-muted-foreground -ml-3"
							onclick={() => (cancelOpen = true)}
						>
							Cancel subscription
						</Button>
					{/if}
				</div>
			{/if}
		</CardContent>
	{/if}
</Card>

{#if notice}
	<Alert data-testid="billing-notice"><AlertDescription>{notice}</AlertDescription></Alert>
{/if}

{#if sub}
	<CancelDialog
		bind:open={cancelOpen}
		periodEnd={sub.current_period_end}
		onDone={async (b, choice) => {
			billing = b;
			notice = NOTICE[choice] ?? null;
			await onchange();
		}}
	/>
{/if}

{#if error}
	<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
{/if}

{#if billing?.available && !live && buyable.length > 0}
	<Card data-testid="billing-plans">
		<CardHeader>
			<div class="flex flex-wrap items-center justify-between gap-3">
				<div class="grid gap-1.5">
					<CardTitle>Upgrade</CardTitle>
					<CardDescription>More people, more AI and longer compiles.</CardDescription>
				</div>
				<div
					class="bg-muted inline-flex rounded-md p-0.5"
					role="radiogroup"
					aria-label="Billing period"
				>
					{#each [{ v: false, l: 'Monthly' }, { v: true, l: 'Yearly −20%' }] as o (o.l)}
						<button
							type="button"
							role="radio"
							aria-checked={annual === o.v}
							class={cn(
								'rounded px-2.5 py-1 text-xs font-medium',
								annual === o.v
									? 'bg-background shadow-sm'
									: 'text-muted-foreground hover:text-foreground'
							)}
							onclick={() => (annual = o.v)}
						>
							{o.l}
						</button>
					{/each}
				</div>
			</div>
		</CardHeader>
		<CardContent class="grid gap-4 sm:grid-cols-2">
			{#each buyable as p (p.plan)}
				{@const cents = annual ? p.price_annual_monthly_cents : p.price_monthly_cents}
				<div class="flex flex-col rounded-lg border p-4" data-testid="billing-plan">
					<p class="font-medium">{p.display_name}</p>
					<p class="mt-1 flex items-baseline gap-1">
						<span class="text-2xl font-semibold tracking-tight">{money(cents)}</span>
						<span class="text-muted-foreground text-sm">/ month</span>
					</p>
					<p class="text-muted-foreground h-4 text-xs">
						{annual ? `${money(p.price_annual_monthly_cents * 12)} billed yearly` : ''}
					</p>
					<ul class="mt-3 grid gap-1.5 text-sm">
						{#each highlights(p) as line (line)}
							<li class="flex gap-2">
								<CheckIcon class="text-primary mt-0.5 size-4 shrink-0" />{line}
							</li>
						{/each}
					</ul>
					<Button class="mt-4" onclick={() => buy(p)} disabled={busy != null}>
						{#if busy === p.plan}<Spinner class="size-4" />{/if}
						Upgrade to {p.display_name}
					</Button>
				</div>
			{/each}
		</CardContent>
	</Card>
{/if}
