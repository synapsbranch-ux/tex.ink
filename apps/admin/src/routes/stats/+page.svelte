<script lang="ts">
	import type { Schema } from '@texink/api-client';
	import { Alert, AlertDescription, Tabs, TabsList, TabsTrigger } from '@texink/ui';

	import ColumnChart from '#lib/column-chart.svelte';
	import { formatBytes, formatDuration, formatUsd } from '#lib/format.ts';
	import PageHeader from '#lib/page-header.svelte';
	import { message, session } from '#lib/session.svelte.ts';

	let range = $state('30');
	let days = $state<Schema<'DayStat'>[]>([]);
	let error = $state<string | null>(null);

	$effect(() => {
		const n = Number(range);
		session.api
			.GET('/api/v1/admin/stats', { params: { query: { days: n } } })
			.then(({ data }) => {
				days = data ?? [];
				error = null;
			})
			.catch((e) => (error = message(e)));
	});

	const series = <K extends keyof Schema<'DayStat'>>(key: K) =>
		days.map((d) => ({ day: d.day, value: (d[key] as number | null | undefined) ?? null }));
</script>

<PageHeader title="Statistics" description="The overview figures over time, per UTC day.">
	{#snippet actions()}
		<Tabs bind:value={range}>
			<TabsList aria-label="Time range">
				<TabsTrigger value="7">7 days</TabsTrigger>
				<TabsTrigger value="30">30 days</TabsTrigger>
				<TabsTrigger value="90">90 days</TabsTrigger>
				<TabsTrigger value="365">1 year</TabsTrigger>
			</TabsList>
		</Tabs>
	{/snippet}
</PageHeader>

{#if error}
	<Alert variant="destructive" class="mb-4"><AlertDescription>{error}</AlertDescription></Alert>
{/if}

<div class="grid gap-3 lg:grid-cols-2">
	<ColumnChart title="Sign-ups" unit="Sign-ups" points={series('signups')} />
	<ColumnChart title="Active users" unit="Active users" points={series('active_users')} />
	<ColumnChart title="Projects created" unit="Projects" points={series('projects_created')} />
	<ColumnChart title="Compiles" unit="Compiles" points={series('compiles')} />
	<ColumnChart title="Failed compiles" unit="Failed compiles" points={series('compile_failures')} />
	<ColumnChart
		title="Average queue wait"
		unit="Average wait"
		format={formatDuration}
		line
		points={series('queue_wait_avg_ms')}
	/>
	<ColumnChart title="AI calls" unit="AI calls" points={series('ai_calls')} />
	<ColumnChart
		title="AI spend"
		unit="Provider cost"
		format={formatUsd}
		points={series('ai_cost_micro_usd')}
	/>
	<ColumnChart
		title="Stored files"
		unit="Storage"
		format={formatBytes}
		line
		points={series('storage_bytes')}
	/>
	<ColumnChart title="Total users" unit="Users" line points={series('total_users')} />
</div>
<p class="text-muted-foreground mt-3 text-xs">
	Storage and total users come from a snapshot taken every hour; days before the first snapshot are
	empty.
</p>
