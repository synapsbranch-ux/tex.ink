<script lang="ts">
	import type { Schema } from '@texink/api-client';

	import { formatDateTime } from './format.ts';
	import { describe } from './audit.ts';

	let {
		entries,
		empty = 'No admin actions yet.'
	}: { entries: Schema<'AuditEntry'>[]; empty?: string } = $props();
</script>

{#if entries.length === 0}
	<p class="text-muted-foreground text-sm">{empty}</p>
{:else}
	<ol class="space-y-2">
		{#each entries as e (e.id)}
			<li class="text-sm">
				<div>{describe(e)}</div>
				<div class="text-muted-foreground text-xs">
					{e.actor_email} · {formatDateTime(e.created_at)}
				</div>
			</li>
		{/each}
	</ol>
{/if}
