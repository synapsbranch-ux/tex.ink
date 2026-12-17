<script lang="ts">
	import DownloadIcon from '@lucide/svelte/icons/download';
	import SendIcon from '@lucide/svelte/icons/send';
	import TrashIcon from '@lucide/svelte/icons/trash-2';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import type { Schema } from '@texink/api-client';
	import {
		Alert,
		AlertDescription,
		Badge,
		Button,
		Card,
		CardContent,
		CardHeader,
		CardTitle,
		Input,
		Label
	} from '@texink/ui';

	import {
		apiFilter,
		describeFilter,
		HEALTH_LABEL,
		healthTone,
		type SegmentFilter
	} from '#lib/crm.ts';
	import { formatNumber, formatRelative } from '#lib/format.ts';
	import PageHeader from '#lib/page-header.svelte';
	import Pager from '#lib/pager.svelte';
	import SegmentFilterForm from '#lib/segment-filter.svelte';
	import { message, session } from '#lib/session.svelte.ts';
	import Table from '#lib/table.svelte';
	import ConfirmDialog from '#lib/ui/confirm-dialog.svelte';

	let segments = $state<Schema<'Segment'>[]>([]);
	let plans = $state<string[]>(['free', 'pro', 'max', 'team']);
	let current = $state<Schema<'Segment'> | null>(null);
	let filter = $state<SegmentFilter>({});
	let formKey = $state(0);
	let pageNo = $state(1);
	let preview = $state<Schema<'SegmentPreview'> | null>(null);
	let name = $state('');
	let error = $state<string | null>(null);
	let notice = $state<string | null>(null);
	let busy = $state(false);
	let deleteOpen = $state(false);

	async function loadSegments() {
		const { data } = await session.api.GET('/api/v1/admin/segments');
		segments = data ?? [];
	}

	$effect(() => {
		loadSegments()
			.then(() => {
				const wanted = page.url.searchParams.get('id');
				const found = segments.find((s) => s.id === wanted);
				if (found) open(found);
				else if (page.url.searchParams.get('filter')) {
					try {
						filter = JSON.parse(page.url.searchParams.get('filter') ?? '{}');
						formKey++;
					} catch {
						// A broken link: start from everyone.
					}
				}
			})
			.catch((e) => (error = message(e)));
		session.api
			.GET('/api/v1/admin/plans')
			.then(({ data }) => {
				if (data?.length) plans = data.map((p) => p.plan);
			})
			.catch(() => undefined);
	});

	// The live preview: refreshed when the filter or the page changes.
	$effect(() => {
		const body = { filter: apiFilter($state.snapshot(filter)), page: pageNo };
		const timer = setTimeout(() => {
			session.api
				.POST('/api/v1/admin/segments/preview', { body })
				.then(({ data }) => {
					preview = data ?? null;
					error = null;
				})
				.catch((e) => (error = message(e)));
		}, 250);
		return () => clearTimeout(timer);
	});

	function open(segment: Schema<'Segment'> | null) {
		current = segment;
		filter = segment?.filter ?? {};
		name = segment?.name ?? '';
		pageNo = 1;
		notice = null;
		formKey++;
	}

	async function save(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		error = null;
		try {
			if (current) {
				const { data } = await session.api.PATCH('/api/v1/admin/segments/{id}', {
					params: { path: { id: current.id } },
					body: { name, filter: apiFilter(filter) }
				});
				current = data ?? current;
				notice = 'Segment saved.';
			} else {
				const { data } = await session.api.POST('/api/v1/admin/segments', {
					body: { name, filter: apiFilter(filter) }
				});
				current = data ?? null;
				notice = 'Segment created.';
			}
			await loadSegments();
		} catch (e) {
			error = message(e);
		} finally {
			busy = false;
		}
	}

	async function remove() {
		if (!current) return;
		await session.api.DELETE('/api/v1/admin/segments/{id}', {
			params: { path: { id: current.id } }
		});
		open(null);
		await loadSegments();
	}

	async function exportCsv() {
		error = null;
		try {
			const res = await session.authedFetch('/api/v1/admin/segments/export.csv', {
				method: 'POST',
				headers: { 'content-type': 'application/json' },
				body: JSON.stringify({ filter })
			});
			if (!res.ok) throw new Error(`the export failed (${res.status})`);
			const url = URL.createObjectURL(await res.blob());
			const a = document.createElement('a');
			a.href = url;
			a.download = `texink-segment-${(name || 'customers').toLowerCase().replace(/[^a-z0-9]+/g, '-')}.csv`;
			a.click();
			URL.revokeObjectURL(url);
		} catch (e) {
			error = message(e);
		}
	}

	const campaignHref = $derived(
		current
			? `${resolve('/campaigns/[id]', { id: 'new' })}?segment=${current.id}`
			: `${resolve('/campaigns/[id]', { id: 'new' })}?filter=${encodeURIComponent(JSON.stringify(filter))}`
	);
</script>

<PageHeader
	title="Segments"
	description="Groups of customers by plan, activity, health or consent. Save one to reuse it in campaigns."
>
	{#snippet actions()}
		<Button variant="outline" size="sm" onclick={exportCsv}>
			<DownloadIcon class="size-4" aria-hidden="true" /> Export CSV
		</Button>
		<Button size="sm" href={campaignHref}>
			<SendIcon class="size-4" aria-hidden="true" /> New campaign
		</Button>
	{/snippet}
</PageHeader>

<div class="grid gap-4 lg:grid-cols-[20rem_1fr]">
	<div class="grid content-start gap-4">
		<Card>
			<CardHeader class="pb-2">
				<CardTitle class="text-base">Saved segments</CardTitle>
			</CardHeader>
			<CardContent class="grid gap-1 px-2">
				<button
					type="button"
					class="hover:bg-muted rounded-md px-2 py-1.5 text-left text-sm aria-[current=true]:bg-muted aria-[current=true]:font-medium"
					aria-current={current === null}
					onclick={() => open(null)}
				>
					New segment
				</button>
				{#each segments as s (s.id)}
					<button
						type="button"
						class="hover:bg-muted flex items-baseline justify-between gap-2 rounded-md px-2 py-1.5 text-left text-sm aria-[current=true]:bg-muted aria-[current=true]:font-medium"
						aria-current={current?.id === s.id}
						onclick={() => open(s)}
					>
						<span class="truncate">{s.name}</span>
						<span class="text-muted-foreground shrink-0 text-xs tabular-nums">
							{formatNumber(s.members)}
						</span>
					</button>
				{/each}
			</CardContent>
		</Card>

		<Card>
			<CardHeader class="pb-2">
				<CardTitle class="text-base">Filters</CardTitle>
			</CardHeader>
			<CardContent>
				{#key formKey}
					<SegmentFilterForm
						initial={filter}
						{plans}
						onChange={(f) => {
							filter = f;
							pageNo = 1;
						}}
					/>
				{/key}
				<form onsubmit={save} class="mt-4 grid gap-2 border-t pt-4">
					<Label for="segment-name">Segment name</Label>
					<Input
						id="segment-name"
						required
						maxlength={80}
						placeholder="Paying, at risk"
						bind:value={name}
					/>
					<div class="flex gap-2">
						<Button type="submit" size="sm" disabled={busy}>
							{current ? 'Save changes' : 'Save segment'}
						</Button>
						{#if current}
							<Button
								type="button"
								variant="ghost"
								size="sm"
								onclick={() => (deleteOpen = true)}
								aria-label="Delete segment"
							>
								<TrashIcon class="size-4" aria-hidden="true" />
							</Button>
						{/if}
					</div>
				</form>
			</CardContent>
		</Card>
	</div>

	<section class="min-w-0" aria-label="Customers in this segment">
		<div class="mb-3 flex flex-wrap items-baseline gap-x-4 gap-y-1">
			<p class="text-lg font-semibold tabular-nums">
				{preview ? formatNumber(preview.members.total) : '…'}
				<span class="text-muted-foreground text-sm font-normal">customers</span>
			</p>
			<p class="text-muted-foreground text-sm">
				{preview ? formatNumber(preview.reachable) : '…'} can get campaigns (agreed to product news, email
				verified)
			</p>
			<p class="text-muted-foreground w-full truncate text-xs">{describeFilter(filter)}</p>
		</div>

		{#if error}<Alert variant="destructive" class="mb-3">
				<AlertDescription>{error}</AlertDescription>
			</Alert>{/if}
		{#if notice}<Alert class="mb-3"><AlertDescription>{notice}</AlertDescription></Alert>{/if}

		<Table label="Customers">
			<thead>
				<tr>
					<th>Customer</th>
					<th>Plan</th>
					<th>Health</th>
					<th>Last active</th>
					<th>Joined</th>
					<th>News</th>
				</tr>
			</thead>
			<tbody>
				{#each preview?.members.items ?? [] as m (m.user_id)}
					<tr class="hover:bg-muted/40">
						<td class="max-w-64">
							<a
								href={resolve('/users/[id]', { id: m.user_id })}
								class="block truncate font-medium hover:underline"
							>
								{m.display_name}
							</a>
							<span class="text-muted-foreground block truncate text-xs">{m.email}</span>
						</td>
						<td class="whitespace-nowrap capitalize">
							{m.plan}
							{#if m.canceling}<Badge variant="outline" class="ml-1">Cancelling</Badge>{/if}
						</td>
						<td class="whitespace-nowrap">
							{#if m.health_level}
								<Badge variant={healthTone(m.health_level)}>
									{HEALTH_LABEL[m.health_level] ?? m.health_level}
									<span class="tabular-nums opacity-70">{m.health_score}</span>
								</Badge>
							{:else}<span class="text-muted-foreground">—</span>{/if}
						</td>
						<td class="text-muted-foreground whitespace-nowrap">
							{m.last_active_at ? formatRelative(m.last_active_at) : 'Never'}
						</td>
						<td class="text-muted-foreground whitespace-nowrap">{formatRelative(m.joined_at)}</td>
						<td class="text-muted-foreground">{m.product_news ? 'Yes' : 'No'}</td>
					</tr>
				{:else}
					<tr>
						<td colspan="6" class="text-muted-foreground py-8 text-center">
							{preview ? 'Nobody matches these filters.' : 'Loading…'}
						</td>
					</tr>
				{/each}
			</tbody>
		</Table>
		{#if preview && preview.members.total > 50}
			<div class="mt-3">
				<Pager page={pageNo} total={preview.members.total} onPage={(p) => (pageNo = p)} />
			</div>
		{/if}
	</section>
</div>

<ConfirmDialog
	bind:open={deleteOpen}
	title="Delete this segment?"
	description="Campaigns already sent keep their own copy of the filters."
	confirmLabel="Delete"
	destructive
	onConfirm={remove}
/>
