<script lang="ts">
	import type { Schema } from '@texink/api-client';
	import { Badge, Card, CardContent, CardHeader, CardTitle } from '@texink/ui';

	import { HEALTH_LABEL, healthTone, LIFECYCLE, OUTCOME_LABEL, REASON_LABEL } from './crm.ts';
	import { formatDate, formatDateTime, formatRelative } from './format.ts';

	let { crm }: { crm: Schema<'CustomerCrm'> } = $props();

	function emailLabel(kind: string): string {
		if (kind.startsWith('campaign:')) return `Campaign: ${kind.slice(9)}`;
		return LIFECYCLE[kind]?.title ?? kind;
	}
</script>

<div class="grid gap-4 lg:grid-cols-2">
	<Card>
		<CardHeader class="pb-2">
			<CardTitle class="text-base">Account health</CardTitle>
		</CardHeader>
		<CardContent>
			{#if crm.health}
				<div class="flex items-baseline gap-3">
					<span class="text-3xl font-semibold tabular-nums">{crm.health.score}</span>
					<Badge variant={healthTone(crm.health.level)}>
						{HEALTH_LABEL[crm.health.level] ?? crm.health.level}
					</Badge>
					<span class="text-muted-foreground text-xs">
						computed {formatRelative(crm.health.computed_at)}
					</span>
				</div>
				{#if crm.health.factors.length}
					<ul class="mt-3 grid gap-1 text-sm">
						{#each crm.health.factors as f (f.factor)}
							<li class="flex justify-between gap-3">
								<span>{f.factor}</span>
								<span
									class="tabular-nums {f.points < 0 ? 'text-destructive' : 'text-muted-foreground'}"
								>
									{f.points > 0 ? `+${f.points}` : f.points}
								</span>
							</li>
						{/each}
					</ul>
				{:else}
					<p class="text-muted-foreground mt-2 text-sm">Nothing worrying.</p>
				{/if}
			{:else}
				<p class="text-muted-foreground text-sm">Not computed yet. It is refreshed every hour.</p>
			{/if}
		</CardContent>
	</Card>

	<Card>
		<CardHeader class="pb-2">
			<CardTitle class="text-base">Email choices</CardTitle>
		</CardHeader>
		<CardContent class="grid gap-1 text-sm">
			<p>
				Product news:
				<strong>{crm.email_preferences.product_news ? 'agreed' : 'not agreed'}</strong>
				{#if crm.email_preferences.product_news_at}
					<span class="text-muted-foreground">
						(changed {formatDate(crm.email_preferences.product_news_at)})
					</span>
				{/if}
			</p>
			<p>Tips: <strong>{crm.email_preferences.tips ? 'on' : 'off'}</strong></p>
			<h3 class="mt-3 font-medium">Emails sent</h3>
			<ul class="grid gap-1">
				{#each crm.emails as e (e.kind + e.sent_at)}
					<li class="flex justify-between gap-3">
						<span class="truncate">{emailLabel(e.kind)}</span>
						<span class="text-muted-foreground shrink-0 text-xs">{formatDateTime(e.sent_at)}</span>
					</li>
				{:else}
					<li class="text-muted-foreground">None yet.</li>
				{/each}
			</ul>
		</CardContent>
	</Card>

	<Card>
		<CardHeader class="pb-2">
			<CardTitle class="text-base">NPS answers</CardTitle>
		</CardHeader>
		<CardContent>
			<ul class="grid gap-2 text-sm">
				{#each crm.nps as r (r.id)}
					<li class="flex gap-3">
						<Badge
							variant={r.score >= 9 ? 'secondary' : r.score >= 7 ? 'outline' : 'destructive'}
							class="h-6 w-8 shrink-0 justify-center tabular-nums"
						>
							{r.score}
						</Badge>
						<div class="min-w-0">
							<p class={r.comment ? '' : 'text-muted-foreground italic'}>
								{r.comment ?? 'No comment'}
							</p>
							<p class="text-muted-foreground text-xs">{formatDate(r.created_at)}</p>
						</div>
					</li>
				{:else}
					<li class="text-muted-foreground">No answers.</li>
				{/each}
			</ul>
		</CardContent>
	</Card>

	<Card>
		<CardHeader class="pb-2">
			<CardTitle class="text-base">Cancellations</CardTitle>
		</CardHeader>
		<CardContent>
			<ul class="grid gap-2 text-sm">
				{#each crm.cancellations as c (c.id)}
					<li>
						<p>
							<strong>{REASON_LABEL[c.reason] ?? c.reason}</strong>
							· {OUTCOME_LABEL[c.outcome] ?? c.outcome}
						</p>
						{#if c.detail}<p class="text-muted-foreground">“{c.detail}”</p>{/if}
						<p class="text-muted-foreground text-xs">{formatDate(c.created_at)}</p>
					</li>
				{:else}
					<li class="text-muted-foreground">Never cancelled.</li>
				{/each}
			</ul>
		</CardContent>
	</Card>
</div>
