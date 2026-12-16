<script lang="ts">
	import BuildingIcon from '@lucide/svelte/icons/building-2';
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

	import { message, session } from './session.svelte';

	// Company sign-in: the address's domain tells which organization's own
	// login (SAML or OIDC, connected by a team admin) to open.
	let company = $state(false);
	let email = $state('');
	let busy = $state(false);
	let problem = $state<string | null>(null);

	async function companySignIn(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		problem = null;
		try {
			await session.start();
			const { data, response } = await session.api.GET('/api/v1/sso/discover', {
				params: { query: { email: email.trim() } }
			});
			if (!data || response.status === 404) throw new Error('not found');
			await session.signIn(undefined, undefined, { scopes: data.scopes, email: email.trim() });
		} catch (e) {
			problem =
				message(e) === 'not found' || /not found/i.test(message(e))
					? 'Your organization has not set up company sign-in. Use Sign in instead.'
					: message(e);
			busy = false;
		}
	}
</script>

<svelte:head><title>Sign in · TexInk</title></svelte:head>

<main class="flex min-h-screen items-center justify-center px-4">
	<Card class="w-full max-w-sm">
		<CardHeader>
			<img src="/favicon.svg" alt="" class="mb-2 size-10" />
			<CardTitle><h1>Sign in to TexInk</h1></CardTitle>
			<CardDescription>Write, compile and review LaTeX with your co-authors.</CardDescription>
		</CardHeader>
		<CardContent class="flex flex-col gap-3">
			{#if company}
				<form class="grid gap-3" onsubmit={companySignIn}>
					<div class="grid gap-1.5">
						<Label for="company-email">Work or university email</Label>
						<Input
							id="company-email"
							type="email"
							autocomplete="email"
							placeholder="you@university.edu"
							bind:value={email}
							required
						/>
					</div>
					{#if problem}
						<Alert variant="destructive"><AlertDescription>{problem}</AlertDescription></Alert>
					{/if}
					<Button type="submit" disabled={busy || email.trim() === ''}>Continue</Button>
					<Button type="button" variant="ghost" onclick={() => (company = false)}>Back</Button>
				</form>
			{:else}
				<Button onclick={() => session.signIn()}>Sign in</Button>
				<Button variant="outline" onclick={() => session.signIn(undefined, 'create')}>
					Create an account
				</Button>
				<div class="text-muted-foreground flex items-center gap-3 text-xs">
					<span class="bg-border h-px flex-1"></span>or<span class="bg-border h-px flex-1"></span>
				</div>
				<Button variant="ghost" onclick={() => (company = true)}>
					<BuildingIcon />Sign in with your company or university
				</Button>
			{/if}
		</CardContent>
	</Card>
</main>
