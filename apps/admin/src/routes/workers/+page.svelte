<script lang="ts">
	import type { Schema } from '@texink/api-client';
	import { Alert, AlertDescription, AlertTitle, Badge, type BadgeVariant } from '@texink/ui';

	import { formatDuration, formatNumber, formatRelative } from '#lib/format.ts';
	import PageHeader from '#lib/page-header.svelte';
	import { message, session } from '#lib/session.svelte.ts';
	import StatTile from '#lib/stat-tile.svelte';
	import Table from '#lib/table.svelte';

	let report = $state<Schema<'WorkersReport'> | null>(null);
	let error = $state<string | null>(null);

	async function load() {
		try {
			const { data } = await session.api.GET('/api/v1/admin/workers');
			report = data ?? null;
			error = null;
		} catch (e) {
			error = message(e);
		}
	}

	$effect(() => {
		void load();
		const timer = setInterval(load, 10_000);
		return () => clearInterval(timer);
	});

	const TIERS: Record<string, { label: string; variant: BadgeVariant; note: string }> = {
		gvisor: { label: 'gVisor', variant: 'success', note: 'own kernel per build' },
		namespaces: { label: 'Namespaces', variant: 'secondary', note: 'bubblewrap' },
		plain: { label: 'Plain', variant: 'warning', note: 'file permissions only' }
	};
	const slots = $derived(report?.workers.reduce((a, w) => a + w.slots, 0) ?? 0);
	const busy = $derived(report?.workers.reduce((a, w) => a + w.running, 0) ?? 0);
	const weak = $derived(report?.workers.some((w) => w.tier === 'plain') ?? false);
</script>

<PageHeader
	title="Compile workers"
	description="Workers connected to any server, with their sandbox and load. Refreshes every 10 seconds."
/>

{#if error}
	<Alert variant="destructive" class="mb-4"><AlertDescription>{error}</AlertDescription></Alert>
{/if}

{#if report}
	<div class="grid grid-cols-2 gap-3 md:grid-cols-4">
		<StatTile
			label="Workers"
			value={formatNumber(report.workers.length)}
			hint="{slots} slots"
			tone={report.workers.length === 0 ? 'warning' : 'default'}
		/>
		<StatTile
			label="Load"
			value={slots ? `${Math.round((busy / slots) * 100)}%` : '–'}
			hint="{busy} of {slots} slots busy"
		/>
		<StatTile
			label="Queued"
			value={formatNumber(report.queue.queued)}
			hint={report.queue.oldest_wait_ms !== null && report.queue.oldest_wait_ms !== undefined
				? `oldest waiting ${formatDuration(report.queue.oldest_wait_ms)}`
				: 'nothing waiting'}
			tone={(report.queue.oldest_wait_ms ?? 0) > 30_000 ? 'warning' : 'default'}
		/>
		<StatTile
			label="Queue wait, last hour"
			value={formatDuration(report.queue.wait_p50_ms)}
			hint="median · p95 {formatDuration(report.queue.wait_p95_ms)} · {report.queue
				.started_1h} started"
		/>
	</div>

	{#if report.workers.length === 0}
		<Alert class="mt-4">
			<AlertTitle>No compile worker is connected</AlertTitle>
			<AlertDescription>
				Compiles wait in the queue until a worker dials in with the worker key.
			</AlertDescription>
		</Alert>
	{:else if weak}
		<Alert class="mt-4">
			<AlertTitle>A worker runs on the plain tier</AlertTitle>
			<AlertDescription>
				It isolates builds by file permissions only. Run it with gVisor or unprivileged namespaces
				where the host allows.
			</AlertDescription>
		</Alert>
	{/if}

	<div class="mt-4">
		<Table label="Compile workers">
			<thead>
				<tr>
					<th>Worker</th>
					<th>Sandbox</th>
					<th>Load</th>
					<th>Server</th>
					<th>Connected</th>
				</tr>
			</thead>
			<tbody>
				{#each report.workers as w (w.id)}
					{@const tier = TIERS[w.tier] ?? { label: w.tier, variant: 'outline', note: '' }}
					<tr>
						<td class="font-medium">
							{w.name}
							{#if w.draining}<Badge variant="outline" class="ml-1">Draining</Badge>{/if}
						</td>
						<td>
							<Badge variant={tier.variant}>{tier.label}</Badge>
							<span class="text-muted-foreground ml-1 text-xs">{tier.note}</span>
						</td>
						<td class="min-w-40">
							<div class="flex items-center gap-2">
								<div class="bg-muted h-1.5 w-24 overflow-hidden rounded-full">
									<div
										class="h-full rounded-full"
										style="width: {(w.running / Math.max(w.slots, 1)) *
											100}%; background: var(--chart-1);"
									></div>
								</div>
								<span class="tabular-nums">{w.running} / {w.slots}</span>
							</div>
						</td>
						<td class="text-muted-foreground font-mono text-xs">{w.server_origin}</td>
						<td class="text-muted-foreground whitespace-nowrap">
							{formatRelative(w.connected_at)}
						</td>
					</tr>
				{/each}
			</tbody>
		</Table>
	</div>
{/if}
