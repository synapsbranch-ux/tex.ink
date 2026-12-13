<script lang="ts">
	import DownloadIcon from '@lucide/svelte/icons/download';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import type { Schema } from '@texink/api-client';
	import { Alert, AlertDescription, Badge, Button } from '@texink/ui';

	import { actionName, describe } from '#lib/audit.ts';
	import { formatDateTime } from '#lib/format.ts';
	import PageHeader from '#lib/page-header.svelte';
	import Pager from '#lib/pager.svelte';
	import { setQuery } from '#lib/query.ts';
	import SearchBox from '#lib/search-box.svelte';
	import { message, session } from '#lib/session.svelte.ts';
	import Table from '#lib/table.svelte';
	import Select from '#lib/ui/select.svelte';

	let q = $state(page.url.searchParams.get('q') ?? '');
	let action = $state(page.url.searchParams.get('action') ?? '');
	let pageNo = $state(Number(page.url.searchParams.get('page') ?? 1) || 1);
	let result = $state<Schema<'AuditPage'> | null>(null);
	let error = $state<string | null>(null);
	let downloading = $state(false);

	const query = $derived({ q: q.trim() || undefined, action: action || undefined });

	$effect(() => {
		session.api
			.GET('/api/v1/admin/audit', { params: { query: { ...query, page: pageNo } } })
			.then(({ data }) => {
				result = data ?? null;
				error = null;
			})
			.catch((e) => (error = message(e)));
	});

	async function download() {
		downloading = true;
		try {
			const params = Object.entries(query)
				.filter(([, v]) => v)
				.map(([k, v]) => `${k}=${encodeURIComponent(v as string)}`)
				.join('&');
			const response = await session.authedFetch(`/api/v1/admin/audit.csv?${params}`);
			if (!response.ok) throw new Error(`the export failed (${response.status})`);
			const url = URL.createObjectURL(await response.blob());
			const a = document.createElement('a');
			a.href = url;
			a.download = `texink-admin-audit-${new Date().toISOString().slice(0, 10)}.csv`;
			a.click();
			URL.revokeObjectURL(url);
		} catch (e) {
			error = message(e);
		} finally {
			downloading = false;
		}
	}

	function link(e: Schema<'AuditEntry'>): string | null {
		if (e.target_kind === 'user') return resolve('/users/[id]', { id: e.target_id });
		if (e.target_kind === 'plan') return resolve('/plans');
		if (e.target_kind === 'banner') return resolve('/banners');
		return null;
	}
</script>

<PageHeader title="Audit log" description="Every action taken in this console: who, what and when.">
	{#snippet actions()}
		<Button variant="outline" size="sm" disabled={downloading} onclick={download}>
			<DownloadIcon />Export CSV
		</Button>
	{/snippet}
</PageHeader>

<div class="mb-3 flex flex-wrap items-center gap-3">
	<SearchBox
		bind:value={q}
		label="Search the audit log"
		placeholder="Operator, target or action"
		onSearch={(v) => {
			q = v;
			pageNo = 1;
			setQuery({ q: v, action, page: 1 });
		}}
	/>
	<Select
		aria-label="Action"
		class="w-48"
		bind:value={action}
		onchange={() => {
			pageNo = 1;
			setQuery({ q, action, page: 1 });
		}}
	>
		<option value="">All actions</option>
		{#each result?.actions ?? [] as a (a)}
			<option value={a}>{actionName(a)} ({a})</option>
		{/each}
	</Select>
</div>

{#if error}
	<Alert variant="destructive" class="mb-3"><AlertDescription>{error}</AlertDescription></Alert>
{/if}

<Table label="Audit log">
	<thead>
		<tr>
			<th>Time</th>
			<th>Operator</th>
			<th>Action</th>
			<th>What happened</th>
		</tr>
	</thead>
	<tbody>
		{#if result}
			{#each result.items as e (e.id)}
				{@const href = link(e)}
				<tr>
					<td class="text-muted-foreground whitespace-nowrap">{formatDateTime(e.created_at)}</td>
					<td class="max-w-48 truncate">{e.actor_email}</td>
					<td><Badge variant="outline" class="font-mono text-[11px]">{e.action}</Badge></td>
					<td class="max-w-md">
						{#if href}<a {href} class="hover:underline">{describe(e)}</a>{:else}{describe(e)}{/if}
					</td>
				</tr>
			{:else}
				<tr>
					<td colspan="4" class="text-muted-foreground py-8 text-center">
						No admin actions match.
					</td>
				</tr>
			{/each}
		{:else}
			<tr><td colspan="4" class="text-muted-foreground py-8 text-center">Loading…</td></tr>
		{/if}
	</tbody>
</Table>
{#if result}
	<Pager
		page={pageNo}
		total={result.total}
		onPage={(p) => {
			pageNo = p;
			setQuery({ q, action, page: p });
		}}
	/>
{/if}
