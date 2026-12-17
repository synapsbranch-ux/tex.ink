<script lang="ts">
	import type { Schema } from '@texink/api-client';
	import { Alert, AlertDescription, Badge, Button } from '@texink/ui';

	import { formatNumber, formatRelative } from '#lib/format.ts';
	import PageHeader from '#lib/page-header.svelte';
	import { message, session } from '#lib/session.svelte.ts';
	import StatTile from '#lib/stat-tile.svelte';
	import Table from '#lib/table.svelte';
	import ConfirmDialog from '#lib/ui/confirm-dialog.svelte';

	let data = $state<Schema<'JobsReport'> | null>(null);
	let error = $state<string | null>(null);
	let notice = $state<string | null>(null);
	let clearOpen = $state(false);

	async function load() {
		const { data: d } = await session.api.GET('/api/v1/admin/jobs');
		data = d ?? null;
	}

	$effect(() => {
		load().catch((e) => (error = message(e)));
		const timer = setInterval(() => load().catch(() => {}), 15_000);
		return () => clearInterval(timer);
	});

	async function retry(id: string) {
		error = null;
		try {
			await session.api.POST('/api/v1/admin/jobs/{id}/retry', { params: { path: { id } } });
			notice = 'Queued again.';
			await load();
		} catch (e) {
			error = message(e);
		}
	}

	async function clearAll() {
		const { data: d } = await session.api.POST('/api/v1/admin/jobs/dead/clear');
		notice = `${formatNumber(d?.cleared ?? 0)} failed jobs cleared.`;
		await load();
	}

	const totals = $derived(
		data?.kinds.reduce(
			(t, k) => ({
				queued: t.queued + k.queued,
				running: t.running + k.running,
				done: t.done + k.done_24h,
				dead: t.dead + k.dead
			}),
			{ queued: 0, running: 0, done: 0, dead: 0 }
		)
	);
</script>

<PageHeader
	title="Background jobs"
	description="Work the server does on its own: syncs with Stripe and GitHub, emails, exports, checks. Failed jobs can be run again."
/>

{#if error}<Alert variant="destructive" class="mb-3">
		<AlertDescription>{error}</AlertDescription>
	</Alert>{/if}
{#if notice}<p class="text-muted-foreground mb-3 text-sm" role="status">{notice}</p>{/if}

{#if data && totals}
	<div class="mb-4 grid grid-cols-2 gap-3 md:grid-cols-4">
		<StatTile label="Waiting" value={formatNumber(totals.queued)} />
		<StatTile label="Running" value={formatNumber(totals.running)} />
		<StatTile label="Done in 24 hours" value={formatNumber(totals.done)} />
		<StatTile
			label="Gave up"
			value={formatNumber(totals.dead)}
			tone={totals.dead > 0 ? 'warning' : 'default'}
		/>
	</div>

	<h2 class="mb-2 text-sm font-medium">By kind</h2>
	<div class="mb-6">
		<Table label="Jobs by kind">
			<thead>
				<tr>
					<th>Kind</th>
					<th class="text-right">Waiting</th>
					<th class="text-right">Running</th>
					<th class="text-right">Done, 24 h</th>
					<th class="text-right">Gave up</th>
					<th>Last finished</th>
					<th>Next run</th>
				</tr>
			</thead>
			<tbody>
				{#each data.kinds as k (k.kind)}
					<tr>
						<td class="font-mono text-xs">{k.kind}</td>
						<td class="text-right tabular-nums">{formatNumber(k.queued)}</td>
						<td class="text-right tabular-nums">{formatNumber(k.running)}</td>
						<td class="text-right tabular-nums">{formatNumber(k.done_24h)}</td>
						<td class="text-right tabular-nums">
							{#if k.dead > 0}<Badge variant="destructive">
									{formatNumber(k.dead)}
								</Badge>{:else}0{/if}
						</td>
						<td class="text-muted-foreground">
							{k.last_finished_at ? formatRelative(k.last_finished_at) : '–'}
						</td>
						<td class="text-muted-foreground">
							{k.next_run_at ? formatRelative(k.next_run_at) : '–'}
						</td>
					</tr>
				{:else}
					<tr><td colspan="7" class="text-muted-foreground">No job has run yet.</td></tr>
				{/each}
			</tbody>
		</Table>
	</div>

	<div class="mb-2 flex items-center justify-between gap-2">
		<h2 class="text-sm font-medium">Jobs that gave up</h2>
		{#if data.dead.length > 0}
			<Button variant="outline" size="sm" onclick={() => (clearOpen = true)}>Clear all</Button>
		{/if}
	</div>
	<Table label="Jobs that gave up">
		<thead>
			<tr>
				<th>Kind</th>
				<th>Last error</th>
				<th class="text-right">Attempts</th>
				<th>When</th>
				<th></th>
			</tr>
		</thead>
		<tbody>
			{#each data.dead as j (j.id)}
				<tr>
					<td class="font-mono text-xs">{j.kind}</td>
					<td class="max-w-96 truncate font-mono text-xs" title={j.last_error ?? ''}>
						{j.last_error ?? '–'}
					</td>
					<td class="text-right tabular-nums">{j.attempts}</td>
					<td class="text-muted-foreground">
						{j.finished_at ? formatRelative(j.finished_at) : '–'}
					</td>
					<td class="text-right">
						<Button variant="secondary" size="sm" onclick={() => retry(j.id)}>Run again</Button>
					</td>
				</tr>
			{:else}
				<tr><td colspan="5" class="text-muted-foreground">None: every job finished.</td></tr>
			{/each}
		</tbody>
	</Table>
{/if}

<ConfirmDialog
	bind:open={clearOpen}
	title="Clear the failed jobs?"
	description="They are removed from the list and will not run again. Scheduled jobs keep running as usual."
	confirmLabel="Clear"
	onConfirm={clearAll}
/>
