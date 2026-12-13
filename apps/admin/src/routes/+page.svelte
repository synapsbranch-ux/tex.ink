<script lang="ts">
	import { resolve } from '$app/paths';
	import type { Schema } from '@texink/api-client';
	import { Alert, AlertDescription, Skeleton } from '@texink/ui';

	import ColumnChart from '#lib/column-chart.svelte';
	import {
		formatBytes,
		formatCompact,
		formatDuration,
		formatNumber,
		formatUsd
	} from '#lib/format.ts';
	import PageHeader from '#lib/page-header.svelte';
	import { message, session } from '#lib/session.svelte.ts';
	import StatTile from '#lib/stat-tile.svelte';

	let overview = $state<Schema<'Overview'> | null>(null);
	let days = $state<Schema<'DayStat'>[]>([]);
	let error = $state<string | null>(null);

	async function load() {
		try {
			const [o, s] = await Promise.all([
				session.api.GET('/api/v1/admin/overview'),
				session.api.GET('/api/v1/admin/stats', { params: { query: { days: 14 } } })
			]);
			overview = o.data ?? null;
			days = s.data ?? [];
			error = null;
		} catch (e) {
			error = message(e);
		}
	}

	$effect(() => {
		void load();
		const timer = setInterval(load, 30_000);
		return () => clearInterval(timer);
	});

	const queueBacking = $derived((overview?.queue_wait_p95_ms ?? 0) > 10_000);
</script>

<PageHeader title="Overview" description="The platform right now. Refreshes every 30 seconds." />

{#if error}
	<Alert variant="destructive" class="mb-4"><AlertDescription>{error}</AlertDescription></Alert>
{/if}

{#if !overview}
	<div class="grid grid-cols-2 gap-3 md:grid-cols-4">
		{#each Array(8) as _, i (i)}<Skeleton class="h-[86px]" />{/each}
	</div>
{:else}
	<div class="grid grid-cols-2 gap-3 md:grid-cols-4">
		<StatTile
			label="Users"
			value={formatCompact(overview.users)}
			hint="{formatNumber(overview.signups_7d)} new this week · {formatNumber(
				overview.signups_30d
			)} in 30 days"
		/>
		<StatTile
			label="Active users"
			value={formatCompact(overview.active_today)}
			hint="today · {formatNumber(overview.active_30d)} in 30 days"
		/>
		<StatTile
			label="Projects"
			value={formatCompact(overview.projects)}
			hint="{formatNumber(overview.open_projects)} open now"
		/>
		<StatTile
			label="Compiles, 24 h"
			value={formatCompact(overview.compiles_24h)}
			hint="{formatNumber(overview.compile_failures_24h)} failed"
		/>
		<StatTile
			label="Queue wait, last hour"
			value={formatDuration(overview.queue_wait_p50_ms)}
			hint="median · p95 {formatDuration(
				overview.queue_wait_p95_ms
			)} · {overview.compiles_queued} queued"
			tone={queueBacking ? 'warning' : 'default'}
		/>
		<StatTile
			label="Compile workers"
			value={formatNumber(overview.workers)}
			hint="{formatNumber(overview.worker_slots)} slots · {overview.compiles_running} running"
			tone={overview.workers === 0 ? 'warning' : 'default'}
		/>
		<StatTile
			label="Storage"
			value={formatBytes(overview.storage_bytes)}
			hint="project files and documents"
		/>
		<StatTile
			label="AI spend this month"
			value={formatUsd(overview.ai_cost_month_micro_usd)}
			hint="{formatNumber(overview.ai_calls_month)} calls · provider cost"
		/>
	</div>

	{#if overview.banned > 0}
		<p class="text-muted-foreground mt-3 text-sm">
			<a class="underline" href="{resolve('/users')}?banned=true">
				{formatNumber(overview.banned)} banned {overview.banned === 1 ? 'account' : 'accounts'}
			</a>
		</p>
	{/if}

	<div class="mt-6 grid gap-3 lg:grid-cols-2">
		<ColumnChart
			title="Sign-ups per day"
			unit="Sign-ups"
			points={days.map((d) => ({ day: d.day, value: d.signups }))}
		/>
		<ColumnChart
			title="Active users per day"
			unit="Active users"
			points={days.map((d) => ({ day: d.day, value: d.active_users }))}
		/>
		<ColumnChart
			title="Compiles per day"
			unit="Compiles"
			points={days.map((d) => ({ day: d.day, value: d.compiles }))}
		/>
		<ColumnChart
			title="AI spend per day"
			unit="Provider cost"
			format={formatUsd}
			points={days.map((d) => ({ day: d.day, value: d.ai_cost_micro_usd }))}
		/>
	</div>
	<p class="text-muted-foreground mt-3 text-sm">
		Longer ranges and more figures are on <a class="underline" href={resolve('/stats')}>
			Statistics
		</a>.
	</p>
{/if}
