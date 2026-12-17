<script lang="ts">
	import LockIcon from '@lucide/svelte/icons/lock';
	import MailIcon from '@lucide/svelte/icons/mail';
	import PinIcon from '@lucide/svelte/icons/pin';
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
		Label,
		Skeleton,
		Tabs,
		TabsList,
		TabsTrigger,
		Textarea
	} from '@texink/ui';

	import BackLink from '#lib/back-link.svelte';
	import { CATEGORY_LABEL } from '#lib/crm.ts';
	import { formatDate, formatDateTime, formatRelative } from '#lib/format.ts';
	import PageHeader from '#lib/page-header.svelte';
	import { message, session } from '#lib/session.svelte.ts';
	import { PRIORITY_LABEL, STATUS_LABEL, statusTone } from '#lib/support.ts';
	import Select from '#lib/ui/select.svelte';
	import ViewAsButton from '#lib/view-as-button.svelte';

	const id = $derived(page.params.id ?? '');
	let detail = $state<Schema<'AdminSupportTicket'> | null>(null);
	let error = $state<string | null>(null);
	let mode = $state<'reply' | 'note'>('reply');
	let body = $state('');
	let busy = $state(false);
	let sendError = $state<string | null>(null);

	async function load() {
		try {
			const { data } = await session.api.GET('/api/v1/admin/support/tickets/{id}', {
				params: { path: { id } }
			});
			detail = data ?? null;
			error = null;
		} catch (e) {
			error = message(e);
		}
	}

	$effect(() => {
		void id;
		void load();
	});

	async function send(status?: 'closed') {
		busy = true;
		sendError = null;
		try {
			await session.api.POST('/api/v1/admin/support/tickets/{id}/messages', {
				params: { path: { id } },
				body: { body, internal: mode === 'note', status }
			});
			body = '';
			await load();
		} catch (e) {
			sendError = message(e);
		} finally {
			busy = false;
		}
	}

	async function change(input: Schema<'SupportTicketChange'>) {
		try {
			await session.api.PATCH('/api/v1/admin/support/tickets/{id}', {
				params: { path: { id } },
				body: input
			});
			await load();
		} catch (e) {
			error = message(e);
		}
	}

	const ticket = $derived(detail?.ticket);
	const me = $derived(session.me?.id ?? '');
	const context = $derived(
		Object.entries((detail?.context ?? {}) as Record<string, unknown>).filter(
			([, v]) => typeof v === 'string' || typeof v === 'number'
		) as [string, string | number][]
	);
	const CONTEXT_LABEL: Record<string, string> = {
		page: 'Page',
		project: 'Project',
		browser: 'Browser',
		screen: 'Screen',
		language: 'Language',
		timezone: 'Time zone'
	};
</script>

{#if error && !detail}
	<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
{:else if !detail || !ticket}
	<Skeleton class="mb-4 h-12 w-96" />
	<div class="grid gap-4 lg:grid-cols-3">
		<Skeleton class="h-96 lg:col-span-2" /><Skeleton class="h-96" />
	</div>
{:else}
	<PageHeader
		title={ticket.subject}
		description="#{ticket.number} · opened {formatDateTime(ticket.created_at)}"
	>
		{#snippet back()}<BackLink href={resolve('/support')} label="Support" />{/snippet}
		{#snippet actions()}
			<Badge variant={statusTone(ticket.status)}>{STATUS_LABEL[ticket.status]}</Badge>
			{#if ticket.status !== 'closed'}
				<Button variant="outline" size="sm" onclick={() => change({ status: 'closed' })}>
					Close
				</Button>
			{:else}
				<Button variant="outline" size="sm" onclick={() => change({ status: 'open' })}>
					Reopen
				</Button>
			{/if}
		{/snippet}
	</PageHeader>

	<div class="grid gap-4 lg:grid-cols-3">
		<div class="space-y-3 lg:col-span-2">
			<ol class="space-y-3" aria-label="Messages">
				{#each detail.messages as m (m.id)}
					<li
						class={[
							'rounded-lg border p-4 text-sm',
							m.kind === 'customer' && 'bg-card',
							m.kind === 'admin' && 'border-primary/25 bg-primary/5 ml-6',
							m.kind === 'internal' &&
								'ml-6 border-amber-300 bg-amber-50 dark:border-amber-800 dark:bg-amber-950/30'
						]}
					>
						<div class="mb-2 flex flex-wrap items-center gap-x-2 text-xs">
							<span class="font-medium">
								{#if m.kind === 'customer'}
									{ticket.name ?? ticket.email}
								{:else}
									{m.author_name ?? 'An operator'}
								{/if}
							</span>
							{#if m.kind === 'internal'}
								<span class="inline-flex items-center gap-1 text-amber-700 dark:text-amber-400">
									<LockIcon class="size-3" aria-hidden="true" />Internal note
								</span>
							{:else if m.kind === 'admin'}
								<span class="text-muted-foreground">answered</span>
							{/if}
							<span class="text-muted-foreground ml-auto" title={formatDateTime(m.created_at)}>
								{formatRelative(m.created_at)}
							</span>
						</div>
						<p class="leading-relaxed whitespace-pre-wrap">{m.body}</p>
					</li>
				{/each}
			</ol>

			<Card>
				<CardContent class="space-y-3 pt-4">
					<Tabs value={mode} onValueChange={(v) => (mode = v as 'reply' | 'note')}>
						<TabsList>
							<TabsTrigger value="reply">Reply to customer</TabsTrigger>
							<TabsTrigger value="note">Internal note</TabsTrigger>
						</TabsList>
					</Tabs>
					<Label for="composer" class="sr-only">
						{mode === 'reply' ? 'Reply' : 'Internal note'}
					</Label>
					<Textarea
						id="composer"
						bind:value={body}
						rows={6}
						maxlength={20000}
						class={mode === 'note' ? 'bg-amber-50/60 dark:bg-amber-950/20' : ''}
						placeholder={mode === 'reply'
							? `Write to ${ticket.name ?? ticket.email}…`
							: 'Only operators see this.'}
					/>
					{#if sendError}
						<Alert variant="destructive"><AlertDescription>{sendError}</AlertDescription></Alert>
					{/if}
					<div class="flex flex-wrap items-center justify-between gap-2">
						<p class="text-muted-foreground flex items-center gap-1.5 text-xs">
							{#if mode === 'reply'}
								<MailIcon class="size-3.5" aria-hidden="true" />
								Emailed to {ticket.email}{ticket.user_id ? ' and shown in their account' : ''}.
							{:else}
								<LockIcon class="size-3.5" aria-hidden="true" />Not sent to the customer.
							{/if}
						</p>
						<div class="flex gap-2">
							{#if mode === 'reply'}
								<Button
									variant="outline"
									size="sm"
									disabled={busy || !body.trim()}
									onclick={() => send('closed')}
								>
									Send and close
								</Button>
								<Button size="sm" disabled={busy || !body.trim()} onclick={() => send()}>
									Send
								</Button>
							{:else}
								<Button size="sm" disabled={busy || !body.trim()} onclick={() => send()}>
									Add note
								</Button>
							{/if}
						</div>
					</div>
				</CardContent>
			</Card>
		</div>

		<div class="space-y-4">
			<Card>
				<CardHeader><CardTitle class="text-base">Conversation</CardTitle></CardHeader>
				<CardContent class="space-y-3 text-sm">
					<div class="grid gap-1.5">
						<Label for="status">Status</Label>
						<Select
							id="status"
							value={ticket.status}
							onchange={(e) => change({ status: e.currentTarget.value })}
						>
							{#each Object.entries(STATUS_LABEL) as [value, label] (value)}
								<option {value}>{label}</option>
							{/each}
						</Select>
					</div>
					<div class="grid gap-1.5">
						<Label for="priority">Priority</Label>
						<Select
							id="priority"
							value={ticket.priority}
							onchange={(e) => change({ priority: e.currentTarget.value })}
						>
							{#each Object.entries(PRIORITY_LABEL) as [value, label] (value)}
								<option {value}>{label}</option>
							{/each}
						</Select>
					</div>
					<div class="grid gap-1.5">
						<Label for="category">Kind</Label>
						<Select
							id="category"
							value={ticket.category}
							onchange={(e) => change({ category: e.currentTarget.value })}
						>
							{#each Object.entries(CATEGORY_LABEL) as [value, label] (value)}
								<option {value}>{label}</option>
							{/each}
						</Select>
					</div>
					<div class="grid gap-1.5">
						<Label for="assignee">Assignee</Label>
						<Select
							id="assignee"
							value={ticket.assignee_id ?? ''}
							onchange={(e) =>
								e.currentTarget.value
									? change({ assignee_id: e.currentTarget.value })
									: change({ unassign: true })}
						>
							<option value="">Nobody</option>
							<option value={me}>Me ({session.me?.email})</option>
							{#if ticket.assignee_id && ticket.assignee_id !== me}
								<option value={ticket.assignee_id}>{ticket.assignee_email}</option>
							{/if}
						</Select>
					</div>
					<p class="text-muted-foreground text-xs">
						{ticket.channel === 'email' ? 'Came by email.' : 'Sent from the app’s Help button.'}
					</p>
				</CardContent>
			</Card>

			{#if detail.customer}
				{@const c = detail.customer}
				<Card>
					<CardHeader><CardTitle class="text-base">Customer</CardTitle></CardHeader>
					<CardContent class="space-y-3 text-sm">
						<div>
							<a
								href={resolve('/users/[id]', { id: c.user_id })}
								class="font-medium hover:underline"
							>
								{c.display_name || c.email}
							</a>
							<p class="text-muted-foreground text-xs">{c.email}</p>
							<p class="text-muted-foreground text-xs">
								Joined {formatDate(c.joined_at)}{c.banned ? ' · banned' : ''}
							</p>
						</div>
						<div class="flex flex-wrap gap-2">
							<Button
								variant="outline"
								size="sm"
								href={`${resolve('/users/[id]', { id: c.user_id })}?tab=billing`}
							>
								Billing
							</Button>
							<ViewAsButton user={c.user_id} name={c.display_name || c.email} />
						</div>
						{#each c.pinned_notes as n (n.id)}
							<p
								class="rounded-md border border-amber-300 bg-amber-50 p-2 text-xs whitespace-pre-wrap dark:border-amber-800 dark:bg-amber-950/30"
							>
								<PinIcon class="mr-1 inline size-3" aria-label="Pinned note" />{n.body}
							</p>
						{/each}
						{#if c.other_tickets.length}
							<div>
								<p class="text-muted-foreground mb-1 text-xs">Other conversations</p>
								<ul class="space-y-1">
									{#each c.other_tickets as t (t.id)}
										<li class="flex items-center gap-2">
											<a
												href={resolve('/support/[id]', { id: t.id })}
												class="truncate hover:underline"
											>
												#{t.number}
												{t.subject}
											</a>
											<span class="text-muted-foreground ml-auto shrink-0 text-xs">
												{STATUS_LABEL[t.status]}
											</span>
										</li>
									{/each}
								</ul>
							</div>
						{/if}
					</CardContent>
				</Card>
			{:else}
				<Card>
					<CardHeader><CardTitle class="text-base">Customer</CardTitle></CardHeader>
					<CardContent class="text-sm">
						<p class="font-medium">{ticket.name ?? ticket.email}</p>
						<p class="text-muted-foreground text-xs">
							{ticket.email} · no TexInk account with this address
						</p>
					</CardContent>
				</Card>
			{/if}

			{#if context.length}
				<Card>
					<CardHeader><CardTitle class="text-base">When they asked</CardTitle></CardHeader>
					<CardContent>
						<dl class="space-y-1.5 text-sm">
							{#each context as [key, value] (key)}
								<div class="flex justify-between gap-3">
									<dt class="text-muted-foreground shrink-0">{CONTEXT_LABEL[key] ?? key}</dt>
									<dd class="truncate text-right" title={String(value)}>{value}</dd>
								</div>
							{/each}
						</dl>
					</CardContent>
				</Card>
			{/if}
		</div>
	</div>
{/if}
