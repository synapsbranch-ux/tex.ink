<script lang="ts">
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import type { Schema } from '@texink/api-client';
	import { Alert, AlertDescription, Badge, Label, Switch } from '@texink/ui';

	import { formatDate, formatNumber, formatRelative } from '#lib/format.ts';
	import PageHeader from '#lib/page-header.svelte';
	import Pager from '#lib/pager.svelte';
	import { setQuery } from '#lib/query.ts';
	import SearchBox from '#lib/search-box.svelte';
	import { message, session } from '#lib/session.svelte.ts';
	import Table from '#lib/table.svelte';

	let q = $state(page.url.searchParams.get('q') ?? '');
	let banned = $state(page.url.searchParams.get('banned') === 'true');
	let pageNo = $state(Number(page.url.searchParams.get('page') ?? 1) || 1);
	let result = $state<Schema<'Page_UserRow'> | null>(null);
	let error = $state<string | null>(null);

	$effect(() => {
		const query = { q: q.trim() || undefined, banned: banned || undefined, page: pageNo };
		session.api
			.GET('/api/v1/admin/users', { params: { query } })
			.then(({ data }) => {
				result = data ?? null;
				error = null;
			})
			.catch((e) => (error = message(e)));
	});

	function search(value: string) {
		q = value;
		pageNo = 1;
		setQuery({ q: value, banned, page: 1 });
	}
</script>

<PageHeader title="Users" description="Find an account to see its plan, usage and history." />

<div class="mb-3 flex flex-wrap items-center gap-3">
	<SearchBox
		bind:value={q}
		label="Search users"
		placeholder="Email, name or user id"
		onSearch={search}
	/>
	<div class="flex items-center gap-2">
		<Switch
			id="banned-only"
			bind:checked={banned}
			onCheckedChange={(v) => {
				pageNo = 1;
				setQuery({ q, banned: v, page: 1 });
			}}
		/>
		<Label for="banned-only">Banned only</Label>
	</div>
</div>

{#if error}
	<Alert variant="destructive" class="mb-3"><AlertDescription>{error}</AlertDescription></Alert>
{/if}

<Table label="Users">
	<thead>
		<tr>
			<th>User</th>
			<th>Joined</th>
			<th>Last seen</th>
			<th class="num">Projects</th>
			<th>Status</th>
		</tr>
	</thead>
	<tbody>
		{#if result}
			{#each result.items as user (user.id)}
				<tr>
					<td>
						<a href={resolve('/users/[id]', { id: user.id })} class="font-medium hover:underline">
							{user.display_name}
						</a>
						<div class="text-muted-foreground text-xs">{user.email}</div>
					</td>
					<td class="whitespace-nowrap">{formatDate(user.created_at)}</td>
					<td class="text-muted-foreground whitespace-nowrap">
						{user.last_seen_at ? formatRelative(user.last_seen_at) : 'Never'}
					</td>
					<td class="num">{formatNumber(user.projects)}</td>
					<td>
						{#if user.banned_at}
							<Badge variant="destructive">Banned</Badge>
						{:else}
							<Badge variant="success">Active</Badge>
						{/if}
					</td>
				</tr>
			{:else}
				<tr><td colspan="5" class="text-muted-foreground py-8 text-center">No users match.</td></tr>
			{/each}
		{:else}
			<tr><td colspan="5" class="text-muted-foreground py-8 text-center">Loading…</td></tr>
		{/if}
	</tbody>
</Table>
{#if result}
	<Pager
		page={pageNo}
		total={result.total}
		onPage={(p) => {
			pageNo = p;
			setQuery({ q, banned, page: p });
		}}
	/>
{/if}
