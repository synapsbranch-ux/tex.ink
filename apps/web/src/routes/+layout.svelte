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
	import NpsPrompt from '#lib/feedback/nps-prompt.svelte';
	import { notifications } from '#lib/notifications/center.svelte.ts';
	import SystemBanners from '#lib/notifications/system-banners.svelte';
	import SignIn from '#lib/sign-in.svelte';
	import HelpDialog from '#lib/support/help-dialog.svelte';
	import ViewAsBanner from '#lib/support/view-as-banner.svelte';
	import { features } from '#lib/features.svelte.ts';
	import { session } from '#lib/session.svelte.ts';

	let { children } = $props();

	/** Pages that work without a session. */
	const isPublic = $derived(/^\/(auth|email)\/|^\/status\/?$/.test(page.url.pathname));
	/** Invitation, share link and public pages: they say what they are before any sign-in. */
	const isGuest = $derived(/^\/(invite|join|view)\//.test(page.url.pathname));
	/** The editor and the public page fill the window and have their own header. */
	const isEditor = $derived(/^\/(project|view)\//.test(page.url.pathname));

	onMount(() => {
		void session.start();
	});

	// Notifications and banners follow the session.
	$effect(() => {
		if (session.status === 'signed-in') {
			notifications.start();
			void features.load();
		} else {
			notifications.stop();
			features.reset();
		}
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
	{:else if session.status === 'signed-out' && !isGuest}
		<SignIn />
	{:else}
		<div class="flex min-h-dvh flex-col">
			<ViewAsBanner />
			{#if session.status === 'signed-in' && !isEditor}<SystemBanners />{/if}
			{#if !isEditor && session.status === 'signed-in'}<AppHeader />{/if}
			<main class="flex-1">{@render children()}</main>
		</div>
		{#if session.status === 'signed-in' && !session.viewAs}<HelpDialog />{/if}
		{#if session.status === 'signed-in' && !session.viewAs && !isEditor && !isGuest}<NpsPrompt
			/>{/if}
	{/if}
</TooltipProvider>
