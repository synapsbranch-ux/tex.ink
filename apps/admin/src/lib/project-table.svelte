<script lang="ts">
	import { resolve } from '$app/paths';
	import type { Schema } from '@texink/api-client';
	import { Badge } from '@texink/ui';

	import { formatBytes, formatRelative } from './format.ts';
	import Table from './table.svelte';

	let {
		projects,
		showOwner = true,
		empty = 'No projects.'
	}: { projects: Schema<'ProjectRow'>[]; showOwner?: boolean; empty?: string } = $props();
</script>

<Table label="Projects">
	<thead>
		<tr>
			<th>Project</th>
			{#if showOwner}<th>Owner</th>{/if}
			<th>Workspace</th>
			<th class="num">Members</th>
			<th class="num">Size</th>
			<th>Last activity</th>
			<th>State</th>
		</tr>
	</thead>
	<tbody>
		{#each projects as p (p.id)}
			<tr>
				<td class="max-w-64">
					<a
						href={resolve('/projects/[id]', { id: p.id })}
						class="block truncate font-medium hover:underline"
					>
						{p.name}
					</a>
				</td>
				{#if showOwner}
					<td class="max-w-56 truncate">
						<a href={resolve('/users/[id]', { id: p.owner_id })} class="hover:underline">
							{p.owner_email}
						</a>
					</td>
				{/if}
				<td class="text-muted-foreground max-w-40 truncate">
					{#if p.workspace_kind === 'team'}<a
							href={resolve('/teams/[id]', { id: p.workspace_id })}
							class="hover:underline"
						>
							{p.workspace_name}
						</a>{:else}Personal{/if}
				</td>
				<td class="num">{p.members}</td>
				<td class="num">{formatBytes(p.size_bytes)}</td>
				<td class="text-muted-foreground whitespace-nowrap">
					{formatRelative(p.last_activity_at)}
				</td>
				<td class="whitespace-nowrap">
					{#if p.open}<Badge variant="success">Open now</Badge>{/if}
					{#if p.state !== 'active'}<Badge variant="outline" class="capitalize">
							{p.state}
						</Badge>{/if}
				</td>
			</tr>
		{:else}
			<tr><td colspan="7" class="text-muted-foreground py-8 text-center">{empty}</td></tr>
		{/each}
	</tbody>
</Table>
