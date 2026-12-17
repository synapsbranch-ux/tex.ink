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
		Label,
		Spinner,
		Textarea
	} from '@texink/ui';

	import { formatDate } from '#lib/format.ts';
	import { message, session } from '#lib/session.svelte.ts';

	// Cancelling asks why first, then offers a pause or a discount when one
	// fits the reason. Keeping the plan is always one click away.

	let {
		open = $bindable(),
		periodEnd,
		onDone
	}: {
		open: boolean;
		periodEnd: string;
		onDone: (billing: Schema<'BillingInfo'>, choice: string) => void;
	} = $props();

	const REASONS: Record<string, string> = {
		too_expensive: 'It costs too much',
		missing_feature: 'A feature I need is missing',
		switched: 'I moved to another tool',
		not_using: 'I don’t use it enough',
		finished: 'My project is finished',
		technical: 'Too many problems or bugs',
		other: 'Something else'
	};

	let options = $state<Schema<'RetentionOptions'> | null>(null);
	let step = $state<'reason' | 'offer'>('reason');
	let reason = $state('');
	let detail = $state('');
	let busy = $state<string | null>(null);
	let error = $state<string | null>(null);

	$effect(() => {
		if (!open) return;
		step = 'reason';
		reason = '';
		detail = '';
		error = null;
		session.api
			.GET('/api/v1/me/billing/retention')
			.then(({ data }) => (options = data ?? null))
			.catch((e) => (error = message(e)));
	});

	/** The same rule as the server: which offer a reason gets. */
	const offer = $derived.by(() => {
		if (!options) return 'none';
		if (reason === 'too_expensive' && options.discount) return 'discount';
		if (['not_using', 'finished', 'technical'].includes(reason) && options.pause_months > 0)
			return 'pause';
		return 'none';
	});

	async function choose(choice: 'cancel' | 'pause' | 'discount' | 'keep') {
		busy = choice;
		error = null;
		try {
			const { data } = await session.api.POST('/api/v1/me/billing/cancel', {
				body: { reason, detail: detail.trim() || null, choice }
			});
			if (data) onDone(data, choice);
			open = false;
		} catch (e) {
			error = message(e);
		} finally {
			busy = null;
		}
	}
</script>

<Dialog bind:open>
	<DialogContent class="sm:max-w-lg" data-testid="cancel-dialog">
		{#if step === 'reason'}
			<DialogHeader>
				<DialogTitle>Before you go</DialogTitle>
				<DialogDescription>
					Why are you cancelling? Your answer goes straight to the people who build TexInk.
				</DialogDescription>
			</DialogHeader>
			<fieldset class="grid gap-1.5">
				<legend class="sr-only">Reason</legend>
				{#each options?.reasons ?? Object.keys(REASONS) as r (r)}
					<label
						class="hover:bg-muted/50 has-checked:border-primary has-checked:bg-primary/5 flex cursor-pointer items-center gap-2.5 rounded-md border px-3 py-2 text-sm"
					>
						<input type="radio" name="cancel-reason" value={r} bind:group={reason} />
						{REASONS[r] ?? r}
					</label>
				{/each}
			</fieldset>
			<div class="grid gap-1.5">
				<Label for="cancel-detail">Anything else we should know? (optional)</Label>
				<Textarea id="cancel-detail" rows={3} maxlength={2000} bind:value={detail} />
			</div>
			{#if error}<Alert variant="destructive">
					<AlertDescription>{error}</AlertDescription>
				</Alert>{/if}
			<DialogFooter>
				<Button variant="outline" onclick={() => (open = false)}>Keep my plan</Button>
				<Button
					variant="destructive"
					disabled={!reason || !options || busy != null}
					onclick={() => (offer === 'none' ? choose('cancel') : (step = 'offer'))}
				>
					{#if busy === 'cancel'}<Spinner class="size-4" />{/if}
					{offer === 'none' ? 'Cancel at the end of the period' : 'Continue'}
				</Button>
			</DialogFooter>
		{:else}
			<DialogHeader>
				<DialogTitle>
					{offer === 'pause' ? 'Take a break instead?' : 'Stay for less?'}
				</DialogTitle>
				<DialogDescription>
					{#if offer === 'pause'}
						Pause your plan for {options?.pause_months} months. You won’t be charged, your projects stay
						as they are, and billing starts again on its own.
					{:else}
						{options?.discount}
					{/if}
				</DialogDescription>
			</DialogHeader>
			{#if error}<Alert variant="destructive">
					<AlertDescription>{error}</AlertDescription>
				</Alert>{/if}
			<DialogFooter class="gap-2 sm:justify-between">
				<Button variant="ghost" disabled={busy != null} onclick={() => choose('cancel')}>
					{#if busy === 'cancel'}<Spinner class="size-4" />{/if}
					No thanks, cancel on {formatDate(periodEnd)}
				</Button>
				<Button disabled={busy != null} onclick={() => choose(offer as 'pause' | 'discount')}>
					{#if busy === offer}<Spinner class="size-4" />{/if}
					{offer === 'pause' ? `Pause for ${options?.pause_months} months` : 'Apply the discount'}
				</Button>
			</DialogFooter>
		{/if}
	</DialogContent>
</Dialog>
