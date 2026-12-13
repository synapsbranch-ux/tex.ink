<script lang="ts">
	import type { Schema } from '@texink/api-client';
	import { Badge, Button, Card, CardContent, CardHeader, CardTitle } from '@texink/ui';

	import { formatCredits, formatDate } from './format.ts';
	import { session } from './session.svelte.ts';
	import ConfirmDialog from './ui/confirm-dialog.svelte';

	interface Props {
		workspace: string;
		subscriptions: Schema<'SubscriptionRow'>[];
		grants: Schema<'GrantRow'>[];
		creditGrants: Schema<'CreditGrantRow'>[];
		onChange: () => void;
	}

	let { workspace, subscriptions, grants, creditGrants, onChange }: Props = $props();
	let revoking = $state<Schema<'GrantRow'> | null>(null);
	let confirmOpen = $state(false);

	function active(g: Schema<'GrantRow'>): boolean {
		return !g.revoked_at && (!g.ends_at || new Date(g.ends_at) > new Date());
	}
</script>

<Card>
	<CardHeader><CardTitle class="text-base">Billing and grants</CardTitle></CardHeader>
	<CardContent class="space-y-4 text-sm">
		<section>
			<h3 class="text-muted-foreground mb-1 text-xs font-medium">Subscriptions</h3>
			{#each subscriptions as s (s.id)}
				<div class="flex flex-wrap items-center gap-2">
					<span class="font-medium capitalize">{s.plan}</span>
					<Badge
						variant={s.status === 'active'
							? 'success'
							: s.status === 'past_due'
								? 'warning'
								: 'outline'}
					>
						{s.status.replace('_', ' ')}
					</Badge>
					<span class="text-muted-foreground">
						{s.period}, {s.seats}
						{s.seats === 1 ? 'seat' : 'seats'}, {s.cancel_at_period_end ? 'ends' : 'renews'}
						{formatDate(s.current_period_end)}
					</span>
				</div>
			{:else}
				<p class="text-muted-foreground">None.</p>
			{/each}
		</section>
		<section>
			<h3 class="text-muted-foreground mb-1 text-xs font-medium">Plan grants</h3>
			<ul class="space-y-1.5">
				{#each grants as g (g.id)}
					<li class="flex flex-wrap items-center gap-2">
						<span class="font-medium capitalize">{g.plan}</span>
						{#if active(g)}<Badge variant="success">Active</Badge>{:else}<Badge variant="outline">
								{g.revoked_at ? 'Revoked' : 'Ended'}
							</Badge>{/if}
						<span class="text-muted-foreground min-w-0 flex-1 truncate">
							{g.reason} · {g.granted_by_email ?? 'operator'} · {formatDate(g.starts_at)}{g.ends_at
								? ` to ${formatDate(g.ends_at)}`
								: ''}
						</span>
						{#if active(g)}
							<Button
								variant="ghost"
								size="sm"
								class="h-7"
								onclick={() => {
									revoking = g;
									confirmOpen = true;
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
		</section>
		<section>
			<h3 class="text-muted-foreground mb-1 text-xs font-medium">Bonus credits given</h3>
			<ul class="space-y-1">
				{#each creditGrants as c (c.id)}
					<li class="flex gap-2">
						<span class="w-16 shrink-0 font-medium tabular-nums">
							{c.credits > 0 ? '+' : ''}{formatCredits(c.credits * 1000)}
						</span>
						<span class="text-muted-foreground min-w-0 truncate">
							{c.reason} · {c.granted_by_email ?? 'operator'} · {formatDate(c.created_at)}
						</span>
					</li>
				{:else}
					<li class="text-muted-foreground">None.</li>
				{/each}
			</ul>
		</section>
	</CardContent>
</Card>

<ConfirmDialog
	bind:open={confirmOpen}
	title="Revoke this grant?"
	description="The {revoking?.plan} grant ends now. The workspace falls back to its next best plan."
	confirmLabel="Revoke"
	destructive
	onConfirm={async () => {
		if (!revoking) return;
		await session.api.DELETE('/api/v1/admin/workspaces/{id}/grants/{grant}', {
			params: { path: { id: workspace, grant: revoking.id } }
		});
		onChange();
	}}
/>
