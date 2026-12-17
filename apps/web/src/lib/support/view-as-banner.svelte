<script lang="ts">
	import EyeIcon from '@lucide/svelte/icons/eye';
	import { Button } from '@texink/ui';

	import { session } from '../session.svelte.ts';

	// Shown on every page while an operator views this account.
	const until = $derived(
		session.viewAs
			? new Date(session.viewAs.until).toLocaleTimeString([], {
					hour: '2-digit',
					minute: '2-digit'
				})
			: ''
	);

	$effect(() => {
		if (!session.viewAs) return;
		const left = new Date(session.viewAs.until).getTime() - Date.now();
		const timer = setTimeout(() => void session.endView(), Math.max(0, left));
		return () => clearTimeout(timer);
	});
</script>

{#if session.viewAs}
	<div
		role="status"
		class="sticky top-0 z-50 flex items-center justify-center gap-3 bg-amber-400 px-4 py-1.5 text-sm text-amber-950"
	>
		<EyeIcon class="size-4 shrink-0" aria-hidden="true" />
		<span class="truncate">
			Viewing as <strong>{session.viewAs.name}</strong>, read-only, until {until}
		</span>
		<Button
			size="sm"
			variant="outline"
			class="h-7 border-amber-950/30 bg-transparent text-amber-950 hover:bg-amber-300"
			onclick={() => session.endView()}
		>
			Exit
		</Button>
	</div>
{/if}
