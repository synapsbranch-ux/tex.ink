<script lang="ts">
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import type { Schema } from '@texink/api-client';
	import {
		Alert,
		AlertDescription,
		Badge,
		type BadgeVariant,
		Card,
		CardContent,
		CardHeader,
		CardTitle,
		Skeleton
	} from '@texink/ui';

	import BackLink from '#lib/back-link.svelte';
	import {
		formatBytes,
		formatDate,
		formatDateTime,
		formatDuration,
		formatRelative
	} from '#lib/format.ts';
	import PageHeader from '#lib/page-header.svelte';
	import StatTile from '#lib/stat-tile.svelte';
	import { message, session } from '#lib/session.svelte.ts';
	import Table from '#lib/table.svelte';

	const id = $derived(page.params.id ?? '');
	let detail = $state<Schema<'AdminProjectDetail'> | null>(null);
	let error = $state<string | null>(null);

	$effect(() => {
		session.api
			.GET('/api/v1/admin/projects/{id}', { params: { path: { id } } })
			.then(({ data }) => (detail = data ?? null))
			.catch((e) => (error = message(e)));
	});

	const STATES: Record<string, BadgeVariant> = {
		succeeded: 'success',
		failed: 'destructive',
		errored: 'destructive',
		timed_out: 'warning',
		running: 'secondary',
		queued: 'secondary'
	};
	const failed = $derived(
		detail?.compiles.filter((c) => ['failed', 'errored', 'timed_out'].includes(c.state)).length ?? 0
	);
</script>

{#if error}
	<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
{:else if !detail}
	<Skeleton class="mb-4 h-12 w-72" />
	<Skeleton class="h-64" />
{:else}
	{@const p = detail.project}
	<PageHeader title={p.name}>
		{#snippet back()}<BackLink href={resolve('/projects')} label="Projects" />{/snippet}
		{#snippet actions()}
			{#if p.open}<Badge variant="success">Open now</Badge>{/if}
			<Badge variant="outline" class="capitalize">{p.state}</Badge>
		{/snippet}
	</PageHeader>
	<p class="text-muted-foreground -mt-4 mb-6 text-sm">
		Owned by <a
			class="text-foreground hover:underline"
			href={resolve('/users/[id]', { id: p.owner_id })}
		>
			{p.owner_email}
		</a>
		{#if p.workspace_kind === 'team'}
			in <a
				class="text-foreground hover:underline"
				href={resolve('/teams/[id]', { id: p.workspace_id })}
			>
				{p.workspace_name}
			</a>
		{/if}
		· created {formatDate(p.created_at)} · last activity {formatRelative(p.last_activity_at)}
	</p>

	<div class="grid grid-cols-2 gap-3 md:grid-cols-4">
		<StatTile label="Size" value={formatBytes(p.size_bytes)} />
		<StatTile
			label="Files"
			value={String(detail.docs + detail.files)}
			hint="{detail.docs} documents"
		/>
		<StatTile label="Members" value={String(p.members)} />
		<StatTile
			label="Recent compiles"
			value={String(detail.compiles.length)}
			hint="{failed} failed"
			tone={failed > 0 && failed === detail.compiles.length ? 'warning' : 'default'}
		/>
	</div>

	<div class="mt-6 grid gap-4 lg:grid-cols-3">
		<Card>
			<CardHeader><CardTitle class="text-base">Members</CardTitle></CardHeader>
			<CardContent>
				<ul class="space-y-2 text-sm">
					{#each detail.members as m (m.user_id)}
						<li class="flex items-center justify-between gap-2">
							<a
								href={resolve('/users/[id]', { id: m.user_id })}
								class="min-w-0 truncate hover:underline"
							>
								{m.email}
							</a>
							<span class="text-muted-foreground shrink-0 text-xs capitalize">
								{m.role}{m.via_team ? ' (team)' : ''}
							</span>
						</li>
					{/each}
				</ul>
			</CardContent>
		</Card>
		<div class="lg:col-span-2">
			<h2 class="mb-2 text-base font-semibold">Compile history</h2>
			<Table label="Compile history">
				<thead>
					<tr>
						<th>Started</th>
						<th>Result</th>
						<th>Engine</th>
						<th class="num">Wait</th>
						<th class="num">Time</th>
						<th class="num">Pages</th>
						<th>Worker</th>
					</tr>
				</thead>
				<tbody>
					{#each detail.compiles as c (c.id)}
						<tr>
							<td class="whitespace-nowrap">
								{formatDateTime(c.queued_at)}
								<div class="text-muted-foreground text-xs">
									{c.auto ? 'auto' : (c.requested_by_email ?? '')}
								</div>
							</td>
							<td>
								<Badge variant={STATES[c.state] ?? 'outline'}>{c.state.replace('_', ' ')}</Badge>
								{#if c.detail}<div
										class="text-muted-foreground mt-0.5 max-w-48 truncate text-xs"
										title={c.detail}
									>
										{c.detail}
									</div>{/if}
							</td>
							<td>{c.engine}</td>
							<td class="num">{formatDuration(c.wait_ms)}</td>
							<td class="num">{formatDuration(c.duration_ms)}</td>
							<td class="num">{c.pages ?? '–'}</td>
							<td class="text-muted-foreground">{c.worker_name ?? '–'}</td>
						</tr>
					{:else}
						<tr>
							<td colspan="7" class="text-muted-foreground py-8 text-center">No compiles yet.</td>
						</tr>
					{/each}
				</tbody>
			</Table>
		</div>
	</div>
	<p class="text-muted-foreground mt-4 font-mono text-xs">{p.id}</p>
{/if}
