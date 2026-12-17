<script lang="ts">
	import ArrowLeftIcon from '@lucide/svelte/icons/arrow-left';
	import { page } from '$app/state';
	import type { Schema } from '@texink/api-client';
	import { Alert, AlertDescription, Badge, Button, Label, Skeleton, Textarea } from '@texink/ui';

	import { formatRelative } from '#lib/format.ts';
	import { message, session } from '#lib/session.svelte.ts';

	// One conversation with support, and a reply box.

	const id = $derived(page.params.id ?? '');
	let detail = $state<Schema<'MySupportTicket'> | null>(null);
	let error = $state<string | null>(null);
	let body = $state('');
	let busy = $state(false);

	const STATUS: Record<string, string> = {
		open: 'Waiting for us',
		pending: 'Answered',
		closed: 'Closed'
	};

	async function load() {
		try {
			const { data } = await session.api.GET('/api/v1/me/support/tickets/{id}', {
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

	async function reply(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		error = null;
		try {
			await session.api.POST('/api/v1/me/support/tickets/{id}/messages', {
				params: { path: { id } },
				body: { body }
			});
			body = '';
			await load();
		} catch (e) {
			error = message(e);
		} finally {
			busy = false;
		}
	}
</script>

<svelte:head><title>{detail?.ticket.subject ?? 'Support'} · TexInk</title></svelte:head>

<div class="grid gap-4">
	<a
		href="/account/support"
		class="text-muted-foreground hover:text-foreground flex w-fit items-center gap-1 text-sm"
	>
		<ArrowLeftIcon class="size-4" />Support
	</a>
	{#if error && !detail}
		<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
	{:else if !detail}
		<Skeleton class="h-60" />
	{:else}
		{@const t = detail.ticket}
		<div class="flex flex-wrap items-start justify-between gap-2">
			<div>
				<h2 class="text-lg font-semibold">{t.subject}</h2>
				<p class="text-muted-foreground text-sm">
					#{t.number} · started {formatRelative(t.created_at)}
				</p>
			</div>
			<Badge variant={t.status === 'closed' ? 'outline' : 'secondary'}>{STATUS[t.status]}</Badge>
		</div>

		<ol class="grid gap-3" aria-label="Messages">
			{#each detail.messages as m (m.id)}
				<li
					class={[
						'rounded-lg border p-4 text-sm',
						m.kind === 'admin' ? 'border-primary/25 bg-primary/5 mr-6' : 'bg-card ml-6'
					]}
				>
					<div class="mb-1.5 flex items-center gap-2 text-xs">
						<span class="font-medium">{m.kind === 'admin' ? m.author_name : 'You'}</span>
						<span class="text-muted-foreground ml-auto">{formatRelative(m.created_at)}</span>
					</div>
					<p class="leading-relaxed whitespace-pre-wrap">{m.body}</p>
				</li>
			{/each}
		</ol>

		{#if !session.viewAs}
			<form onsubmit={reply} class="grid gap-2">
				<Label for="reply">{t.status === 'closed' ? 'Write again' : 'Reply'}</Label>
				<Textarea id="reply" bind:value={body} rows={4} maxlength={20000} required />
				{#if error}
					<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
				{/if}
				<div class="flex items-center justify-between gap-2">
					<p class="text-muted-foreground text-xs">
						{t.status === 'closed'
							? 'Writing again reopens the conversation.'
							: 'You can also answer our email.'}
					</p>
					<Button type="submit" size="sm" disabled={busy || !body.trim()}>Send</Button>
				</div>
			</form>
		{/if}
	{/if}
</div>
