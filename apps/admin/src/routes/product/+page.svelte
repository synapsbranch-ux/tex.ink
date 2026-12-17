<script lang="ts">
	import type { Schema } from '@texink/api-client';
	import { Alert, AlertDescription, Skeleton } from '@texink/ui';

	import BarList from '#lib/bar-list.svelte';
	import ColumnChart from '#lib/column-chart.svelte';
	import { formatDate, formatDuration, formatNumber } from '#lib/format.ts';
	import { FEATURE_LABEL, percentOf } from '#lib/ops.ts';
	import PageHeader from '#lib/page-header.svelte';
	import { message, session } from '#lib/session.svelte.ts';
	import StatTile from '#lib/stat-tile.svelte';
	import Table from '#lib/table.svelte';
	import Select from '#lib/ui/select.svelte';

	let days = $state('30');
	let data = $state<Schema<'ProductReport'> | null>(null);
	let error = $state<string | null>(null);

	$effect(() => {
		const window = Number(days);
		session.api
			.GET('/api/v1/admin/product', { params: { query: { days: window } } })
			.then(({ data: d }) => {
				data = d ?? null;
				error = null;
			})
			.catch((e) => (error = message(e)));
	});

	const today = $derived(data?.active.at(-1));
	const funnel = $derived(
		data
			? [
					{ key: 'signed_up', label: 'Signed up', value: data.funnel.signed_up },
					{ key: 'project', label: 'Created a project', value: data.funnel.created_project },
					{ key: 'compiled', label: 'Compiled a PDF', value: data.funnel.compiled },
					{ key: 'shared', label: 'Shared a project', value: data.funnel.shared },
					{ key: 'subscribed', label: 'Subscribed', value: data.funnel.subscribed }
				].map((s) => ({ ...s, detail: percentOf(s.value, data!.funnel.signed_up) }))
			: []
	);
	const weeks = $derived(Math.max(0, ...(data?.cohorts.map((c) => c.returned.length) ?? [0])));
</script>

<PageHeader
	title="Product usage"
	description="How far new people get, who comes back, which features they use, and where LaTeX trips them up."
>
	{#snippet actions()}
		<Select bind:value={days} aria-label="Period" class="w-40">
			<option value="7">Last 7 days</option>
			<option value="30">Last 30 days</option>
			<option value="90">Last 90 days</option>
		</Select>
	{/snippet}
</PageHeader>

{#if error}<Alert variant="destructive" class="mb-3">
		<AlertDescription>{error}</AlertDescription>
	</Alert>{/if}

{#if !data}
	<div class="grid grid-cols-2 gap-3 md:grid-cols-4">
		{#each Array(4) as _, i (i)}<Skeleton class="h-[86px]" />{/each}
	</div>
{:else}
	<div class="mb-4 grid grid-cols-2 gap-3 md:grid-cols-4">
		<StatTile label="Active today" value={formatNumber(today?.dau ?? 0)} hint="used TexInk today" />
		<StatTile label="Active this week" value={formatNumber(today?.wau ?? 0)} hint="last 7 days" />
		<StatTile
			label="Active this month"
			value={formatNumber(today?.mau ?? 0)}
			hint="last 30 days · stickiness {percentOf(today?.dau ?? 0, today?.mau ?? 0)}"
		/>
		<StatTile
			label="Compiles that worked"
			value={percentOf(data.compiles.succeeded, data.compiles.total)}
			hint="{formatNumber(data.compiles.total)} compiles · median {formatDuration(
				data.compiles.p50_ms
			)}"
		/>
	</div>

	<div class="mb-4">
		<ColumnChart
			title="People active each day"
			unit="people"
			points={data.active.map((d) => ({ day: d.day, value: d.dau }))}
			format={formatNumber}
		/>
	</div>

	<div class="mb-4 grid items-start gap-4 lg:grid-cols-2">
		<BarList
			title="New accounts in the period: how far they got"
			rows={funnel}
			format={formatNumber}
			empty="Nobody signed up."
		/>
		<BarList
			title="Features used by the {formatNumber(data.active_users)} active people"
			rows={data.adoption.map((a) => ({
				key: a.feature,
				label: FEATURE_LABEL[a.feature] ?? a.feature,
				value: a.users,
				detail: percentOf(a.users, data!.active_users)
			}))}
			format={formatNumber}
			empty="Nobody was active."
		/>
	</div>

	<h2 class="mb-2 text-sm font-medium">Who comes back, by week of sign-up</h2>
	<div class="mb-6">
		<Table label="Weekly cohorts">
			<thead>
				<tr>
					<th>Signed up the week of</th>
					<th>People</th>
					{#each Array(weeks) as _, i (i)}<th>Week {i + 1}</th>{/each}
				</tr>
			</thead>
			<tbody>
				{#each data.cohorts as c (c.week)}
					<tr>
						<td>{formatDate(c.week)}</td>
						<td class="tabular-nums">{formatNumber(c.size)}</td>
						{#each Array(weeks) as _, i (i)}
							{@const n = c.returned[i]}
							<td class="tabular-nums">
								{#if n === undefined}
									<span class="text-muted-foreground">·</span>
								{:else}
									<span
										class="inline-block min-w-12 rounded px-1.5 py-0.5"
										style="background: color-mix(in oklab, var(--chart-1) {c.size > 0
											? Math.round((n * 60) / c.size)
											: 0}%, transparent)"
										title="{formatNumber(n)} of {formatNumber(c.size)}"
									>
										{percentOf(n, c.size)}
									</span>
								{/if}
							</td>
						{/each}
					</tr>
				{:else}
					<tr>
						<td colspan="2" class="text-muted-foreground">Nobody signed up in the last 8 weeks.</td>
					</tr>
				{/each}
			</tbody>
		</Table>
	</div>

	<div class="mb-6 grid items-start gap-4 lg:grid-cols-2">
		<section class="bg-card rounded-lg border p-4" aria-labelledby="errors-title">
			<h2 id="errors-title" class="text-sm font-medium">Most frequent LaTeX errors</h2>
			<ul class="mt-3 grid gap-2.5">
				{#each data.top_errors as e (e.message)}
					<li class="flex items-start justify-between gap-3 text-sm">
						<code class="min-w-0 font-mono text-xs break-words">{e.message}</code>
						<span class="text-muted-foreground shrink-0 text-xs tabular-nums">
							{formatNumber(e.compiles)} compiles · {formatNumber(e.projects)} projects
						</span>
					</li>
				{:else}
					<li class="text-muted-foreground text-sm">No failed compile in the period.</li>
				{/each}
			</ul>
		</section>
		<BarList
			title="Packages and files most often missing"
			rows={data.missing_files.map((m) => ({
				key: m.message,
				label: m.message,
				value: m.compiles,
				detail: `${formatNumber(m.projects)} projects`
			}))}
			format={formatNumber}
			empty="Nothing was missing."
		/>
	</div>
{/if}
