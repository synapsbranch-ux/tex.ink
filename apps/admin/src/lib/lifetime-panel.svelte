<script lang="ts">
	import InfinityIcon from '@lucide/svelte/icons/infinity';
	import PlusIcon from '@lucide/svelte/icons/plus';
	import type { Schema } from '@texink/api-client';
	import {
		Alert,
		AlertDescription,
		Badge,
		Button,
		Card,
		CardContent,
		CardHeader,
		CardTitle,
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

	import { formatDate } from './format.ts';
	import LifetimeRevoke from './lifetime-revoke.svelte';
	import { message, session } from './session.svelte.ts';
	import Select from './ui/select.svelte';

	// A user's lifetime licences, with granting and revoking. Self-contained:
	// give it the user's id.

	type Row = Schema<'AdminLifetimeRow'>;
	type Tier = Schema<'LifetimeTier'>;

	let { userId, onChange }: { userId: string; onChange?: () => void } = $props();

	let data = $state<Schema<'AdminUserLifetime'> | null>(null);
	let error = $state<string | null>(null);
	let grantOpen = $state(false);
	let tier = $state<Tier>('solo');
	let target = $state('');
	let reason = $state('');
	let busy = $state(false);
	let grantError = $state<string | null>(null);
	let revoking = $state<Row | null>(null);
	let revokeOpen = $state(false);

	async function load() {
		try {
			const res = await session.api.GET('/api/v1/admin/users/{id}/lifetime', {
				params: { path: { id: userId } }
			});
			data = res.data ?? null;
			error = null;
		} catch (e) {
			error = message(e);
		}
	}

	$effect(() => {
		void userId;
		void load();
	});

	const personalTarget = $derived(data?.targets.find((t) => t.personal));
	const teamTargets = $derived(data?.targets.filter((t) => !t.personal) ?? []);

	// Solo goes to the personal account; Duo and Team to one of the user's teams.
	$effect(() => {
		if (tier === 'solo') target = personalTarget?.id ?? '';
		else if (!teamTargets.some((t) => t.id === target)) target = teamTargets[0]?.id ?? '';
	});

	async function grant(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		grantError = null;
		try {
			await session.api.POST('/api/v1/admin/workspaces/{id}/lifetime', {
				params: { path: { id: target } },
				body: { tier, user_id: userId, reason }
			});
			grantOpen = false;
			reason = '';
			await load();
			onChange?.();
		} catch (e) {
			grantError = message(e);
		} finally {
			busy = false;
		}
	}

	const money = (cents: number, currency = 'usd') =>
		(cents / 100).toLocaleString('en-US', { style: 'currency', currency: currency.toUpperCase() });
	const tierName: Record<Tier, string> = { solo: 'Solo', duo: 'Duo', team: 'Team' };
</script>

<Card data-testid="admin-lifetime">
	<CardHeader class="flex flex-row items-center justify-between gap-2 space-y-0">
		<CardTitle class="flex items-center gap-2 text-base">
			<InfinityIcon class="text-primary size-4" />Lifetime licences
		</CardTitle>
		<Button size="sm" variant="outline" onclick={() => (grantOpen = true)} disabled={!data}>
			<PlusIcon />Grant
		</Button>
	</CardHeader>
	<CardContent class="text-sm">
		{#if error}
			<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
		{:else if !data}
			<p class="text-muted-foreground">Loading…</p>
		{:else}
			<ul class="space-y-2">
				{#each data.licenses as l (l.id)}
					<li class="flex flex-wrap items-center gap-2" data-testid="admin-lifetime-row">
						<span class="font-medium">{tierName[l.tier]}</span>
						<Badge
							variant={l.status === 'active'
								? 'success'
								: l.status === 'upgraded'
									? 'outline'
									: 'warning'}
						>
							{l.status}
						</Badge>
						<span class="text-muted-foreground min-w-0 flex-1 truncate">
							{l.personal ? 'Personal' : l.workspace_name} ·
							{l.source === 'admin'
								? `granted: ${l.note ?? ''}`
								: `${money(l.amount_cents + l.credit_cents, l.currency)} paid`}
							· {formatDate(l.created_at)}{l.refunded_cents > 0
								? ` · ${money(l.refunded_cents, l.currency)} refunded`
								: ''}{l.end_reason ? ` · ${l.end_reason}` : ''}
						</span>
						{#if l.status === 'active'}
							<Button
								variant="ghost"
								size="sm"
								class="h-7"
								onclick={() => {
									revoking = l;
									revokeOpen = true;
								}}
							>
								Revoke
							</Button>
						{/if}
					</li>
				{:else}
					<li class="text-muted-foreground">None.</li>
				{/each}
			</ul>
		{/if}
	</CardContent>
</Card>

<Dialog bind:open={grantOpen}>
	<DialogContent>
		<form onsubmit={grant} class="grid gap-4">
			<DialogHeader>
				<DialogTitle>Grant a lifetime licence</DialogTitle>
				<DialogDescription>
					Free of charge, with no end date. Solo goes to the personal account; Duo and Team to a
					team the user runs. Seats stack up to 10.
				</DialogDescription>
			</DialogHeader>
			<div class="grid gap-1.5">
				<Label for="lt-tier">Tier</Label>
				<Select id="lt-tier" bind:value={tier}>
					<option value="solo">Solo, 1 seat</option>
					<option value="duo">Duo, 3 seats</option>
					<option value="team">Team, 10 seats</option>
				</Select>
			</div>
			{#if tier !== 'solo'}
				<div class="grid gap-1.5">
					<Label for="lt-target">Team</Label>
					{#if teamTargets.length > 0}
						<Select id="lt-target" bind:value={target}>
							{#each teamTargets as t (t.id)}
								<option value={t.id}>{t.name}</option>
							{/each}
						</Select>
					{:else}
						<p class="text-muted-foreground text-sm">
							This user runs no team. They need to create one first.
						</p>
					{/if}
				</div>
			{/if}
			<div class="grid gap-1.5">
				<Label for="lt-reason">Reason</Label>
				<Input
					id="lt-reason"
					bind:value={reason}
					placeholder="Launch partner, giveaway, support…"
					maxlength={300}
					required
				/>
			</div>
			{#if grantError}
				<Alert variant="destructive"><AlertDescription>{grantError}</AlertDescription></Alert>
			{/if}
			<DialogFooter>
				<Button variant="outline" type="button" onclick={() => (grantOpen = false)}>Cancel</Button>
				<Button type="submit" disabled={busy || !target || reason.trim() === ''}>
					{#if busy}<Spinner class="size-4" />{/if}Grant
				</Button>
			</DialogFooter>
		</form>
	</DialogContent>
</Dialog>

<LifetimeRevoke
	bind:open={revokeOpen}
	license={revoking}
	onDone={async () => {
		await load();
		onChange?.();
	}}
/>
