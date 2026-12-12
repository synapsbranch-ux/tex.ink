<script lang="ts">
	import '../app.css';

	import { page } from '$app/state';
	import {
		Alert,
		AlertDescription,
		AlertTitle,
		Button,
		ModeWatcher,
		Spinner,
		TooltipProvider
	} from '@texink/ui';
	import { onMount } from 'svelte';

	import AppHeader from '#lib/app-header.svelte';
	import SignIn from '#lib/sign-in.svelte';
	import { session } from '#lib/session.svelte.ts';

	let { children } = $props();

	/** Pages that work without a session. */
	const isPublic = $derived(page.url.pathname.startsWith('/auth/'));
	/** The editor fills the window and has its own header. */
	const isEditor = $derived(page.url.pathname.startsWith('/project/'));

	onMount(() => {
		void session.start();
	});
</script>

<ModeWatcher />
<TooltipProvider>
	{#if isPublic}
		{@render children()}
	{:else if session.status === 'loading'}
		<div class="flex min-h-screen items-center justify-center" aria-busy="true">
			<Spinner class="size-6" />
		</div>
	{:else if session.status === 'error'}
		<main class="mx-auto mt-24 max-w-md px-4">
			<Alert variant="destructive">
				<AlertTitle>TexInk could not start</AlertTitle>
				<AlertDescription>{session.error}</AlertDescription>
			</Alert>
			<Button class="mt-4" variant="outline" onclick={() => window.location.reload()}>
				Try again
			</Button>
		</main>
	{:else if session.status === 'signed-out'}
		<SignIn />
	{:else}
		<div class="flex min-h-dvh flex-col">
			{#if !isEditor}<AppHeader />{/if}
			<main class="flex-1">{@render children()}</main>
		</div>
	{/if}
</TooltipProvider>
