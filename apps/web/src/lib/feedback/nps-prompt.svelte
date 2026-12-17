<script lang="ts">
	import XIcon from '@lucide/svelte/icons/x';
	import { Button, cn, Textarea } from '@texink/ui';

	import { session } from '../session.svelte.ts';

	// The "would you recommend us" question: asked once an account is two
	// weeks old, then at most every 90 days. Closing it counts as an answer.

	let ask = $state(false);
	let score = $state<number | null>(null);
	let comment = $state('');
	let done = $state(false);
	let busy = $state(false);

	$effect(() => {
		session.api
			.GET('/api/v1/me/nps')
			.then(({ data }) => (ask = data?.ask ?? false))
			.catch(() => undefined);
	});

	async function answer(withScore: boolean) {
		busy = true;
		try {
			await session.api.POST('/api/v1/me/nps', {
				body: withScore ? { score, comment: comment.trim() || null } : {}
			});
		} catch {
			// Not worth an error for a survey: it comes back later.
		}
		busy = false;
		if (withScore) {
			done = true;
			setTimeout(() => (ask = false), 2500);
		} else ask = false;
	}

	const followUp = $derived(
		score === null
			? ''
			: score >= 9
				? 'What do you like most?'
				: score >= 7
					? 'What would make it a 10?'
					: 'What should we fix first?'
	);
</script>

{#if ask}
	<section
		class="bg-card fixed right-4 bottom-4 left-4 z-40 rounded-lg border p-4 shadow-lg sm:left-auto sm:w-[26rem]"
		aria-labelledby="nps-title"
		data-testid="nps-prompt"
	>
		<button
			type="button"
			class="text-muted-foreground hover:text-foreground absolute top-2 right-2 rounded p-1"
			aria-label="Close"
			onclick={() => answer(false)}
		>
			<XIcon class="size-4" />
		</button>
		{#if done}
			<p id="nps-title" class="pr-6 text-sm font-medium">Thank you! It really helps.</p>
		{:else}
			<h2 id="nps-title" class="pr-6 text-sm font-medium">
				How likely are you to recommend TexInk to a friend or colleague?
			</h2>
			<div class="mt-3 grid grid-cols-11 gap-1" role="radiogroup" aria-label="Score from 0 to 10">
				{#each Array(11) as _, i (i)}
					<button
						type="button"
						role="radio"
						aria-checked={score === i}
						class={cn(
							'hover:bg-muted h-8 rounded border text-xs font-medium tabular-nums',
							score === i && 'bg-primary text-primary-foreground border-primary hover:bg-primary'
						)}
						onclick={() => (score = i)}
					>
						{i}
					</button>
				{/each}
			</div>
			<div class="text-muted-foreground mt-1 flex justify-between text-[11px]">
				<span>Not likely</span><span>Very likely</span>
			</div>
			{#if score !== null}
				<label for="nps-comment" class="mt-3 block text-sm">{followUp} (optional)</label>
				<Textarea id="nps-comment" rows={2} maxlength={2000} class="mt-1" bind:value={comment} />
				<div class="mt-3 flex justify-end">
					<Button size="sm" disabled={busy} onclick={() => answer(true)}>Send</Button>
				</div>
			{/if}
		{/if}
	</section>
{/if}
