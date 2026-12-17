<script lang="ts">
	import { Alert, AlertDescription, AlertTitle, Spinner } from '@texink/ui';
	import { onMount } from 'svelte';

	import { VIEW_AS_KEY } from '#lib/session.svelte.ts';

	// An operator opened the app as a customer from the admin console. The
	// token rides in the fragment, which no server sees; it is kept for this
	// tab only, and the address bar forgets it at once.
	let failed = $state(false);

	onMount(() => {
		const params = new URLSearchParams(window.location.hash.slice(1));
		const token = params.get('token') ?? '';
		const until = params.get('until') ?? '';
		history.replaceState(null, '', '/auth/view-as');
		if (!token.startsWith('tview_') || !(new Date(until).getTime() > Date.now())) {
			failed = true;
			return;
		}
		sessionStorage.setItem(
			VIEW_AS_KEY,
			JSON.stringify({ token, until, name: params.get('name') ?? 'this customer' })
		);
		window.location.replace('/projects');
	});
</script>

<main class="flex min-h-screen items-center justify-center px-4">
	{#if failed}
		<Alert variant="destructive" class="max-w-md">
			<AlertTitle>This view link does not work</AlertTitle>
			<AlertDescription>
				It is incomplete or has expired. Start a new view from the admin console.
			</AlertDescription>
		</Alert>
	{:else}
		<div class="text-muted-foreground flex items-center gap-2 text-sm" aria-busy="true">
			<Spinner class="size-4" />Opening the customer’s view…
		</div>
	{/if}
</main>
