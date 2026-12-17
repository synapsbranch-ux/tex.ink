<script lang="ts">
	import { resolve } from '$app/paths';
	import type { Schema } from '@texink/api-client';
	import {
		Alert,
		AlertDescription,
		Badge,
		Button,
		Dialog,
		DialogContent,
		DialogDescription,
		DialogFooter,
		DialogHeader,
		DialogTitle,
		Input,
		Label,
		Switch,
		Textarea
	} from '@texink/ui';

	import { formatBytes, formatDate, formatNumber, formatRelative } from '#lib/format.ts';
	import { daysUntil, PRIVACY_STATUS_LABEL } from '#lib/ops.ts';
	import PageHeader from '#lib/page-header.svelte';
	import Pager from '#lib/pager.svelte';
	import { message, session } from '#lib/session.svelte.ts';
	import StatTile from '#lib/stat-tile.svelte';
	import Table from '#lib/table.svelte';
	import Select from '#lib/ui/select.svelte';

	type Request = Schema<'PrivacyRequest'>;

	let data = $state<Schema<'PrivacyList'> | null>(null);
	let error = $state<string | null>(null);
	let openOnly = $state(true);
	let page = $state(1);

	let email = $state('');
	let kind = $state('deletion');
	let note = $state('');
	let busy = $state(false);

	let erasing = $state<Request | null>(null);
	let eraseOpen = $state(false);
	let confirmEmail = $state('');
	let eraseError = $state<string | null>(null);

	async function load() {
		const { data: d } = await session.api.GET('/api/v1/admin/privacy', {
			params: { query: { open: openOnly, page } }
		});
		data = d ?? null;
	}

	$effect(() => {
		void openOnly;
		void page;
		load().catch((e) => (error = message(e)));
	});

	async function create(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		error = null;
		try {
			await session.api.POST('/api/v1/admin/privacy', { body: { email, kind, note } });
			email = '';
			note = '';
			await load();
		} catch (e) {
			error = message(e);
		} finally {
			busy = false;
		}
	}

	async function act(r: Request, action: 'cancel' | 'retry') {
		error = null;
		try {
			if (action === 'cancel') {
				await session.api.POST('/api/v1/admin/privacy/{id}/cancel', {
					params: { path: { id: r.id } }
				});
			} else {
				await session.api.POST('/api/v1/admin/privacy/{id}/retry', {
					params: { path: { id: r.id } }
				});
			}
			await load();
		} catch (e) {
			error = message(e);
		}
	}

	function startErase(r: Request) {
		erasing = r;
		confirmEmail = '';
		eraseError = null;
		eraseOpen = true;
	}

	async function erase(event: SubmitEvent) {
		event.preventDefault();
		if (!erasing) return;
		busy = true;
		eraseError = null;
		try {
			await session.api.POST('/api/v1/admin/privacy/{id}/erase', {
				params: { path: { id: erasing.id } },
				body: { confirm_email: confirmEmail }
			});
			eraseOpen = false;
			await load();
		} catch (e) {
			eraseError = message(e);
		} finally {
			busy = false;
		}
	}

	async function download(r: Request) {
		error = null;
		try {
			const res = await session.authedFetch(`/api/v1/admin/privacy/${r.id}/download`);
			if (!res.ok) throw new Error('The archive is no longer available.');
			const url = URL.createObjectURL(await res.blob());
			const a = document.createElement('a');
			a.href = url;
			a.download = `texink-data-${r.email}.zip`;
			a.click();
			URL.revokeObjectURL(url);
		} catch (e) {
			error = message(e);
		}
	}

	const isOpen = (r: Request) => ['open', 'processing', 'failed'].includes(r.status);
	const statusTone = (s: string) =>
		s === 'done' ? 'secondary' : s === 'failed' ? 'destructive' : 'outline';
</script>

<PageHeader
	title="Privacy requests"
	description="Copies of personal data and account erasures (GDPR). The law gives 30 days to answer; exports asked in the app are built and emailed automatically."
/>

{#if error}<Alert variant="destructive" class="mb-3">
		<AlertDescription>{error}</AlertDescription>
	</Alert>{/if}

{#if data}
	<div class="mb-4 grid grid-cols-2 gap-3 md:grid-cols-4">
		<StatTile label="To answer" value={formatNumber(data.open)} />
		<StatTile
			label="Past the deadline"
			value={formatNumber(data.overdue)}
			tone={data.overdue > 0 ? 'warning' : 'default'}
			hint="30 days after the request"
		/>
	</div>
{/if}

<div class="grid items-start gap-4 lg:grid-cols-[1fr_20rem]">
	<div class="grid gap-3">
		<div class="flex items-center gap-2">
			<Switch id="open-only" bind:checked={() => openOnly, (v) => ((openOnly = v), (page = 1))} />
			<Label for="open-only">Only requests still to answer</Label>
		</div>
		<Table label="Privacy requests">
			<thead>
				<tr>
					<th>Person</th>
					<th>Asked for</th>
					<th>From</th>
					<th>State</th>
					<th>Deadline</th>
					<th></th>
				</tr>
			</thead>
			<tbody>
				{#each data?.requests.items ?? [] as r (r.id)}
					{@const left = daysUntil(r.due_at)}
					<tr>
						<td class="max-w-56">
							<div class="truncate">
								{#if r.user_id}<a
										href={resolve('/users/[id]', { id: r.user_id })}
										class="hover:underline"
									>
										{r.email}
									</a>{:else}{r.email}{/if}
							</div>
							{#if r.note}<div class="text-muted-foreground truncate text-xs">{r.note}</div>{/if}
						</td>
						<td>{r.kind === 'export' ? 'Copy of data' : 'Erasure'}</td>
						<td class="text-muted-foreground">
							{r.source === 'admin' ? 'Entered here' : 'In the app'} · {formatRelative(
								r.created_at
							)}
						</td>
						<td>
							<Badge variant={statusTone(r.status)}>
								{PRIVACY_STATUS_LABEL[r.status] ?? r.status}
							</Badge>
							{#if r.size_bytes}<span class="text-muted-foreground ml-1 text-xs">
									{formatBytes(r.size_bytes)}
								</span>{/if}
						</td>
						<td>
							{#if isOpen(r)}
								<span
									class={left < 0 ? 'text-destructive font-medium' : left < 7 ? 'text-warning' : ''}
								>
									{left < 0 ? `${-left} days late` : `${left} days left`}
								</span>
							{:else}
								<span class="text-muted-foreground">
									{r.completed_at ? formatDate(r.completed_at) : '–'}
								</span>
							{/if}
						</td>
						<td class="text-right whitespace-nowrap">
							{#if r.kind === 'deletion' && (r.status === 'open' || r.status === 'failed')}
								<Button size="sm" variant="destructive" onclick={() => startErase(r)}>Erase</Button>
							{/if}
							{#if r.kind === 'export' && r.status === 'failed'}
								<Button size="sm" variant="secondary" onclick={() => act(r, 'retry')}>
									Build again
								</Button>
							{/if}
							{#if r.kind === 'export' && r.status === 'done' && r.expires_at && daysUntil(r.expires_at) >= 0}
								<Button size="sm" variant="secondary" onclick={() => download(r)}>Download</Button>
							{/if}
							{#if r.status === 'open' || r.status === 'failed'}
								<Button size="sm" variant="ghost" onclick={() => act(r, 'cancel')}>Cancel</Button>
							{/if}
						</td>
					</tr>
				{:else}
					<tr>
						<td colspan="6" class="text-muted-foreground">
							No request{openOnly ? ' to answer' : ''}.
						</td>
					</tr>
				{/each}
			</tbody>
		</Table>
		{#if data}<Pager total={data.requests.total} {page} onPage={(p) => (page = p)} />{/if}
	</div>

	<form class="bg-card grid gap-3 rounded-lg border p-4" onsubmit={create}>
		<h2 class="text-sm font-medium">Enter a request</h2>
		<p class="text-muted-foreground text-xs">
			For a request received by email or letter. Check who is asking before you act on it.
		</p>
		<div class="grid gap-1.5">
			<Label for="privacy-email">Email address of the account</Label>
			<Input id="privacy-email" type="email" required bind:value={email} />
		</div>
		<div class="grid gap-1.5">
			<Label for="privacy-kind">They ask for</Label>
			<Select id="privacy-kind" bind:value={kind}>
				<option value="deletion">Erasure of their account</option>
				<option value="export">A copy of their data</option>
			</Select>
		</div>
		<div class="grid gap-1.5">
			<Label for="privacy-note">Note</Label>
			<Textarea id="privacy-note" rows={2} placeholder="Received by email on…" bind:value={note} />
		</div>
		<Button type="submit" disabled={busy}>Add request</Button>
	</form>
</div>

<Dialog bind:open={eraseOpen}>
	<DialogContent>
		<form class="grid gap-4" onsubmit={erase}>
			<DialogHeader>
				<DialogTitle>Erase this account?</DialogTitle>
				<DialogDescription>
					The account, the projects it owns and their files are deleted for good. Projects shared
					with it stay with their owners. Type <strong>{erasing?.email}</strong> to confirm.
				</DialogDescription>
			</DialogHeader>
			<Input aria-label="Email address" bind:value={confirmEmail} autocomplete="off" />
			{#if eraseError}<Alert variant="destructive">
					<AlertDescription>{eraseError}</AlertDescription>
				</Alert>{/if}
			<DialogFooter>
				<Button type="button" variant="outline" onclick={() => (eraseOpen = false)}>Keep it</Button>
				<Button type="submit" variant="destructive" disabled={busy}>Erase for good</Button>
			</DialogFooter>
		</form>
	</DialogContent>
</Dialog>
