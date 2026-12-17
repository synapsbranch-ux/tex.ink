<script lang="ts">
	import type { Schema } from '@texink/api-client';
	import { Badge, Card, CardContent, CardDescription, CardHeader, CardTitle } from '@texink/ui';

	import { formatBytes, formatCredits, formatDate, formatLimit, formatNumber } from './format.ts';

	interface Props {
		entitlements: Schema<'Entitlements'>;
		usage: Schema<'WorkspaceUsage'>;
		credits: Schema<'CreditBalance'>;
		/** Tokens only count for personal workspaces. */
		showTokens?: boolean;
	}

	let { entitlements: e, usage, credits, showTokens = true }: Props = $props();

	/** How the plan was resolved, in a sentence. */
	const source = $derived.by(() => {
		const s = e.source;
		if (s.kind === 'subscription') {
			let text = `Paid subscription (${s.status}), renews ${formatDate(s.current_period_end)}`;
			if (s.cancel_at_period_end)
				text = `Paid subscription, ends ${formatDate(s.current_period_end)}`;
			if (s.grace_until) text += `; payment failed, grace until ${formatDate(s.grace_until)}`;
			return text;
		}
		if (s.kind === 'grant')
			return `Granted by an admin: ${s.reason}${s.ends_at ? `, until ${formatDate(s.ends_at)}` : ''}`;
		if (s.kind === 'lifetime')
			return `Lifetime licence (${s.tier}${s.licenses > 1 ? `, ${s.licenses} stacked` : ''}), ${e.seats} ${e.seats === 1 ? 'seat' : 'seats'}`;
		return 'No subscription or grant: the free plan';
	});

	function pct(used: number, limit: number | null | undefined): number | null {
		if (limit === null || limit === undefined || limit <= 0) return null;
		return Math.min(100, (used / limit) * 100);
	}

	const meters = $derived([
		{
			label: 'Storage',
			used: formatBytes(usage.storage_bytes),
			limit: formatBytes(e.storage_bytes),
			pct: pct(usage.storage_bytes, e.storage_bytes)
		},
		{
			label: 'AI credits this month',
			used: formatCredits(credits.used_millicredits),
			limit: formatCredits(credits.monthly_millicredits),
			pct: pct(credits.used_millicredits, credits.monthly_millicredits)
		},
		...(showTokens
			? [
					{
						label: 'Access tokens',
						used: formatNumber(usage.personal_access_tokens),
						limit: formatNumber(e.personal_access_tokens),
						pct: pct(usage.personal_access_tokens, e.personal_access_tokens)
					}
				]
			: [])
	]);
</script>

<Card>
	<CardHeader>
		<CardTitle class="flex items-center gap-2">
			{e.plan_name}
			{#if e.seats > 1}<Badge variant="secondary">{e.seats} seats</Badge>{/if}
		</CardTitle>
		<CardDescription>{source}</CardDescription>
	</CardHeader>
	<CardContent class="space-y-4">
		<div class="space-y-3">
			{#each meters as m (m.label)}
				<div>
					<div class="flex justify-between text-sm">
						<span>{m.label}</span>
						<span class="text-muted-foreground tabular-nums">{m.used} of {m.limit}</span>
					</div>
					{#if m.pct !== null}
						<div
							class="bg-muted mt-1 h-1.5 overflow-hidden rounded-full"
							role="meter"
							aria-label={m.label}
							aria-valuenow={Math.round(m.pct)}
							aria-valuemin={0}
							aria-valuemax={100}
						>
							<div
								class={m.pct >= 90 ? 'bg-destructive h-full' : 'bg-primary h-full'}
								style="width: {m.pct}%"
							></div>
						</div>
					{/if}
				</div>
			{/each}
			<div class="text-muted-foreground text-sm">
				Bonus credits left: <span class="text-foreground tabular-nums">
					{formatCredits(credits.bonus_millicredits)}
				</span>
			</div>
		</div>
		<dl class="grid grid-cols-2 gap-x-4 gap-y-1.5 text-sm sm:grid-cols-3">
			<div>
				<dt class="text-muted-foreground text-xs">Compile limit</dt>
				<dd>{e.compile_timeout_secs} s · {e.concurrent_compiles} at once</dd>
			</div>
			<div>
				<dt class="text-muted-foreground text-xs">Collaborators</dt>
				<dd>{formatLimit(e.collaborators_per_project)} per project</dd>
			</div>
			<div>
				<dt class="text-muted-foreground text-xs">History</dt>
				<dd>{e.history_days === null ? 'Full' : `${e.history_days} days`}</dd>
			</div>
			<div>
				<dt class="text-muted-foreground text-xs">Images</dt>
				<dd>{formatNumber(e.images_monthly)} a month</dd>
			</div>
			<div>
				<dt class="text-muted-foreground text-xs">Projects</dt>
				<dd>{formatNumber(usage.projects)} of {formatLimit(e.max_projects)}</dd>
			</div>
			<div>
				<dt class="text-muted-foreground text-xs">Features</dt>
				<dd class="flex flex-wrap gap-1">
					{#each [['GitHub', e.github_sync], ['MCP write', e.mcp_write], ['Zotero', e.zotero], ['Teams', e.team_features]] as [name, on] (name)}
						<Badge
							variant={on ? 'secondary' : 'outline'}
							class={on ? '' : 'text-muted-foreground line-through'}
						>
							{name}
						</Badge>
					{/each}
				</dd>
			</div>
		</dl>
	</CardContent>
</Card>
