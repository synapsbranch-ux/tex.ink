<script lang="ts">
	import MailIcon from '@lucide/svelte/icons/mail';
	import MessageSquareIcon from '@lucide/svelte/icons/message-square';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import type { Schema } from '@texink/api-client';
	import { Alert, AlertDescription, Badge, Tabs, TabsList, TabsTrigger } from '@texink/ui';

	import { formatNumber, formatRelative } from '#lib/format.ts';
	import PageHeader from '#lib/page-header.svelte';
	import Pager from '#lib/pager.svelte';
	import { setQuery } from '#lib/query.ts';
	import SearchBox from '#lib/search-box.svelte';
	import { message, session } from '#lib/session.svelte.ts';
	import { PRIORITY_LABEL, STATUS_LABEL, statusTone } from '#lib/support.ts';
	import Table from '#lib/table.svelte';

	type Tab = 'open' | 'mine' | 'unassigned' | 'pending' | 'closed' | 'all';

	let tab = $state<Tab>((page.url.searchParams.get('tab') as Tab | null) ?? 'open');
	let q = $state(page.url.searchParams.get('q') ?? '');
	let pageNo = $state(Number(page.url.searchParams.get('page') ?? 1) || 1);
	let list = $state<Schema<'Page_SupportTicket'> | null>(null);
	let counts = $state<Schema<'SupportCounts'> | null>(null);
	let error = $state<string | null>(null);

	const tabs = $derived<{ value: Tab; label: string; count?: number }[]>([
		{ value: 'open', label: 'Waiting on us', count: counts?.open },
		{ value: 'mine', label: 'Mine', count: counts?.mine },
		{ value: 'unassigned', label: 'Nobody’s', count: counts?.unassigned },
		{ value: 'pending', label: 'Waiting on customer', count: counts?.pending },
		{ value: 'closed', label: 'Closed' },
		{ value: 'all', label: 'All' }
	]);

	$effect(() => {
		const query: {
			status?: string;
			assignee?: string;
			q?: string;
			page: number;
		} = { q: q.trim() || undefined, page: pageNo };
		if (tab === 'open' || tab === 'pending' || tab === 'closed') query.status = tab;
		if (tab === 'mine') query.assignee = 'me';
		if (tab === 'unassigned') {
			query.assignee = 'none';
			query.status = 'open';
		}
		list = null;
		session.api
			.GET('/api/v1/admin/support/tickets', { params: { query } })
			.then(({ data }) => {
				list = data ?? null;
				error = null;
			})
			.catch((e) => (error = message(e)));
		session.api
			.GET('/api/v1/admin/support/counts')
			.then(({ data }) => (counts = data ?? null))
			.catch(() => undefined);
	});

	function choose(value: string) {
		tab = value as Tab;
		pageNo = 1;
		setQuery({ tab: tab === 'open' ? null : tab, q, page: 1 });
	}

	function search(value: string) {
		q = value;
		pageNo = 1;
		setQuery({ tab: tab === 'open' ? null : tab, q, page: 1 });
	}
</script>

<PageHeader
	title="Support"
	description="Questions from the app’s Help button and emails to the support address."
/>

<Tabs value={tab} onValueChange={choose}>
	<div class="-mx-1 mb-3 overflow-x-auto px-1">
		<TabsList>
			{#each tabs as t (t.value)}
				<TabsTrigger value={t.value}>
					{t.label}
					{#if t.count}<span class="text-muted-foreground ml-1 tabular-nums">{t.count}</span>{/if}
				</TabsTrigger>
			{/each}
		</TabsList>
	</div>
</Tabs>

<div class="mb-3 flex flex-wrap items-center gap-3">
	<SearchBox
		bind:value={q}
		label="Search conversations"
		placeholder="Subject, email, message or #number"
		onSearch={search}
	/>
	{#if counts?.oldest_waiting && tab === 'open'}
		<p class="text-muted-foreground text-sm">
			Longest wait: {formatRelative(counts.oldest_waiting)}
		</p>
	{/if}
</div>

{#if error}
	<Alert variant="destructive" class="mb-3"><AlertDescription>{error}</AlertDescription></Alert>
{/if}

<Table label="Conversations">
	<thead>
		<tr>
			<th class="w-16">#</th>
			<th>Conversation</th>
			<th>Customer</th>
			<th>Status</th>
			<th>Assignee</th>
			<th>{tab === 'open' || tab === 'unassigned' ? 'Waiting since' : 'Updated'}</th>
		</tr>
	</thead>
	<tbody>
		{#each list?.items ?? [] as t (t.id)}
			<tr class="hover:bg-muted/40">
				<td class="text-muted-foreground font-mono text-xs">{t.number}</td>
				<td class="max-w-md">
					<a
						href={resolve('/support/[id]', { id: t.id })}
						class="flex items-center gap-1.5 font-medium hover:underline"
					>
						{#if t.channel === 'email'}
							<MailIcon class="text-muted-foreground size-3.5 shrink-0" aria-label="By email" />
						{:else}
							<MessageSquareIcon
								class="text-muted-foreground size-3.5 shrink-0"
								aria-label="From the app"
							/>
						{/if}
						<span class="truncate">{t.subject}</span>
					</a>
					<p class="text-muted-foreground truncate text-xs">{t.preview}</p>
				</td>
				<td class="max-w-56">
					{#if t.user_id}
						<a
							href={resolve('/users/[id]', { id: t.user_id })}
							class="block truncate hover:underline"
						>
							{t.name ?? t.email}
						</a>
					{:else}
						<span class="block truncate">{t.name ?? t.email}</span>
					{/if}
					{#if t.name}<span class="text-muted-foreground block truncate text-xs">
							{t.email}
						</span>{/if}
				</td>
				<td class="whitespace-nowrap">
					<Badge variant={statusTone(t.status)}>{STATUS_LABEL[t.status] ?? t.status}</Badge>
					{#if t.priority === 'high' || t.priority === 'urgent'}
						<Badge variant="destructive" class="ml-1">{PRIORITY_LABEL[t.priority]}</Badge>
					{/if}
				</td>
				<td class="text-muted-foreground max-w-40 truncate text-xs">
					{t.assignee_email ?? '—'}
				</td>
				<td class="text-muted-foreground whitespace-nowrap">
					{formatRelative(
						tab === 'open' || tab === 'unassigned' ? t.last_customer_at : t.updated_at
					)}
				</td>
			</tr>
		{:else}
			<tr>
				<td colspan="6" class="text-muted-foreground py-8 text-center">
					{list ? 'No conversations here.' : 'Loading…'}
				</td>
			</tr>
		{/each}
	</tbody>
</Table>

{#if list && list.total > 0}
	<div class="mt-3">
		<Pager
			page={pageNo}
			total={list.total}
			onPage={(p) => {
				pageNo = p;
				setQuery({ tab: tab === 'open' ? null : tab, q, page: p });
			}}
		/>
	</div>
	<p class="text-muted-foreground mt-1 text-xs">{formatNumber(list.total)} in all.</p>
{/if}
