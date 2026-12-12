<script lang="ts">
	import type { Schema } from '@texink/api-client';
	import {
		Alert,
		AlertDescription,
		Button,
		Card,
		CardContent,
		CardDescription,
		CardHeader,
		CardTitle
	} from '@texink/ui';
	import { page } from '$app/state';

	import GithubMark from '#lib/icons/github-mark.svelte';
	import { message, session } from '#lib/session.svelte.ts';

	// Connected services. GitHub connects through the TexInk GitHub App.

	let github = $state<Schema<'GitHubAccount'> | null>(null);
	let error = $state<string | null>(null);
	let busy = $state(false);

	const NOTICES: Record<string, string> = {
		connected: 'GitHub is connected.',
		installed: 'The TexInk app is installed. Connect GitHub if you have not yet.',
		expired: 'That GitHub sign-in expired. Try again.',
		error: 'GitHub could not be connected. Try again.'
	};
	const notice = $derived(NOTICES[page.url.searchParams.get('github') ?? ''] ?? null);

	async function load() {
		try {
			const { data } = await session.api.GET('/api/v1/me/github');
			github = data ?? null;
		} catch (e) {
			error = message(e);
		}
	}

	$effect(() => {
		void load();
	});

	async function connect(install: boolean) {
		busy = true;
		try {
			const { data } = await session.api.POST('/api/v1/me/github/connect', {
				body: { return_to: '/account/integrations', install }
			});
			if (data) window.location.assign(data.url);
		} catch (e) {
			error = message(e);
			busy = false;
		}
	}

	async function disconnect() {
		busy = true;
		try {
			await session.api.DELETE('/api/v1/me/github');
			await load();
		} catch (e) {
			error = message(e);
		} finally {
			busy = false;
		}
	}
</script>

<svelte:head><title>Integrations · TexInk</title></svelte:head>

<div class="flex flex-col gap-4">
	{#if notice}
		<Alert><AlertDescription>{notice}</AlertDescription></Alert>
	{/if}
	{#if error}
		<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
	{/if}
	<Card>
		<CardHeader>
			<CardTitle class="flex items-center gap-2"><GithubMark class="size-5" /> GitHub</CardTitle>
			<CardDescription>
				Link projects to repositories: push your writing as commits and pull changes made elsewhere.
				Your GitHub tokens are stored encrypted.
			</CardDescription>
		</CardHeader>
		<CardContent class="flex flex-col gap-3" data-testid="github-integration">
			{#if !github}
				<p class="text-muted-foreground text-sm">Loading…</p>
			{:else if !github.available}
				<p class="text-muted-foreground text-sm">GitHub sync is not set up on this server.</p>
			{:else if github.connected}
				<p class="text-sm">
					Connected as <span class="font-medium">{github.login}</span>{#if github.name}
						({github.name}){/if}.
				</p>
				<div class="flex flex-wrap gap-2">
					<Button variant="outline" size="sm" disabled={busy} onclick={() => connect(true)}>
						Choose repositories
					</Button>
					<Button variant="ghost" size="sm" disabled={busy} onclick={disconnect}>Disconnect</Button>
				</div>
			{:else}
				<div class="flex flex-wrap gap-2">
					<Button size="sm" disabled={busy} onclick={() => connect(false)}>
						<GithubMark /> Connect GitHub
					</Button>
					<Button variant="outline" size="sm" disabled={busy} onclick={() => connect(true)}>
						Install the TexInk app
					</Button>
				</div>
			{/if}
		</CardContent>
	</Card>
</div>
