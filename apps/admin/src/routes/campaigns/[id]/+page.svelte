<script lang="ts">
	import { goto } from '$app/navigation';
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
		CardDescription,
		CardHeader,
		CardTitle,
		Input,
		Label,
		Textarea
	} from '@texink/ui';
	import { untrack } from 'svelte';

	import BackLink from '#lib/back-link.svelte';
	import {
		apiFilter,
		CAMPAIGN_STATUS,
		campaignTone,
		describeFilter,
		type SegmentFilter
	} from '#lib/crm.ts';
	import { formatDateTime, formatNumber } from '#lib/format.ts';
	import PageHeader from '#lib/page-header.svelte';
	import SegmentFilterForm from '#lib/segment-filter.svelte';
	import { message, session } from '#lib/session.svelte.ts';
	import StatTile from '#lib/stat-tile.svelte';
	import ConfirmDialog from '#lib/ui/confirm-dialog.svelte';
	import Select from '#lib/ui/select.svelte';

	const id = $derived(page.params.id ?? 'new');
	const isNew = $derived(id === 'new');

	let detail = $state<Schema<'CampaignDetail'> | null>(null);
	let segments = $state<Schema<'Segment'>[]>([]);
	let plans = $state<string[]>(['free', 'pro', 'max', 'team']);

	let name = $state('');
	let subject = $state('');
	let body = $state('');
	let button = $state('Open TexInk');
	let path = $state('/');
	let segmentId = $state('');
	let filter = $state<SegmentFilter>({});
	let formKey = $state(0);
	let counts = $state<{ matching: number; reachable: number } | null>(null);

	let error = $state<string | null>(null);
	let notice = $state<string | null>(null);
	let busy = $state(false);
	let dirty = $state(false);
	let sendOpen = $state(false);
	let stopOpen = $state(false);
	let deleteOpen = $state(false);

	const campaign = $derived(detail?.campaign ?? null);
	const editable = $derived(isNew || campaign?.status === 'draft');

	function fill(c: Schema<'Campaign'>) {
		name = c.name;
		subject = c.subject;
		body = c.body;
		button = c.button;
		path = c.path;
		segmentId = c.segment_id ?? '';
		filter = c.filter;
		formKey++;
		dirty = false;
	}

	async function load() {
		if (isNew) return;
		const { data } = await session.api.GET('/api/v1/admin/campaigns/{id}', {
			params: { path: { id } }
		});
		detail = data ?? null;
		if (data) fill(data.campaign);
	}

	$effect(() => {
		session.api
			.GET('/api/v1/admin/segments')
			.then(({ data }) => (segments = data ?? []))
			.catch(() => undefined);
		session.api
			.GET('/api/v1/admin/plans')
			.then(({ data }) => {
				if (data?.length) plans = data.map((p) => p.plan);
			})
			.catch(() => undefined);
	});

	$effect(() => {
		void id;
		if (isNew) {
			const params = page.url.searchParams;
			segmentId = params.get('segment') ?? '';
			try {
				filter = JSON.parse(params.get('filter') ?? '{}');
			} catch {
				filter = {};
			}
			untrack(() => formKey++);
			return;
		}
		load().catch((e) => (error = message(e)));
	});

	// Who the email would reach, from the chosen segment or the filters here.
	const audience = $derived<SegmentFilter>(
		segmentId ? (segments.find((s) => s.id === segmentId)?.filter ?? {}) : filter
	);
	$effect(() => {
		const f = $state.snapshot(audience);
		if (!editable) return;
		const timer = setTimeout(() => {
			session.api
				.POST('/api/v1/admin/segments/preview', { body: { filter: apiFilter(f), page: 1 } })
				.then(({ data }) => {
					if (data) counts = { matching: data.members.total, reachable: data.reachable };
				})
				.catch(() => undefined);
		}, 250);
		return () => clearTimeout(timer);
	});

	function draft(): Schema<'CampaignDraft'> {
		return {
			name: name.trim(),
			subject: subject.trim(),
			body,
			button: button.trim() || 'Open TexInk',
			path: path.trim() || '/',
			segment_id: segmentId || null,
			filter: apiFilter(segmentId ? {} : filter)
		};
	}

	async function save(event?: SubmitEvent) {
		event?.preventDefault();
		busy = true;
		error = null;
		notice = null;
		try {
			if (isNew) {
				const { data } = await session.api.POST('/api/v1/admin/campaigns', { body: draft() });
				if (data) await goto(resolve('/campaigns/[id]', { id: data.id }), { replaceState: true });
			} else {
				await session.api.PUT('/api/v1/admin/campaigns/{id}', {
					params: { path: { id } },
					body: draft()
				});
				await load();
				notice = 'Draft saved.';
			}
		} catch (e) {
			error = message(e);
		} finally {
			busy = false;
		}
	}

	async function test() {
		busy = true;
		error = null;
		notice = null;
		try {
			if (dirty) await save();
			await session.api.POST('/api/v1/admin/campaigns/{id}/test', { params: { path: { id } } });
			notice = `A test email went to ${session.me?.email ?? 'you'}.`;
		} catch (e) {
			error = message(e);
		} finally {
			busy = false;
		}
	}

	async function send() {
		const { data } = await session.api.POST('/api/v1/admin/campaigns/{id}/send', {
			params: { path: { id } },
			body: { expected_recipients: detail?.reachable ?? 0 }
		});
		if (data && detail) detail = { ...detail, campaign: data };
		notice = 'Sending. The queue sends a batch every minute.';
	}

	async function stop() {
		const { data } = await session.api.POST('/api/v1/admin/campaigns/{id}/stop', {
			params: { path: { id } }
		});
		if (data && detail) detail = { ...detail, campaign: data };
	}

	async function remove() {
		await session.api.DELETE('/api/v1/admin/campaigns/{id}', { params: { path: { id } } });
		await goto(resolve('/campaigns'));
	}

	// Follow the queue while it sends.
	$effect(() => {
		if (campaign?.status !== 'sending') return;
		const timer = setInterval(() => load().catch(() => undefined), 5000);
		return () => clearInterval(timer);
	});

	const progress = $derived(
		campaign && campaign.recipients > 0
			? Math.round(
					((campaign.sent + campaign.failed + campaign.skipped) * 100) / campaign.recipients
				)
			: 0
	);
</script>

<PageHeader title={isNew ? 'New campaign' : (campaign?.name ?? 'Campaign')}>
	{#snippet back()}<BackLink href={resolve('/campaigns')} label="Campaigns" />{/snippet}
	{#snippet actions()}
		{#if campaign}
			<Badge variant={campaignTone(campaign.status)}>
				{CAMPAIGN_STATUS[campaign.status] ?? campaign.status}
			</Badge>
		{/if}
		{#if campaign?.status === 'draft'}
			<Button variant="outline" size="sm" disabled={busy} onclick={test}>Send me a test</Button>
			<Button
				size="sm"
				disabled={busy || dirty || !detail?.reachable}
				title={dirty ? 'Save the draft first' : undefined}
				onclick={() => (sendOpen = true)}
			>
				Send to {formatNumber(detail?.reachable ?? 0)} people
			</Button>
		{:else if campaign?.status === 'sending'}
			<Button variant="destructive" size="sm" onclick={() => (stopOpen = true)}>
				Stop sending
			</Button>
		{/if}
	{/snippet}
</PageHeader>

{#if error}<Alert variant="destructive" class="mb-3">
		<AlertDescription>{error}</AlertDescription>
	</Alert>{/if}
{#if notice}<Alert class="mb-3"><AlertDescription>{notice}</AlertDescription></Alert>{/if}

{#if campaign && !editable}
	<div class="mb-4 grid grid-cols-2 gap-3 md:grid-cols-4">
		<StatTile label="Recipients" value={formatNumber(campaign.recipients)} />
		<StatTile label="Sent" value={formatNumber(campaign.sent)} hint="{progress}% done" />
		<StatTile
			label="Failed"
			value={formatNumber(campaign.failed)}
			tone={campaign.failed > 0 ? 'warning' : 'default'}
		/>
		<StatTile
			label="Skipped"
			value={formatNumber(campaign.skipped)}
			hint="Unsubscribed before their turn, or stopped"
		/>
	</div>
	<Card>
		<CardHeader>
			<CardTitle class="text-base">{campaign.subject}</CardTitle>
			<CardDescription>
				To {campaign.segment_name ?? describeFilter(campaign.filter)}
				{#if campaign.started_at}· started {formatDateTime(campaign.started_at)}{/if}
				{#if campaign.finished_at}· finished {formatDateTime(campaign.finished_at)}{/if}
			</CardDescription>
		</CardHeader>
		<CardContent>
			<p class="text-sm whitespace-pre-wrap">{campaign.body}</p>
			<p class="mt-3">
				<span class="bg-primary text-primary-foreground rounded-md px-3 py-1.5 text-sm">
					{campaign.button}
				</span>
			</p>
		</CardContent>
	</Card>
{:else}
	<form onsubmit={save} oninput={() => (dirty = true)} class="grid gap-4 lg:grid-cols-[1fr_22rem]">
		<Card>
			<CardHeader>
				<CardTitle class="text-base">Email</CardTitle>
				<CardDescription>
					Write <code>{'{name}'}</code> for the person’s first name. An unsubscribe link is added at the
					bottom.
				</CardDescription>
			</CardHeader>
			<CardContent class="grid gap-3">
				<div class="grid gap-1.5">
					<Label for="c-name">Internal name</Label>
					<Input
						id="c-name"
						required
						maxlength={120}
						placeholder="December release"
						bind:value={name}
					/>
				</div>
				<div class="grid gap-1.5">
					<Label for="c-subject">Subject</Label>
					<Input id="c-subject" required maxlength={200} bind:value={subject} />
				</div>
				<div class="grid gap-1.5">
					<Label for="c-body">Message</Label>
					<Textarea id="c-body" required rows={10} maxlength={20000} bind:value={body} />
				</div>
				<div class="grid gap-3 sm:grid-cols-2">
					<div class="grid gap-1.5">
						<Label for="c-button">Button</Label>
						<Input id="c-button" maxlength={60} bind:value={button} />
					</div>
					<div class="grid gap-1.5">
						<Label for="c-path">Button opens</Label>
						<Input id="c-path" placeholder="/projects" bind:value={path} />
					</div>
				</div>
				<div class="flex flex-wrap gap-2 pt-1">
					<Button type="submit" disabled={busy}>{isNew ? 'Create draft' : 'Save draft'}</Button>
					{#if !isNew}
						<Button type="button" variant="ghost" onclick={() => (deleteOpen = true)}>
							Delete draft
						</Button>
					{/if}
				</div>
			</CardContent>
		</Card>

		<Card class="content-start">
			<CardHeader>
				<CardTitle class="text-base">Audience</CardTitle>
				<CardDescription>
					{#if counts}
						<strong class="text-foreground tabular-nums">{formatNumber(counts.reachable)}</strong>
						of {formatNumber(counts.matching)} matching customers agreed to product news.
					{:else}Counting…{/if}
				</CardDescription>
			</CardHeader>
			<CardContent class="grid gap-3">
				<div class="grid gap-1.5">
					<Label for="c-segment">Segment</Label>
					<Select id="c-segment" bind:value={segmentId} onchange={() => (dirty = true)}>
						<option value="">Custom filters</option>
						{#each segments as s (s.id)}
							<option value={s.id}>{s.name}</option>
						{/each}
					</Select>
				</div>
				{#if !segmentId}
					{#key formKey}
						<SegmentFilterForm
							initial={filter}
							{plans}
							onChange={(f) => {
								if (JSON.stringify(f) !== JSON.stringify(filter)) dirty = true;
								filter = f;
							}}
						/>
					{/key}
				{:else}
					<p class="text-muted-foreground text-xs">{describeFilter(audience)}</p>
				{/if}
			</CardContent>
		</Card>
	</form>
{/if}

<ConfirmDialog
	bind:open={sendOpen}
	title="Send this campaign?"
	description="“{subject}” goes to {formatNumber(
		detail?.reachable ?? 0
	)} people who agreed to product news. This can’t be undone, but you can stop it while it sends."
	confirmLabel="Send now"
	onConfirm={send}
/>
<ConfirmDialog
	bind:open={stopOpen}
	title="Stop sending?"
	description="People who already got it keep it; nobody else will."
	confirmLabel="Stop"
	destructive
	onConfirm={stop}
/>
<ConfirmDialog
	bind:open={deleteOpen}
	title="Delete this draft?"
	description="The draft is removed for good."
	confirmLabel="Delete"
	destructive
	onConfirm={remove}
/>
