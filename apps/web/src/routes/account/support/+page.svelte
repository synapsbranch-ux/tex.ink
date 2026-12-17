<script lang="ts">
	import LifeBuoyIcon from '@lucide/svelte/icons/life-buoy';
	import type { Schema } from '@texink/api-client';
	import { Alert, AlertDescription, Badge, Button, Card, CardContent, Skeleton } from '@texink/ui';

	import { formatRelative } from '#lib/format.ts';
	import { message, session } from '#lib/session.svelte.ts';
	import { help } from '#lib/support/help.svelte.ts';

	// The person's questions to support and our answers.

	let list = $state<Schema<'MySupportTickets'> | null>(null);
	let error = $state<string | null>(null);

	const STATUS: Record<string, string> = {
		open: 'Waiting for us',
		pending: 'Answered',
		closed: 'Closed'
	};

	$effect(() => {
		void help.open;
		session.api
			.GET('/api/v1/me/support/tickets')
			.then(({ data }) => {
				list = data ?? null;
				error = null;
			})
			.catch((e) => (error = message(e)));
	});
</script>

<svelte:head><title>Support · TexInk</title></svelte:head>

<div class="grid gap-4">
	<div class="flex flex-wrap items-start justify-between gap-3">
		<div>
			<h2 class="text-lg font-semibold">Support</h2>
			<p class="text-muted-foreground text-sm">
				Your questions to TexInk. We answer here and by email at {session.me?.email}.
			</p>
		</div>
		{#if !session.viewAs}
			<Button size="sm" onclick={() => (help.open = true)}>Ask a question</Button>
		{/if}
	</div>

	{#if error}
		<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
	{/if}

	{#if !list}
		<Skeleton class="h-40" />
	{:else if list.tickets.length === 0}
		<Card>
			<CardContent class="flex flex-col items-center gap-2 py-10 text-center">
				<LifeBuoyIcon class="text-muted-foreground size-8" />
				<p class="text-sm font-medium">No questions yet</p>
				<p class="text-muted-foreground max-w-sm text-sm">
					Something not working, or not clear? Ask, and a person answers, usually within a day.
				</p>
			</CardContent>
		</Card>
	{:else}
		<ul class="divide-y rounded-lg border" aria-label="Conversations">
			{#each list.tickets as t (t.id)}
				<li>
					<a href="/account/support/{t.id}" class="hover:bg-accent/50 flex items-start gap-3 p-4">
						<div class="min-w-0 flex-1">
							<p class="flex items-center gap-2 text-sm font-medium">
								<span class="truncate">{t.subject}</span>
								{#if t.unread}<Badge>New answer</Badge>{/if}
							</p>
							<p class="text-muted-foreground truncate text-sm">{t.preview}</p>
						</div>
						<div class="shrink-0 text-right text-xs">
							<Badge variant={t.status === 'closed' ? 'outline' : 'secondary'}>
								{STATUS[t.status] ?? t.status}
							</Badge>
							<p class="text-muted-foreground mt-1">#{t.number} · {formatRelative(t.updated_at)}</p>
						</div>
					</a>
				</li>
			{/each}
		</ul>
	{/if}
</div>
