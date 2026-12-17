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
		Input,
		Label
	} from '@texink/ui';

	import { message, session } from '#lib/session.svelte.ts';

	let email = $state('');
	let busy = $state(false);
	let error = $state<string | null>(null);

	const matches = $derived(
		email.trim().toLowerCase() === (session.me?.email ?? '').trim().toLowerCase()
	);

	async function remove(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		error = null;
		try {
			await session.api.DELETE('/api/v1/me', { body: { confirm_email: email.trim() } });
			session.forget();
			await goto('/', { replace: true });
		} catch (e) {
			error = message(e);
		} finally {
			busy = false;
		}
	}
</script>

<svelte:head><title>Delete account · TexInk</title></svelte:head>

<Card class="border-destructive/50">
	<CardHeader>
		<CardTitle>Delete your account</CardTitle>
		<CardDescription>
			This deletes your TexInk account at once and for good: every project you own, with its files,
			history and comments, for all of its members. You leave the projects others shared with you,
			and your access tokens stop working. Download anything you want to keep first: <a
				href="/account/privacy"
				class="underline"
			>
				get a copy of your data
			</a>.
		</CardDescription>
	</CardHeader>
	<CardContent>
		<form class="grid max-w-md gap-4" onsubmit={remove}>
			<div class="grid gap-2">
				<Label for="confirm-email">Type your email, {session.me?.email}, to confirm</Label>
				<Input id="confirm-email" type="email" bind:value={email} autocomplete="off" required />
			</div>
			{#if error}
				<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
			{/if}
			<div>
				<Button type="submit" variant="destructive" disabled={busy || !matches}>
					Delete my account
				</Button>
			</div>
			<p class="text-muted-foreground text-xs">
				Your sign-in login itself is kept by the sign-in service; remove it from the Security page
				if you no longer want it.
			</p>
		</form>
	</CardContent>
</Card>
