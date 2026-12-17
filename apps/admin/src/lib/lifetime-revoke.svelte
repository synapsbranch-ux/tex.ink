<script lang="ts">
	import type { Schema } from '@texink/api-client';
	import {
		Alert,
		AlertDescription,
		Button,
		Dialog,
		DialogContent,
		DialogDescription,
		DialogFooter,
		DialogHeader,
		DialogTitle,
		Input,
		Label,
		Spinner
	} from '@texink/ui';

	import { message, session } from './session.svelte.ts';

	// Ends a lifetime licence, with an optional refund (all, prorated, or a
	// sum in dollars).

	type Row = Schema<'AdminLifetimeRow'>;

	let {
		open = $bindable(),
		license,
		onDone
	}: { open: boolean; license: Row | null; onDone: () => void | Promise<void> } = $props();

	let reason = $state('');
	let refund = $state('0');
	let busy = $state(false);
	let error = $state<string | null>(null);

	const paid = $derived(license ? license.amount_cents - license.refunded_cents : 0);
	const days = $derived(
		license ? Math.max(0, (Date.now() - new Date(license.created_at).getTime()) / 86_400_000) : 0
	);
	// Lifetime counted as five years for a prorated refund.
	const prorated = $derived(Math.max(0, Math.round(paid * (1 - days / (5 * 365)))));

	$effect(() => {
		if (open) {
			reason = '';
			refund = '0';
			error = null;
		}
	});

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		if (!license) return;
		busy = true;
		error = null;
		try {
			const cents = Math.round(Number(refund || '0') * 100);
			await session.api.POST('/api/v1/admin/lifetime/{id}/revoke', {
				params: { path: { id: license.id } },
				body: { reason, refund_cents: cents > 0 ? cents : null }
			});
			open = false;
			await onDone();
		} catch (e) {
			error = message(e);
		} finally {
			busy = false;
		}
	}

	const dollars = (cents: number) => (cents / 100).toFixed(2);
</script>

<Dialog bind:open>
	<DialogContent>
		<form onsubmit={submit} class="grid gap-4">
			<DialogHeader>
				<DialogTitle>Revoke this licence?</DialogTitle>
				<DialogDescription>
					The licence ends now and the workspace falls back to its next best plan. Projects stay.
				</DialogDescription>
			</DialogHeader>
			<div class="grid gap-1.5">
				<Label for="lr-reason">Reason</Label>
				<Input
					id="lr-reason"
					bind:value={reason}
					placeholder="Fraud, abuse, support request…"
					maxlength={300}
					required
				/>
			</div>
			{#if paid > 0}
				<div class="grid gap-1.5">
					<Label for="lr-refund">Refund on Stripe (USD)</Label>
					<Input
						id="lr-refund"
						type="number"
						min="0"
						max={dollars(paid)}
						step="0.01"
						bind:value={refund}
					/>
					<div class="flex flex-wrap gap-2 text-xs">
						<Button type="button" size="sm" variant="secondary" onclick={() => (refund = '0')}>
							None
						</Button>
						<Button
							type="button"
							size="sm"
							variant="secondary"
							onclick={() => (refund = dollars(prorated))}
						>
							Prorated ({dollars(prorated)})
						</Button>
						<Button
							type="button"
							size="sm"
							variant="secondary"
							onclick={() => (refund = dollars(paid))}
						>
							All ({dollars(paid)})
						</Button>
					</div>
				</div>
			{/if}
			{#if error}
				<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
			{/if}
			<DialogFooter>
				<Button variant="outline" type="button" onclick={() => (open = false)}>Cancel</Button>
				<Button type="submit" variant="destructive" disabled={busy || reason.trim() === ''}>
					{#if busy}<Spinner class="size-4" />{/if}Revoke
				</Button>
			</DialogFooter>
		</form>
	</DialogContent>
</Dialog>
