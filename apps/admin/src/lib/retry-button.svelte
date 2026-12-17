<script lang="ts">
	import RotateCwIcon from '@lucide/svelte/icons/rotate-cw';
	import type { Schema } from '@texink/api-client';
	import { Button } from '@texink/ui';

	import { formatMoney } from './money.ts';
	import ReasonDialog from './reason-dialog.svelte';
	import { session } from './session.svelte.ts';

	/** Charges an open invoice again with the card on file. */
	let { invoice, onDone }: { invoice: Schema<'FinanceInvoice'>; onDone: () => void } = $props();
	let open = $state(false);
</script>

{#if invoice.status === 'open'}
	<Button variant="ghost" size="sm" class="h-7 text-xs" onclick={() => (open = true)}>
		<RotateCwIcon />Retry
	</Button>
{/if}

<ReasonDialog
	bind:open
	title="Charge {formatMoney(invoice.amount_remaining, invoice.currency)} again?"
	description="Stripe tries the card on file now. If it is declined again, the invoice stays open and Stripe keeps its own retry schedule."
	confirmLabel="Charge now"
	onConfirm={async (reason) => {
		try {
			await session.api.POST('/api/v1/admin/invoices/{id}/retry', {
				params: { path: { id: invoice.id } },
				body: { reason }
			});
		} finally {
			onDone();
		}
	}}
/>
