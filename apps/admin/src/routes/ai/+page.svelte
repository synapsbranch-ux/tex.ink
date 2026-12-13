<script lang="ts">
	import { resolve } from '$app/paths';
	import type { Schema } from '@texink/api-client';
	import { Alert, AlertDescription, Tabs, TabsList, TabsTrigger } from '@texink/ui';

	import BarList from '#lib/bar-list.svelte';
	import ColumnChart from '#lib/column-chart.svelte';
	import { formatCompact, formatNumber, formatUsd } from '#lib/format.ts';
	import PageHeader from '#lib/page-header.svelte';
	import { message, session } from '#lib/session.svelte.ts';
	import StatTile from '#lib/stat-tile.svelte';
	import Table from '#lib/table.svelte';

	let range = $state('30');
	let report = $state<Schema<'AiReport'> | null>(null);
	let error = $state<string | null>(null);

	$effect(() => {
		session.api
			.GET('/api/v1/admin/ai', { params: { query: { days: Number(range) } } })
			.then(({ data }) => {
				report = data ?? null;
				error = null;
			})
			.catch((e) => (error = message(e)));
	});

	const totals = $derived.by(() => {
		const rows = report?.by_day ?? [];
		return {
			calls: rows.reduce((a, r) => a + r.calls, 0),
			cost: rows.reduce((a, r) => a + r.cost_micro_usd, 0),
			tokens: rows.reduce((a, r) => a + r.prompt_tokens + r.completion_tokens, 0)
		};
	});
	const rows = (list: Schema<'AiUsageRow'>[]) =>
		list.map((r) => ({
			key: r.key,
			label: r.label,
			value: r.cost_micro_usd,
			detail: `${formatCompact(r.calls)} calls`
		}));
</script>

<PageHeader
	title="AI usage"
	description="Provider cost of every model call, as billed by OpenRouter. Calls made with a person's own key cost the platform nothing and are not counted."
>
	{#snippet actions()}
		<Tabs bind:value={range}>
			<TabsList aria-label="Time range">
				<TabsTrigger value="7">7 days</TabsTrigger>
				<TabsTrigger value="30">30 days</TabsTrigger>
				<TabsTrigger value="90">90 days</TabsTrigger>
			</TabsList>
		</Tabs>
	{/snippet}
</PageHeader>

{#if error}
	<Alert variant="destructive" class="mb-4"><AlertDescription>{error}</AlertDescription></Alert>
{/if}

{#if report}
	<div class="grid grid-cols-2 gap-3 md:grid-cols-4">
		<StatTile label="Spend" value={formatUsd(totals.cost)} hint="last {report.days} days" />
		<StatTile label="Calls" value={formatCompact(totals.calls)} />
		<StatTile label="Tokens" value={formatCompact(totals.tokens)} hint="prompt and completion" />
		<StatTile
			label="Average cost per call"
			value={totals.calls ? formatUsd(totals.cost / totals.calls) : '–'}
		/>
	</div>

	<div class="mt-4">
		<ColumnChart
			title="Spend per day"
			unit="Provider cost"
			format={formatUsd}
			points={report.by_day.map((d) => ({ day: d.key, value: d.cost_micro_usd }))}
		/>
	</div>

	<div class="mt-4 grid gap-4 lg:grid-cols-2">
		<BarList title="By model" format={formatUsd} rows={rows(report.by_model)} />
		<BarList title="By feature" format={formatUsd} rows={rows(report.by_operation)} />
	</div>

	<h2 class="mt-8 mb-3 text-base font-semibold">Heaviest users</h2>
	<Table label="AI usage by user">
		<thead>
			<tr>
				<th>User</th>
				<th class="num">Calls</th>
				<th class="num">Prompt tokens</th>
				<th class="num">Completion tokens</th>
				<th class="num">Cost</th>
			</tr>
		</thead>
		<tbody>
			{#each report.by_user as u (u.key)}
				<tr>
					<td>
						{#if u.key}<a href={resolve('/users/[id]', { id: u.key })} class="hover:underline">
								{u.label}
							</a>{:else}{u.label}{/if}
					</td>
					<td class="num">{formatNumber(u.calls)}</td>
					<td class="num">{formatNumber(u.prompt_tokens)}</td>
					<td class="num">{formatNumber(u.completion_tokens)}</td>
					<td class="num font-medium">{formatUsd(u.cost_micro_usd)}</td>
				</tr>
			{:else}
				<tr>
					<td colspan="5" class="text-muted-foreground py-8 text-center">
						No AI calls in this range.
					</td>
				</tr>
			{/each}
		</tbody>
	</Table>
{/if}
