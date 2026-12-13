<script lang="ts">
	import ShieldCheckIcon from '@lucide/svelte/icons/shield-check';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import type { Schema } from '@texink/api-client';
	import { Alert, AlertDescription, Badge } from '@texink/ui';

	import { formatDate, formatNumber } from '#lib/format.ts';
	import PageHeader from '#lib/page-header.svelte';
	import Pager from '#lib/pager.svelte';
	import { setQuery } from '#lib/query.ts';
	import SearchBox from '#lib/search-box.svelte';
	import { message, session } from '#lib/session.svelte.ts';
	import Table from '#lib/table.svelte';

	let q = $state(page.url.searchParams.get('q') ?? '');
	let pageNo = $state(Number(page.url.searchParams.get('page') ?? 1) || 1);
	let result = $state<Schema<'Page_TeamRow'> | null>(null);
	let error = $state<string | null>(null);

	$effect(() => {
		session.api
			.GET('/api/v1/admin/teams', { params: { query: { q: q.trim() || undefined, page: pageNo } } })
			.then(({ data }) => {
				result = data ?? null;
				error = null;
			})
			.catch((e) => (error = message(e)));
	});
</script>

<PageHeader
	title="Organizations"
	description="Teams and institutions: members, seats, subscription and company sign-in."
/>

<div class="mb-3">
	<SearchBox
		bind:value={q}
		label="Search organizations"
		placeholder="Team name, email domain or id"
		onSearch={(v) => {
			q = v;
			pageNo = 1;
			setQuery({ q: v, page: 1 });
		}}
	/>
</div>

{#if error}
	<Alert variant="destructive" class="mb-3"><AlertDescription>{error}</AlertDescription></Alert>
{/if}

<Table label="Organizations">
	<thead>
		<tr>
			<th>Organization</th>
			<th>Subscription</th>
			<th class="num">Members</th>
			<th class="num">Projects</th>
			<th>Domains</th>
			<th>Created</th>
		</tr>
	</thead>
	<tbody>
		{#if result}
			{#each result.items as t (t.id)}
				<tr>
					<td>
						<a href={resolve('/teams/[id]', { id: t.id })} class="font-medium hover:underline">
							{t.name}
						</a>
						{#if t.sso}<Badge variant="secondary" class="ml-1">
								<ShieldCheckIcon aria-hidden="true" />SSO
							</Badge>{/if}
					</td>
					<td>
						{#if t.subscription_plan}
							<span class="capitalize">{t.subscription_plan}</span>
							<span class="text-muted-foreground text-xs">
								· {t.subscription_status?.replace('_', ' ')} · {t.seats} seats
							</span>
						{:else}
							<span class="text-muted-foreground">None</span>
						{/if}
					</td>
					<td class="num">{formatNumber(t.members)}</td>
					<td class="num">{formatNumber(t.projects)}</td>
					<td class="text-muted-foreground max-w-48 truncate">{t.domains.join(', ') || '–'}</td>
					<td class="whitespace-nowrap">{formatDate(t.created_at)}</td>
				</tr>
			{:else}
				<tr>
					<td colspan="6" class="text-muted-foreground py-8 text-center">
						No organizations match.
					</td>
				</tr>
			{/each}
		{:else}
			<tr><td colspan="6" class="text-muted-foreground py-8 text-center">Loading…</td></tr>
		{/if}
	</tbody>
</Table>
{#if result}
	<Pager
		page={pageNo}
		total={result.total}
		onPage={(p) => {
			pageNo = p;
			setQuery({ q, page: p });
		}}
	/>
{/if}
