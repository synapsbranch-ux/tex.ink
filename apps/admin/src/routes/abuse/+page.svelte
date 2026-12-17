<script lang="ts">
	import XIcon from '@lucide/svelte/icons/x';
	import { resolve } from '$app/paths';
	import type { Schema } from '@texink/api-client';
	import { Alert, AlertDescription, Badge, Button, Input, Label, Switch } from '@texink/ui';

	import { formatDuration, formatNumber, formatRelative, formatUsd } from '#lib/format.ts';
	import { formatMoney } from '#lib/money.ts';
	import { FRAUD_LABEL } from '#lib/ops.ts';
	import PageHeader from '#lib/page-header.svelte';
	import { message, session } from '#lib/session.svelte.ts';
	import StatTile from '#lib/stat-tile.svelte';
	import Table from '#lib/table.svelte';

	type Heavy = Schema<'HeavyUser'>;

	let data = $state<Schema<'AbuseReport'> | null>(null);
	let error = $state<string | null>(null);
	let domain = $state('');
	let reason = $state('');

	async function load() {
		const { data: d } = await session.api.GET('/api/v1/admin/abuse');
		data = d ?? null;
	}

	$effect(() => {
		load().catch((e) => (error = message(e)));
	});

	async function block(name: string, why: string) {
		error = null;
		try {
			await session.api.POST('/api/v1/admin/abuse/blocked-domains', {
				body: { domain: name, reason: why }
			});
			await load();
		} catch (e) {
			error = message(e);
		}
	}

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		await block(domain, reason);
		if (!error) {
			domain = '';
			reason = '';
		}
	}

	async function unblock(name: string) {
		try {
			await session.api.DELETE('/api/v1/admin/abuse/blocked-domains/{domain}', {
				params: { path: { domain: name } }
			});
			await load();
		} catch (e) {
			error = message(e);
		}
	}

	async function setDisposable(on: boolean) {
		try {
			await session.api.PUT('/api/v1/admin/settings/signups', { body: { block_disposable: on } });
			await load();
		} catch (e) {
			error = message(e);
		}
	}

	const actionable = $derived(data?.fraud_warnings.filter((f) => f.actionable).length ?? 0);
</script>

{#snippet heavy(title: string, rows: Heavy[], count: string, amount: (h: Heavy) => string)}
	<section class="bg-card rounded-lg border" aria-label={title}>
		<h2 class="border-b px-4 py-2.5 text-sm font-medium">{title}</h2>
		<ul class="px-4 py-1">
			{#each rows as h (h.user_id)}
				<li class="flex items-center justify-between gap-3 border-b py-2 text-sm last:border-0">
					<a
						href={resolve('/users/[id]', { id: h.user_id })}
						class="min-w-0 truncate hover:underline"
					>
						{h.email}
					</a>
					<span class="text-muted-foreground flex shrink-0 items-center gap-2 text-xs tabular-nums">
						{formatNumber(h.count)}
						{count}{amount(h) ? ` · ${amount(h)}` : ''}
						{#if h.banned}<Badge variant="destructive">Banned</Badge>{/if}
					</span>
				</li>
			{:else}
				<li class="text-muted-foreground py-2 text-sm">Nobody stands out.</li>
			{/each}
		</ul>
	</section>
{/snippet}

<PageHeader
	title="Abuse and fraud"
	description="Throwaway sign-ups, bursts from one domain, accounts using far more than others, and Stripe's early fraud warnings."
/>

{#if error}<Alert variant="destructive" class="mb-3">
		<AlertDescription>{error}</AlertDescription>
	</Alert>{/if}

{#if data}
	<div class="mb-4 grid grid-cols-2 gap-3 md:grid-cols-4">
		<StatTile
			label="Suspect sign-ups"
			value={formatNumber(data.suspect_signups.length)}
			hint="last 30 days"
		/>
		<StatTile
			label="Domains with a burst"
			value={formatNumber(data.signup_bursts.length)}
			hint="5+ sign-ups in 24 hours"
			tone={data.signup_bursts.some((b) => !b.blocked) ? 'warning' : 'default'}
		/>
		<StatTile
			label="Fraud warnings to review"
			value={formatNumber(actionable)}
			hint="from Stripe Radar"
			tone={actionable > 0 ? 'warning' : 'default'}
		/>
		<StatTile
			label="Blocked domains"
			value={formatNumber(data.blocked_domains.length)}
			hint={data.block_disposable ? 'and throwaway providers' : 'throwaway providers allowed'}
		/>
	</div>

	<div class="mb-6 grid items-start gap-4 lg:grid-cols-[1fr_22rem]">
		<div class="grid gap-4">
			<h2 class="text-sm font-medium">Stripe early fraud warnings</h2>
			<Table label="Early fraud warnings">
				<thead>
					<tr>
						<th>Customer</th>
						<th>Kind</th>
						<th class="text-right">Charge</th>
						<th>To do</th>
						<th>When</th>
					</tr>
				</thead>
				<tbody>
					{#each data.fraud_warnings as f (f.id)}
						<tr>
							<td class="max-w-56 truncate">
								{#if f.user_id}<a
										href={resolve('/users/[id]', { id: f.user_id })}
										class="hover:underline"
									>
										{f.email}
									</a>{:else}<span class="text-muted-foreground">Unknown</span>{/if}
							</td>
							<td>{FRAUD_LABEL[f.fraud_type] ?? f.fraud_type}</td>
							<td class="text-right tabular-nums">
								{f.amount != null ? formatMoney(f.amount, f.currency ?? 'usd') : '–'}
							</td>
							<td>
								{#if f.actionable}<Badge variant="destructive">Refund before a dispute</Badge>
								{:else}<Badge variant="outline">Handled</Badge>{/if}
							</td>
							<td class="text-muted-foreground">{formatRelative(f.created_at)}</td>
						</tr>
					{:else}
						<tr><td colspan="5" class="text-muted-foreground">No warning from Stripe.</td></tr>
					{/each}
				</tbody>
			</Table>

			<h2 class="text-sm font-medium">Suspect sign-ups, last 30 days</h2>
			<Table label="Suspect sign-ups">
				<thead>
					<tr><th>Account</th><th>Why</th><th>State</th><th>Signed up</th></tr>
				</thead>
				<tbody>
					{#each data.suspect_signups as s (s.user_id)}
						<tr>
							<td class="max-w-64 truncate">
								<a href={resolve('/users/[id]', { id: s.user_id })} class="hover:underline">
									{s.email}
								</a>
							</td>
							<td>{s.reason === 'blocked' ? 'Blocked domain' : 'Throwaway address'}</td>
							<td>
								{#if s.banned}<Badge variant="destructive">Refused</Badge>
								{:else}<Badge variant="outline">Active</Badge>{/if}
							</td>
							<td class="text-muted-foreground">{formatRelative(s.created_at)}</td>
						</tr>
					{:else}
						<tr><td colspan="4" class="text-muted-foreground">No suspect sign-up.</td></tr>
					{/each}
				</tbody>
			</Table>

			<h2 class="text-sm font-medium">Many sign-ups from one domain, last 24 hours</h2>
			<Table label="Sign-up bursts">
				<thead>
					<tr><th>Domain</th><th class="text-right">Sign-ups</th><th></th></tr>
				</thead>
				<tbody>
					{#each data.signup_bursts as b (b.domain)}
						<tr>
							<td class="font-mono text-xs">{b.domain}</td>
							<td class="text-right tabular-nums">{formatNumber(b.signups)}</td>
							<td class="text-right">
								{#if b.blocked}<Badge variant="outline">Blocked</Badge>
								{:else}<Button
										size="sm"
										variant="secondary"
										onclick={() => block(b.domain, 'Sign-up burst')}
									>
										Block domain
									</Button>{/if}
							</td>
						</tr>
					{:else}
						<tr><td colspan="3" class="text-muted-foreground">No burst.</td></tr>
					{/each}
				</tbody>
			</Table>
		</div>

		<div class="grid gap-4">
			<section class="bg-card grid gap-3 rounded-lg border p-4" aria-labelledby="signup-rules">
				<h2 id="signup-rules" class="text-sm font-medium">Sign-up rules</h2>
				<div class="flex items-center gap-2">
					<Switch
						id="block-disposable"
						checked={data.block_disposable}
						onCheckedChange={setDisposable}
					/>
					<Label for="block-disposable">Refuse throwaway email providers</Label>
				</div>
				<form class="grid gap-2" onsubmit={submit}>
					<Label for="block-domain">Block a domain</Label>
					<Input id="block-domain" required placeholder="spam.example" bind:value={domain} />
					<Input placeholder="Why (optional)" aria-label="Why" bind:value={reason} />
					<Button type="submit" variant="secondary">Block</Button>
				</form>
				<ul class="grid gap-1">
					{#each data.blocked_domains as d (d.domain)}
						<li class="flex items-center justify-between gap-2 text-sm">
							<span class="min-w-0">
								<span class="font-mono text-xs">{d.domain}</span>
								{#if d.reason}<span class="text-muted-foreground text-xs"> · {d.reason}</span>{/if}
							</span>
							<Button
								variant="ghost"
								size="icon"
								class="size-7"
								aria-label="Unblock {d.domain}"
								onclick={() => unblock(d.domain)}
							>
								<XIcon class="size-3.5" />
							</Button>
						</li>
					{/each}
				</ul>
				<p class="text-muted-foreground text-xs">
					New accounts from a blocked domain are refused at sign-in. Existing accounts keep working:
					ban them from their page if needed.
				</p>
			</section>
			{@render heavy('Most compile time, 24 hours', data.heavy_compilers, 'compiles', (h) =>
				formatDuration(h.amount * 1000)
			)}
			{@render heavy('Most AI spend, 24 hours', data.heavy_ai, 'calls', (h) => formatUsd(h.amount))}
			{@render heavy('Many projects created, 24 hours', data.project_bursts, 'projects', () => '')}
		</div>
	</div>
{/if}
