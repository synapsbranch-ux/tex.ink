<script lang="ts">
	import { Button } from '@texink/ui';

	import type { Workspace } from './workspace.svelte.ts';

	let { workspace }: { workspace: Workspace } = $props();

	// Short drops are normal (server restarts); only speak up after a few seconds.
	let showReconnecting = $state(false);
	$effect(() => {
		if (workspace.status !== 'reconnecting' && workspace.status !== 'connecting') {
			showReconnecting = false;
			return;
		}
		const timer = setTimeout(() => (showReconnecting = true), 3000);
		return () => clearTimeout(timer);
	});

	const viewer = $derived(workspace.status === 'connected' && workspace.readOnly);
</script>

{#if workspace.status === 'offline'}
	<div
		class="bg-amber-100 px-3 py-1.5 text-sm text-amber-900 dark:bg-amber-950 dark:text-amber-100"
		role="status"
	>
		You are offline. Your changes are kept on this device and sent when the connection is back.
	</div>
{:else if workspace.status === 'revoked'}
	<div class="bg-destructive/10 text-destructive px-3 py-1.5 text-sm" role="alert">
		You no longer have access to this project. {workspace.provider?.reason}
		<a href="/projects" class="underline">Back to projects</a>
	</div>
{:else if workspace.status === 'reload'}
	<div
		class="bg-destructive/10 text-destructive flex items-center gap-2 px-3 py-1.5 text-sm"
		role="alert"
	>
		This document needs to be reloaded.
		<Button size="sm" variant="outline" onclick={() => location.reload()}>Reload</Button>
	</div>
{:else if showReconnecting}
	<div
		class="bg-muted flex items-center gap-2 px-3 py-1.5 text-sm"
		role="status"
		data-testid="reconnecting"
	>
		Reconnecting… your edits are safe and will be sent when the connection is back.
		<Button size="sm" variant="ghost" onclick={() => workspace.provider?.reconnect()}>
			Retry now
		</Button>
	</div>
{:else if viewer}
	<div class="bg-muted px-3 py-1 text-xs" role="status">
		You can view this project but not edit it.
	</div>
{/if}
