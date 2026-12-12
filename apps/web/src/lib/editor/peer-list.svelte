<script lang="ts">
	import { follow } from '@texink/collab-client';

	import type { Workspace } from './workspace.svelte.ts';

	let { workspace }: { workspace: Workspace } = $props();

	let following = $state<number | null>(null);
	let stop: (() => void) | null = null;

	/** One avatar per person, even with several tabs open. */
	const key = (p: { user: { id?: string }; clientId: number }) => p.user.id ?? String(p.clientId);
	const people = $derived(
		workspace.peers.filter((p, i, all) => all.findIndex((q) => key(q) === key(p)) === i)
	);

	function toggle(clientId: number) {
		stop?.();
		stop = null;
		if (following === clientId || !workspace.provider) {
			following = null;
			return;
		}
		following = clientId;
		stop = follow(workspace.provider, clientId, (target) => {
			if (!target) {
				following = null;
				return;
			}
			if (target.cursor !== null) workspace.revealIndex(target.file, target.cursor);
			else workspace.open(target.file);
		});
	}

	$effect(() => () => stop?.());

	const initials = (name: string) =>
		name
			.split(/\s+/)
			.map((w) => w[0] ?? '')
			.join('')
			.slice(0, 2)
			.toUpperCase();
</script>

<div class="flex -space-x-1.5" aria-label="People in this project" data-testid="peers">
	{#each people.slice(0, 6) as peer (peer.clientId)}
		<button
			class={[
				'border-background flex size-7 items-center justify-center rounded-full border-2 text-[11px] font-semibold text-white',
				following === peer.clientId && 'ring-primary ring-2'
			]}
			style:background-color={peer.user.color}
			title={following === peer.clientId
				? `Stop following ${peer.user.name}`
				: `Follow ${peer.user.name}`}
			aria-pressed={following === peer.clientId}
			onclick={() => toggle(peer.clientId)}
		>
			{initials(peer.user.name)}
		</button>
	{/each}
	{#if people.length > 6}
		<span class="bg-muted flex size-7 items-center justify-center rounded-full text-[11px]">
			+{people.length - 6}
		</span>
	{/if}
</div>
