<script lang="ts">
	import { resolve } from '$app/paths';
	import type { Schema } from '@texink/api-client';
	import { Alert, AlertDescription, Badge } from '@texink/ui';

	import { formatRelative } from './format.ts';
	import { message, session } from './session.svelte.ts';
	import { STATUS_LABEL, statusTone } from './support.ts';
	import Table from './table.svelte';

	/** One customer's conversations with support. */
	let { user }: { user: string } = $props();

	let list = $state<Schema<'Page_SupportTicket'> | null>(null);
	let error = $state<string | null>(null);

	$effect(() => {
		session.api
			.GET('/api/v1/admin/support/tickets', { params: { query: { user } } })
			.then(({ data }) => {
				list = data ?? null;
				error = null;
			})
			.catch((e) => (error = message(e)));
	});
</script>

{#if error}
	<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
{:else}
	<Table label="Conversations">
		<thead>
			<tr><th>#</th><th>Conversation</th><th>Status</th><th>Updated</th></tr>
		</thead>
		<tbody>
			{#each list?.items ?? [] as t (t.id)}
				<tr>
					<td class="text-muted-foreground font-mono text-xs">{t.number}</td>
					<td class="max-w-md">
						<a href={resolve('/support/[id]', { id: t.id })} class="font-medium hover:underline">
							{t.subject}
						</a>
						<p class="text-muted-foreground truncate text-xs">{t.preview}</p>
					</td>
					<td><Badge variant={statusTone(t.status)}>{STATUS_LABEL[t.status]}</Badge></td>
					<td class="text-muted-foreground whitespace-nowrap">{formatRelative(t.updated_at)}</td>
				</tr>
			{:else}
				<tr>
					<td colspan="4" class="text-muted-foreground py-6 text-center">
						{list ? 'No conversations with support.' : 'Loading…'}
					</td>
				</tr>
			{/each}
		</tbody>
	</Table>
{/if}
