<script lang="ts">
	import EllipsisIcon from '@lucide/svelte/icons/ellipsis';
	import type { Schema } from '@texink/api-client';
	import {
		Button,
		DropdownMenu,
		DropdownMenuContent,
		DropdownMenuItem,
		DropdownMenuSeparator,
		DropdownMenuTrigger,
		Input,
		Label
	} from '@texink/ui';

	import { formatDate } from './format.ts';
	import { formatMoney } from './money.ts';
	import ReasonDialog from './reason-dialog.svelte';
	import { session } from './session.svelte.ts';
	import Select from './ui/select.svelte';

	interface Props {
		subscription: Schema<'FinanceSubscription'>;
		plans: Schema<'PlanChoice'>[];
		onDone: () => void;
	}

	let { subscription: s, plans, onDone }: Props = $props();

	type Kind = 'plan' | 'seats' | 'days' | 'coupon' | 'pause' | 'cancel' | 'resume' | 'end';
	let open = $state(false);
	let kind = $state<Kind>('plan');
	let plan = $state('');
	let period = $state('monthly');
	let seats = $state('1');
	let days = $state('14');
	let coupon = $state('');
	const id = $props.id();

	function show(k: Kind) {
		kind = k;
		plan = s.plan ?? plans[0]?.plan ?? '';
		period = s.interval === 'year' ? 'annual' : 'monthly';
		seats = String(s.quantity);
		days = '14';
		coupon = '';
		open = true;
	}

	const ends = $derived(s.current_period_end ? formatDate(s.current_period_end) : 'the period end');
	const chosen = $derived(plans.find((p) => p.plan === plan));
	const TEXT = $derived<Record<Kind, { title: string; description: string; confirm: string }>>({
		plan: {
			title: 'Change plan',
			description:
				'The new price applies now. Stripe prorates: the customer is credited for unused time and charged for the new plan on the next invoice.',
			confirm: 'Change plan'
		},
		seats: {
			title: 'Change seats',
			description: 'Prorated on the next invoice. The team can have as many members as seats.',
			confirm: 'Change seats'
		},
		days: {
			title: 'Give free days',
			description:
				'The next charge moves out by this many days. The plan and its features stay as they are.',
			confirm: 'Give days'
		},
		coupon: {
			title: 'Apply a coupon',
			description:
				'Give the id of a coupon created in Stripe. It replaces any discount the subscription has.',
			confirm: 'Apply coupon'
		},
		pause: {
			title: s.pause_collection ? 'Start charging again?' : 'Stop charging for now?',
			description: s.pause_collection
				? 'Invoices are charged again from the next period.'
				: 'The plan stays active but invoices are voided until you start charging again. Use it for a goodwill pause.',
			confirm: s.pause_collection ? 'Start charging' : 'Pause charging'
		},
		cancel: {
			title: 'Cancel at the end of the period?',
			description: `The plan stays until ${ends}, then the workspace moves to Free. You can undo this until then.`,
			confirm: 'Cancel at period end'
		},
		resume: {
			title: 'Keep the plan?',
			description: 'The planned cancellation is withdrawn and the plan renews as usual.',
			confirm: 'Keep plan'
		},
		end: {
			title: 'End the subscription now?',
			description:
				'The workspace moves to Free at once and no more invoices are sent. No refund is made: refund a payment separately if needed. This cannot be undone.',
			confirm: 'End now'
		}
	});

	async function run(reason: string) {
		const body: Schema<'SubscriptionAction'> = (() => {
			switch (kind) {
				case 'plan':
					return { action: 'change_plan' as const, plan, period, reason };
				case 'seats':
					return { action: 'set_seats' as const, seats: Number(seats), reason };
				case 'days':
					return { action: 'extend_trial' as const, days: Number(days), reason };
				case 'coupon':
					return { action: 'apply_coupon' as const, coupon, reason };
				case 'pause':
					return { action: 'pause_collection' as const, paused: !s.pause_collection, reason };
				case 'cancel':
					return { action: 'cancel' as const, at_period_end: true, reason };
				case 'end':
					return { action: 'cancel' as const, at_period_end: false, reason };
				default:
					return { action: 'resume' as const, reason };
			}
		})();
		await session.api.POST('/api/v1/admin/subscriptions/{id}/actions', {
			params: { path: { id: s.id } },
			body
		});
		onDone();
	}

	const live = $derived(
		!s.ended_at && s.status !== 'canceled' && s.status !== 'incomplete_expired'
	);
</script>

{#if live}
	<DropdownMenu>
		<DropdownMenuTrigger>
			{#snippet child({ props })}
				<Button variant="outline" size="sm" {...props}><EllipsisIcon />Manage</Button>
			{/snippet}
		</DropdownMenuTrigger>
		<DropdownMenuContent align="end">
			<DropdownMenuItem onclick={() => show('plan')}>Change plan…</DropdownMenuItem>
			<DropdownMenuItem onclick={() => show('seats')}>Change seats…</DropdownMenuItem>
			<DropdownMenuItem onclick={() => show('days')}>Give free days…</DropdownMenuItem>
			<DropdownMenuItem onclick={() => show('coupon')}>Apply a coupon…</DropdownMenuItem>
			<DropdownMenuItem onclick={() => show('pause')}>
				{s.pause_collection ? 'Start charging again…' : 'Pause charging…'}
			</DropdownMenuItem>
			<DropdownMenuSeparator />
			{#if s.cancel_at_period_end}
				<DropdownMenuItem onclick={() => show('resume')}>Keep the plan…</DropdownMenuItem>
			{:else}
				<DropdownMenuItem onclick={() => show('cancel')}>Cancel at period end…</DropdownMenuItem>
			{/if}
			<DropdownMenuItem class="text-destructive" onclick={() => show('end')}>
				End now…
			</DropdownMenuItem>
		</DropdownMenuContent>
	</DropdownMenu>
{/if}

<ReasonDialog
	bind:open
	title={TEXT[kind].title}
	description={TEXT[kind].description}
	confirmLabel={TEXT[kind].confirm}
	destructive={kind === 'end'}
	onConfirm={run}
>
	{#snippet fields()}
		{#if kind === 'plan'}
			<div class="grid grid-cols-2 gap-3">
				<div class="grid gap-1.5">
					<Label for="{id}-plan">Plan</Label>
					<Select id="{id}-plan" bind:value={plan}>
						{#each plans as p (p.plan)}<option value={p.plan}>{p.display_name}</option>{/each}
					</Select>
				</div>
				<div class="grid gap-1.5">
					<Label for="{id}-period">Billed</Label>
					<Select id="{id}-period" bind:value={period}>
						<option value="monthly">Monthly</option>
						<option value="annual">Yearly</option>
					</Select>
				</div>
			</div>
			{#if chosen}
				<p class="text-muted-foreground text-xs">
					{period === 'annual'
						? `${formatMoney(chosen.price_annual_monthly_cents * 12, s.currency)} a year`
						: `${formatMoney(chosen.price_monthly_cents, s.currency)} a month`}{chosen.per_seat
						? ' per seat'
						: ''}
				</p>
			{/if}
		{:else if kind === 'seats'}
			<div class="grid gap-1.5">
				<Label for="{id}-seats">Seats</Label>
				<Input id="{id}-seats" type="number" min="1" max="10000" required bind:value={seats} />
			</div>
		{:else if kind === 'days'}
			<div class="grid gap-1.5">
				<Label for="{id}-days">Free days</Label>
				<Input id="{id}-days" type="number" min="1" max="365" required bind:value={days} />
			</div>
		{:else if kind === 'coupon'}
			<div class="grid gap-1.5">
				<Label for="{id}-coupon">Coupon id</Label>
				<Input id="{id}-coupon" required placeholder="STUDENT20" bind:value={coupon} />
			</div>
		{/if}
	{/snippet}
</ReasonDialog>
