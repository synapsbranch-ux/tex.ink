<script lang="ts">
	import { page } from '$app/state';
	import { createApiClient, type Schema } from '@texink/api-client';
	import {
		Alert,
		AlertDescription,
		Button,
		Card,
		CardContent,
		CardDescription,
		CardHeader,
		CardTitle,
		Spinner
	} from '@texink/ui';

	import EmailChoices from '#lib/account/email-choices.svelte';
	import { message } from '#lib/session.svelte.ts';

	// Reached from the link at the bottom of an email: no sign-in needed,
	// the token in the address stands for the person.

	const api = createApiClient();
	const token = $derived(page.params.token ?? '');
	let prefs = $state<Schema<'LinkPreferences'> | null>(null);
	let error = $state<string | null>(null);
	let saved = $state(false);
	let missing = $state(false);

	$effect(() => {
		api
			.GET('/api/v1/email/preferences/{token}', { params: { path: { token } } })
			.then(({ data }) => (prefs = data ?? null))
			.catch(() => (missing = true));
	});

	async function change(body: Schema<'EmailPreferencesChange'>) {
		error = null;
		saved = false;
		try {
			const { data } = await api.PUT('/api/v1/email/preferences/{token}', {
				params: { path: { token } },
				body
			});
			if (data) prefs = data;
			saved = true;
		} catch (e) {
			error = message(e);
		}
	}
</script>

<svelte:head>
	<title>Email preferences · TexInk</title>
	<meta name="robots" content="noindex" />
</svelte:head>

<main class="mx-auto flex min-h-screen max-w-md flex-col justify-center gap-6 px-4 py-12">
	<a href="/" class="flex items-center gap-2 self-center font-semibold">
		<img src="/favicon.svg" alt="" class="size-6" /> TexInk
	</a>
	<Card>
		<CardHeader>
			<CardTitle><h1>Email preferences</h1></CardTitle>
			<CardDescription>
				{#if prefs}For {prefs.email}.{:else if missing}This link is not valid any more.{/if}
			</CardDescription>
		</CardHeader>
		<CardContent class="grid gap-4">
			{#if prefs}
				<EmailChoices
					productNews={prefs.product_news}
					tips={prefs.tips}
					onChange={(field, value) => change({ [field]: value })}
				/>
				{#if prefs.product_news || prefs.tips}
					<Button
						variant="outline"
						onclick={() => change({ product_news: false, tips: false })}
						data-testid="unsubscribe-all"
					>
						Unsubscribe from all of these
					</Button>
				{/if}
				<p class="text-muted-foreground h-4 text-xs" role="status">
					{saved ? 'Saved. Thank you for letting us know.' : ''}
				</p>
			{:else if missing}
				<p class="text-sm">
					You can change your email choices in your account under Notifications.
				</p>
				<Button href="/account/notifications">Open my account</Button>
			{:else}
				<Spinner class="size-5" />
			{/if}
			{#if error}<Alert variant="destructive">
					<AlertDescription>{error}</AlertDescription>
				</Alert>{/if}
		</CardContent>
	</Card>
</main>
