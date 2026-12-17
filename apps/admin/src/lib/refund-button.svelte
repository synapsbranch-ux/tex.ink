<script lang="ts">
	import Undo2Icon from '@lucide/svelte/icons/undo-2';
	import type { Schema } from '@texink/api-client';
	import { Button, Input, Label } from '@texink/ui';

	import { formatMoney } from './money.ts';
	import ReasonDialog from './reason-dialog.svelte';
	import { session } from './session.svelte.ts';
	import Select from './ui/select.svelte';

	/** Refunds a payment, in full or in part. */
	let { charge, onDone }: { charge: Schema<'FinanceCharge'>; onDone: () => void } = $props();

	let open = $state(false);
	let amount = $state('');
	let why = $state('requested_by_customer');
	const left = $derived(charge.amount - charge.amount_refunded);
	const id = $props.id();
</script>

{#if charge.status === 'succeeded' && left > 0}
	<Button
		variant="ghost"
		size="sm"
		class="h-7 text-xs"
		onclick={() => {
			amount = (left / 100).toFixed(2);
			open = true;
		}}
	>
		<Undo2Icon />Refund
	</Button>
{/if}

<ReasonDialog
	bind:open
	title="Refund {formatMoney(left, charge.currency)}?"
	description="The money goes back to the card ({charge.card_brand ??
		'card'} ending {charge.card_last4 ?? '…'}) in 5 to 10 days. This cannot be undone."
	confirmLabel="Refund"
	destructive
	onConfirm={async (reason) => {
		const cents = Math.round(Number(amount.replace(',', '.')) * 100);
		await session.api.POST('/api/v1/admin/charges/{id}/refund', {
			params: { path: { id: charge.id } },
			body: { amount: cents, reason, stripe_reason: why }
		});
		onDone();
	}}
>
	{#snippet fields()}
		<div class="grid grid-cols-2 gap-3">
			<div class="grid gap-1.5">
				<Label for="{id}-amount">Amount ({charge.currency.toUpperCase()})</Label>
				<Input id="{id}-amount" inputmode="decimal" required bind:value={amount} />
			</div>
			<div class="grid gap-1.5">
				<Label for="{id}-why">Stripe reason</Label>
				<Select id="{id}-why" bind:value={why}>
					<option value="requested_by_customer">Asked by the customer</option>
					<option value="duplicate">Duplicate payment</option>
					<option value="fraudulent">Fraud</option>
				</Select>
			</div>
		</div>
	{/snippet}
</ReasonDialog>
