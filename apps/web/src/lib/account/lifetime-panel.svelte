<script lang="ts">
	import CheckIcon from '@lucide/svelte/icons/check';
	import InfinityIcon from '@lucide/svelte/icons/infinity';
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

	import { formatBytes, formatDate } from '#lib/format.ts';
	import { message, session } from '#lib/session.svelte.ts';
	import ConfirmDialog from '#lib/ui/confirm-dialog.svelte';
	import Select from '#lib/ui/select.svelte';

	// Lifetime deals: pay once, keep the plan for the life of TexInk. Shows
	// the caller's licences (refund, upgrade) and the offer.

	type Offer = Schema<'LifetimeOffer'>;
	type Tier = Schema<'LifetimeTierInfo'>;
	type License = Schema<'LifetimeLicenseView'>;
	type TierCode = Schema<'LifetimeTier'>;
	type Team = Schema<'TeamSummary'>;

	let { onchange }: { onchange: () => Promise<unknown> } = $props();

	let offer = $state<Offer | null>(null);
	let licenses = $state<License[]>([]);
	let teams = $state<Team[]>([]);
	let busy = $state<string | null>(null);
	let error = $state<string | null>(null);
	let activating = $state(page.url.searchParams.get('lifetime') === 'success');

	// The team picker for Duo and Team.
	let picking = $state<{ tier: Tier; upgrade?: License } | null>(null);
	let teamChoice = $state<string>('new');
	let teamName = $state('');
	let refunding = $state<License | null>(null);
	let refundOpen = $state(false);

	async function load() {
		const [o, m, t] = await Promise.all([
			session.api.GET('/api/v1/lifetime/offer'),
			session.api.GET('/api/v1/me/lifetime'),
			session.api.GET('/api/v1/teams')
		]);
		offer = o.data ?? null;
		licenses = m.data?.licenses ?? [];
		teams = (t.data ?? []).filter((x) => x.role === 'admin');
	}

	$effect(() => {
		load().catch((e) => (error = message(e)));
	});

	// Back from Checkout: Stripe's webhook turns the licence on within moments.
	$effect(() => {
		if (!activating) return;
		let tries = 0;
		// Done once a licence activated in the last few minutes shows up.
		const fresh = () =>
			licenses.some(
				(l) => l.status === 'active' && Date.now() - Date.parse(l.created_at) < 10 * 60_000
			);
		const timer = setInterval(async () => {
			tries += 1;
			await load();
			if (fresh() || tries >= 20) {
				clearInterval(timer);
				activating = false;
				await onchange();
			}
		}, 1500);
		return () => clearInterval(timer);
	});

	const active = $derived(licenses.filter((l) => l.status === 'active'));
	const hasPersonal = $derived(active.some((l) => l.personal));
	const money = (cents: number) =>
		cents % 100 === 0 ? `$${cents / 100}` : `$${(cents / 100).toFixed(2)}`;
	const tierOf = (code: TierCode) => offer?.tiers.find((t) => t.tier === code);

	function lines(t: Tier): string[] {
		return [
			t.seats === 1 ? 'For you alone' : `Up to ${t.seats} people in a team`,
			'Every Pro feature, and every future update',
			`${formatBytes(t.storage_bytes)} of storage`,
			`${t.ai_credits_monthly.toLocaleString('en-US')} AI credits a month${t.seats > 1 ? ' per person' : ''}`,
			'Unlimited AI with your own key',
			...(t.team_features ? ['Shared team workspace'] : []),
			...(t.priority_support ? ['Priority support'] : [])
		];
	}

	async function checkout(tier: TierCode, teamId?: string, upgradeFrom?: string) {
		error = null;
		busy = upgradeFrom ? `up-${upgradeFrom}-${tier}` : tier;
		try {
			const { data } = await session.api.POST('/api/v1/me/lifetime/checkout', {
				body: { tier, team_id: teamId ?? null, upgrade_from: upgradeFrom ?? null }
			});
			if (data?.url) window.location.assign(data.url);
			else busy = null;
		} catch (e) {
			error = message(e);
			busy = null;
		}
	}

	function choose(t: Tier, upgrade?: License) {
		// A team licence stays on its team when upgraded.
		if (upgrade && !upgrade.personal) {
			void checkout(t.tier, upgrade.workspace_id, upgrade.id);
			return;
		}
		if (!t.for_teams) {
			void checkout(t.tier, undefined, upgrade?.id);
			return;
		}
		teamChoice = teams[0]?.id ?? 'new';
		teamName = '';
		picking = { tier: t, upgrade };
	}

	async function confirmTeam() {
		if (!picking) return;
		const { tier, upgrade } = picking;
		error = null;
		let teamId = teamChoice;
		if (teamChoice === 'new') {
			busy = 'team';
			try {
				const { data } = await session.api.POST('/api/v1/teams', {
					body: { name: teamName.trim() }
				});
				if (!data) return;
				teamId = data.id;
			} catch (e) {
				error = message(e);
				busy = null;
				return;
			}
		}
		picking = null;
		await checkout(tier.tier, teamId, upgrade?.id);
	}

	async function refund(l: License) {
		const { data } = await session.api.POST('/api/v1/me/lifetime/{id}/refund', {
			params: { path: { id: l.id } }
		});
		licenses = data?.licenses ?? licenses;
		await onchange();
	}

	const statusLabel: Record<string, string> = {
		active: 'Active',
		upgraded: 'Upgraded',
		refunded: 'Refunded',
		revoked: 'Ended'
	};
</script>

{#if activating}
	<Alert data-testid="lifetime-activating">
		<Spinner class="size-4" />
		<AlertTitle>Thank you!</AlertTitle>
		<AlertDescription>
			Your lifetime licence is being switched on. This takes a few seconds.
		</AlertDescription>
	</Alert>
{/if}

{#if error}
	<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
{/if}

{#if licenses.length > 0}
	<Card data-testid="lifetime-licenses">
		<CardHeader>
			<CardTitle class="flex items-center gap-2">
				<InfinityIcon class="text-primary size-5" />
				Your lifetime licences
			</CardTitle>
			<CardDescription>Paid once, yours for the life of TexInk.</CardDescription>
		</CardHeader>
		<CardContent class="grid gap-3">
			{#each licenses as l (l.id)}
				<div class="grid gap-3 rounded-lg border p-4" data-testid="lifetime-license">
					<div class="flex flex-wrap items-start justify-between gap-2">
						<div class="grid gap-0.5">
							<p class="flex items-center gap-2 font-medium">
								Lifetime {l.tier_name}
								<Badge variant={l.status === 'active' ? 'default' : 'secondary'}>
									{statusLabel[l.status] ?? l.status}
								</Badge>
							</p>
							<p class="text-muted-foreground text-sm">
								{l.personal ? 'Your personal account' : `Team “${l.workspace_name}”`} ·
								{l.seats === 1 ? '1 person' : `${l.seats} people`} ·
								{l.source === 'admin'
									? 'Given by TexInk'
									: `${money(l.total_paid_cents)} paid on ${formatDate(l.created_at)}`}
							</p>
							{#if l.can_refund && l.refundable_until}
								<p class="text-muted-foreground text-xs">
									Full refund possible until {formatDate(l.refundable_until)}.
								</p>
							{/if}
						</div>
						{#if l.can_refund}
							<Button
								variant="outline"
								size="sm"
								onclick={() => {
									refunding = l;
									refundOpen = true;
								}}
							>
								Refund
							</Button>
						{/if}
					</div>
					{#if l.upgrades.length > 0 && offer?.available}
						<div class="flex flex-wrap gap-2">
							{#each l.upgrades as up (up)}
								{@const t = tierOf(up)}
								{#if t}
									<Button
										size="sm"
										variant="secondary"
										disabled={busy != null}
										onclick={() => choose(t, l)}
									>
										{#if busy === `up-${l.id}-${up}`}<Spinner class="size-4" />{/if}
										Upgrade to {t.name} for {money(Math.max(0, t.price_cents - l.total_paid_cents))}
									</Button>
								{/if}
							{/each}
						</div>
					{/if}
				</div>
			{/each}
		</CardContent>
	</Card>
{/if}

{#if offer && offer.cap > 0}
	<Card id="lifetime" class="scroll-mt-20" data-testid="lifetime-offer">
		<CardHeader>
			<div class="flex flex-wrap items-start justify-between gap-3">
				<div class="grid gap-1.5">
					<CardTitle class="flex items-center gap-2">
						Lifetime deal
						<Badge variant="secondary">Pay once</Badge>
					</CardTitle>
					<CardDescription>
						One payment, no subscription. Every update included, AI credits every month, and {offer.refund_days}
						days to change your mind.
					</CardDescription>
				</div>
				<p class="text-muted-foreground text-sm" data-testid="lifetime-remaining">
					{offer.remaining > 0
						? `${offer.remaining.toLocaleString('en-US')} of ${offer.cap.toLocaleString('en-US')} left`
						: 'Sold out'}
				</p>
			</div>
		</CardHeader>
		<CardContent class="grid gap-4 md:grid-cols-3">
			{#each offer.tiers as t (t.tier)}
				{@const owned = !t.for_teams && hasPersonal}
				<div
					class={cn(
						'flex flex-col rounded-lg border p-4',
						t.tier === 'duo' && 'border-primary ring-primary/20 ring-2'
					)}
					data-testid="lifetime-tier"
				>
					<p class="font-medium">{t.name}</p>
					<p class="mt-1 flex items-baseline gap-1">
						<span class="text-2xl font-semibold tracking-tight">{money(t.price_cents)}</span>
						<span class="text-muted-foreground text-sm">once</span>
					</p>
					<ul class="mt-3 grid gap-1.5 text-sm">
						{#each lines(t) as line (line)}
							<li class="flex gap-2">
								<CheckIcon class="text-primary mt-0.5 size-4 shrink-0" />{line}
							</li>
						{/each}
					</ul>
					<div class="mt-auto pt-4">
						<Button
							class="w-full"
							variant={t.tier === 'duo' ? 'default' : 'outline'}
							disabled={busy != null || !offer.available || owned}
							onclick={() => choose(t)}
						>
							{#if busy === t.tier}<Spinner class="size-4" />{/if}
							{owned ? 'You have it' : `Get ${t.name}`}
						</Button>
					</div>
				</div>
			{/each}
		</CardContent>
		<CardContent class="text-muted-foreground -mt-2 text-xs">
			Licences stack on a team, up to {offer.max_seats} people. Upgrade later by paying only the difference.
			See the
			<a class="text-primary hover:underline" href="https://tex.ink/terms#lifetime">
				lifetime licence terms
			</a>.
		</CardContent>
	</Card>
{/if}

<Dialog open={picking != null} onOpenChange={(o) => !o && (picking = null)}>
	<DialogContent>
		<DialogHeader>
			<DialogTitle>Which team is Lifetime {picking?.tier.name} for?</DialogTitle>
			<DialogDescription>
				{picking?.tier.name} covers up to {picking?.tier.seats} people in one team. You invite them from
				the team's page.
			</DialogDescription>
		</DialogHeader>
		<div class="grid gap-3">
			<div class="grid gap-1.5">
				<Label for="lifetime-team">Team</Label>
				<Select id="lifetime-team" bind:value={teamChoice}>
					{#each teams as t (t.id)}
						<option value={t.id}>{t.name}</option>
					{/each}
					<option value="new">A new team…</option>
				</Select>
			</div>
			{#if teamChoice === 'new'}
				<div class="grid gap-1.5">
					<Label for="lifetime-team-name">Team name</Label>
					<Input
						id="lifetime-team-name"
						bind:value={teamName}
						placeholder="My lab"
						maxlength={80}
					/>
				</div>
			{/if}
		</div>
		<DialogFooter>
			<Button variant="outline" onclick={() => (picking = null)}>Cancel</Button>
			<Button
				disabled={busy != null || (teamChoice === 'new' && teamName.trim() === '')}
				onclick={confirmTeam}
			>
				{#if busy === 'team'}<Spinner class="size-4" />{/if}
				Continue to payment
			</Button>
		</DialogFooter>
	</DialogContent>
</Dialog>

<ConfirmDialog
	bind:open={refundOpen}
	title="Refund this licence?"
	description={refunding
		? `You get ${money(refunding.amount_cents)} back on your card and the licence ends now. Your projects stay.`
		: ''}
	confirmLabel="Refund"
	destructive
	onConfirm={async () => {
		if (refunding) await refund(refunding);
	}}
/>
