<script lang="ts">
	import { resolve } from '$app/paths';
	import type { Schema } from '@texink/api-client';

	/** Who paid, linked to their page in the console: the user for a
	 * personal workspace, the organization for a team. */
	let { payer }: { payer: Schema<'Payer'> } = $props();

	const label = $derived(payer.email ?? payer.workspace_name ?? payer.customer_id ?? 'Unknown');
	const href = $derived(
		payer.owner_id
			? resolve('/users/[id]', { id: payer.owner_id })
			: payer.workspace_kind === 'team' && payer.workspace_id
				? resolve('/teams/[id]', { id: payer.workspace_id })
				: null
	);
</script>

{#if href}
	<a {href} class="font-medium hover:underline">{label}</a>
{:else}
	<span class="font-medium">{label}</span>
{/if}
{#if payer.workspace_kind === 'team' && payer.workspace_name}
	<div class="text-muted-foreground text-xs">{payer.workspace_name}</div>
{/if}
