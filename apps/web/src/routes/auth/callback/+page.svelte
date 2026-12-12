<script lang="ts">
	import { goto } from '$app/navigation';
	import { Alert, AlertDescription, AlertTitle, Button, Spinner } from '@texink/ui';
	import { onMount } from 'svelte';

	import { message, session } from '#lib/session.svelte.ts';

	let failure = $state<string | null>(null);

	onMount(async () => {
		try {
			const returnTo = await session.completeSignIn(new URL(window.location.href));
			await goto(returnTo, { replace: true });
		} catch (error) {
			failure = message(error);
		}
	});
</script>

<main class="flex min-h-screen items-center justify-center px-4">
	{#if failure}
		<div class="w-full max-w-md">
			<Alert variant="destructive">
				<AlertTitle>Sign-in did not complete</AlertTitle>
				<AlertDescription>{failure}</AlertDescription>
			</Alert>
			<Button class="mt-4" onclick={() => session.signIn('/projects')}>Try again</Button>
		</div>
	{:else}
		<div class="text-muted-foreground flex items-center gap-2 text-sm" aria-busy="true">
			<Spinner /> Signing you in…
		</div>
	{/if}
</main>
