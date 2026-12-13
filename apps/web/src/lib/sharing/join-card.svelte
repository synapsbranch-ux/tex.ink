<script lang="ts">
	import { goto } from '$app/navigation';
	import {
		Alert,
		AlertDescription,
		Button,
		Card,
		CardContent,
		CardDescription,
		CardHeader,
		CardTitle,
		Skeleton
	} from '@texink/ui';
	import type { Snippet } from 'svelte';

	import { message, session } from '#lib/session.svelte.ts';

	interface Props {
		/** Null while loading. */
		ready: boolean;
		/** Why the page cannot be used, such as an expired link. */
		problem: string | null;
		title: string;
		details: Snippet;
		joinLabel: string;
		/** Joins and returns the project id, or a path to open. */
		onJoin: () => Promise<string>;
	}

	let { ready, problem, title, details, joinLabel, onJoin }: Props = $props();

	let busy = $state(false);
	let error = $state<string | null>(null);

	async function join() {
		busy = true;
		error = null;
		try {
			const id = await onJoin();
			await goto(id.startsWith('/') ? id : `/project/${id}`);
		} catch (e) {
			error = message(e);
		} finally {
			busy = false;
		}
	}
</script>

<main class="flex min-h-[80dvh] items-center justify-center px-4 py-10">
	<Card class="w-full max-w-md" data-testid="join-card">
		{#if problem}
			<CardHeader>
				<CardTitle><h1>This link does not work</h1></CardTitle>
				<CardDescription>{problem}</CardDescription>
			</CardHeader>
			<CardContent>
				<Button variant="outline" href="/projects">Go to your projects</Button>
			</CardContent>
		{:else if !ready}
			<CardHeader>
				<Skeleton class="h-6 w-3/4" />
				<Skeleton class="mt-2 h-4 w-1/2" />
			</CardHeader>
		{:else}
			<CardHeader>
				<CardTitle><h1 class="leading-snug">{title}</h1></CardTitle>
				<CardDescription>{@render details()}</CardDescription>
			</CardHeader>
			<CardContent class="flex flex-col gap-3">
				{#if error}
					<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
				{/if}
				{#if session.status === 'signed-in'}
					<p class="text-muted-foreground text-sm">
						You are signed in as {session.me?.display_name}.
					</p>
					<div class="flex flex-wrap gap-2">
						<Button onclick={join} disabled={busy} data-testid="join-button">
							{busy ? 'Joining…' : joinLabel}
						</Button>
						<Button variant="ghost" href="/projects">Not now</Button>
					</div>
				{:else}
					<p class="text-muted-foreground text-sm">Sign in or create an account to continue.</p>
					<div class="flex flex-wrap gap-2">
						<Button onclick={() => session.signIn()}>Sign in</Button>
						<Button variant="outline" onclick={() => session.signIn(undefined, 'create')}>
							Create an account
						</Button>
					</div>
				{/if}
			</CardContent>
		{/if}
	</Card>
</main>
