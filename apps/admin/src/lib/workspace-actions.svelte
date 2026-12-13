<script lang="ts">
	import CoinsIcon from '@lucide/svelte/icons/coins';
	import GiftIcon from '@lucide/svelte/icons/gift';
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
		Label
	} from '@texink/ui';

	import { message, session } from './session.svelte.ts';
	import Select from './ui/select.svelte';

	interface Props {
		/** The workspace receiving credits or a plan. */
		workspace: string;
		/** `alice@example.com` or the team's name, for the dialog titles. */
		name: string;
		onChange: () => void;
	}

	let { workspace, name, onChange }: Props = $props();

	let open = $state<'credits' | 'plan' | null>(null);
	let busy = $state(false);
	let error = $state<string | null>(null);
	let credits = $state('100');
	let reason = $state('');
	let plan = $state('pro');
	let seats = $state('1');
	let until = $state('');
	let plans = $state<Schema<'PlanRow'>[]>([]);

	async function show(which: 'credits' | 'plan') {
		error = null;
		reason = '';
		open = which;
		if (which === 'plan' && plans.length === 0) {
			const { data } = await session.api.GET('/api/v1/admin/plans');
			plans = (data ?? []).filter((p) => p.plan !== 'free');
		}
	}

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		error = null;
		try {
			if (open === 'credits') {
				await session.api.POST('/api/v1/admin/workspaces/{id}/credits', {
					params: { path: { id: workspace } },
					body: { credits: Number(credits), reason }
				});
			} else {
				await session.api.POST('/api/v1/admin/workspaces/{id}/grants', {
					params: { path: { id: workspace } },
					body: {
						plan,
						seats: Number(seats) || 1,
						reason,
						ends_at: until ? new Date(`${until}T23:59:59Z`).toISOString() : null
					}
				});
			}
			open = null;
			onChange();
		} catch (e) {
			error = message(e);
		} finally {
			busy = false;
		}
	}

	const chosen = $derived(plans.find((p) => p.plan === plan));
</script>

<Button variant="outline" size="sm" onclick={() => show('credits')}>
	<CoinsIcon />Grant credits
</Button>
<Button variant="outline" size="sm" onclick={() => show('plan')}><GiftIcon />Grant a plan</Button>

<Dialog open={open !== null} onOpenChange={(v) => !v && (open = null)}>
	<DialogContent>
		<form onsubmit={submit} class="grid gap-4">
			<DialogHeader>
				<DialogTitle>{open === 'credits' ? 'Grant AI credits' : 'Grant a plan'}</DialogTitle>
				<DialogDescription>
					{#if open === 'credits'}
						Bonus credits for {name}. They carry over between months and are spent after the monthly
						allowance. A negative number takes credits back. One credit is $0.01 of provider cost.
					{:else}
						{name} gets this plan until the end date, or until you revoke it. The best active plan applies,
						so a paid plan above it still wins.
					{/if}
				</DialogDescription>
			</DialogHeader>
			{#if open === 'credits'}
				<div class="grid gap-1.5">
					<Label for="grant-credits">Credits</Label>
					<Input id="grant-credits" type="number" step="1" required bind:value={credits} />
				</div>
			{:else}
				<div class="grid gap-3 sm:grid-cols-2">
					<div class="grid gap-1.5">
						<Label for="grant-plan">Plan</Label>
						<Select id="grant-plan" bind:value={plan}>
							{#each plans as p (p.plan)}
								<option value={p.plan}>{p.display_name}{p.custom ? ' (contract)' : ''}</option>
							{/each}
						</Select>
					</div>
					{#if chosen?.per_seat}
						<div class="grid gap-1.5">
							<Label for="grant-seats">Seats</Label>
							<Input id="grant-seats" type="number" min="1" bind:value={seats} />
						</div>
					{/if}
					<div class="grid gap-1.5">
						<Label for="grant-until">Ends on (optional)</Label>
						<Input id="grant-until" type="date" bind:value={until} />
					</div>
				</div>
			{/if}
			<div class="grid gap-1.5">
				<Label for="grant-reason">Reason</Label>
				<Input
					id="grant-reason"
					required
					maxlength={300}
					placeholder={open === 'credits' ? 'Support ticket 4821' : 'University partnership'}
					bind:value={reason}
				/>
			</div>
			{#if error}<Alert variant="destructive">
					<AlertDescription>{error}</AlertDescription>
				</Alert>{/if}
			<DialogFooter>
				<Button type="button" variant="outline" onclick={() => (open = null)}>Cancel</Button>
				<Button type="submit" disabled={busy}>
					{open === 'credits' ? 'Grant credits' : 'Grant plan'}
				</Button>
			</DialogFooter>
		</form>
	</DialogContent>
</Dialog>
