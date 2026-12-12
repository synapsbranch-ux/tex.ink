<script lang="ts">
	import type { Schema } from '@texink/api-client';
	import {
		Alert,
		AlertDescription,
		Badge,
		Card,
		CardContent,
		CardDescription,
		CardHeader,
		CardTitle,
		Skeleton
	} from '@texink/ui';

	import { formatBytes, formatDate, formatLimit } from '#lib/format.ts';
	import { message, session } from '#lib/session.svelte.ts';

	let entitlements = $state<Schema<'Entitlements'> | null>(null);
	let usage = $state<Schema<'Usage'> | null>(null);
	let error = $state<string | null>(null);

	$effect(() => {
		Promise.all([session.api.GET('/api/v1/me/entitlements'), session.api.GET('/api/v1/me/usage')])
			.then(([e, u]) => {
				entitlements = e.data ?? null;
				usage = u.data ?? null;
			})
			.catch((e) => (error = message(e)));
	});

	function percent(used: number, limit: number | null | undefined): number | null {
		if (limit === null || limit === undefined || limit <= 0) return null;
		return Math.min(100, Math.round((used / limit) * 100));
	}

	const source = $derived.by(() => {
		const s = entitlements?.source;
		if (!s || s.kind === 'default') return 'Free plan, no subscription.';
		if (s.kind === 'subscription') {
			const end = formatDate(s.current_period_end);
			return s.cancel_at_period_end ? `Ends on ${end}.` : `Renews on ${end}.`;
		}
		return s.ends_at ? `Granted until ${formatDate(s.ends_at)}.` : 'Granted by TexInk.';
	});
</script>

<svelte:head><title>Plan and usage · TexInk</title></svelte:head>

{#if error}
	<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
{:else if !entitlements || !usage}
	<Skeleton class="h-80 w-full" />
{:else}
	<div class="grid gap-6">
		<Card>
			<CardHeader>
				<CardTitle class="flex items-center gap-2">
					{entitlements.plan_name}
					<Badge variant="secondary">Current plan</Badge>
				</CardTitle>
				<CardDescription>{source}</CardDescription>
			</CardHeader>
		</Card>
		<Card>
			<CardHeader>
				<CardTitle>Usage</CardTitle>
				<CardDescription>
					What your personal workspace uses against the plan's limits.
				</CardDescription>
			</CardHeader>
			<CardContent class="grid gap-5">
				{#each [{ label: 'Projects', used: usage.projects, limit: entitlements.max_projects, fmt: String }, { label: 'Storage', used: usage.storage_bytes, limit: entitlements.storage_bytes, fmt: formatBytes }, { label: 'Access tokens', used: usage.personal_access_tokens, limit: entitlements.personal_access_tokens, fmt: String }] as row (row.label)}
					{@const pct = percent(row.used, row.limit)}
					<div class="grid gap-1.5">
						<div class="flex justify-between text-sm">
							<span>{row.label}</span>
							<span class="text-muted-foreground">
								{row.fmt(row.used)} of {formatLimit(row.limit, row.fmt)}
							</span>
						</div>
						{#if pct !== null}
							<div
								class="bg-muted h-2 overflow-hidden rounded-full"
								role="progressbar"
								aria-label={row.label}
								aria-valuenow={pct}
								aria-valuemin={0}
								aria-valuemax={100}
							>
								<div
									class={pct >= 90 ? 'bg-destructive h-full' : 'bg-primary h-full'}
									style:width={`${pct}%`}
								></div>
							</div>
						{/if}
					</div>
				{/each}
			</CardContent>
		</Card>
		<Card>
			<CardHeader><CardTitle>What the plan includes</CardTitle></CardHeader>
			<CardContent>
				<dl class="grid grid-cols-1 gap-x-6 gap-y-2 text-sm sm:grid-cols-2">
					{#each [['Compile time limit', `${entitlements.compile_timeout_secs} s`], ['Compiles at once', String(entitlements.concurrent_compiles)], ['Collaborators per project', formatLimit(entitlements.collaborators_per_project)], ['History kept', entitlements.history_days === null || entitlements.history_days === undefined ? 'Unlimited' : `${entitlements.history_days} days`], ['AI credits each month', String(entitlements.ai_credits_monthly)], ['Images each month', String(entitlements.images_monthly)], ['MCP write access', entitlements.mcp_write ? 'Yes' : 'No'], ['GitHub sync', entitlements.github_sync ? 'Yes' : 'No'], ['Zotero', entitlements.zotero ? 'Yes' : 'No']] as [term, value] (term)}
						<div class="flex justify-between border-b py-1.5">
							<dt class="text-muted-foreground">{term}</dt>
							<dd>{value}</dd>
						</div>
					{/each}
				</dl>
			</CardContent>
		</Card>
	</div>
{/if}
