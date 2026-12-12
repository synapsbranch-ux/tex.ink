<script lang="ts">
	import { Button, Card, CardContent, CardDescription, CardHeader, CardTitle } from '@texink/ui';

	import { session } from '#lib/session.svelte.ts';

	const consoleUrl = $derived(
		session.config ? `${session.config.issuer.replace(/\/$/, '')}/ui/console/users/me` : null
	);
</script>

<svelte:head><title>Security · TexInk</title></svelte:head>

<Card>
	<CardHeader>
		<CardTitle>Security</CardTitle>
		<CardDescription>
			Your password, passkeys, two-factor authentication with backup codes, and linked sign-in
			methods (Google, GitHub, ORCID) are managed by TexInk's sign-in service.
		</CardDescription>
	</CardHeader>
	<CardContent class="flex flex-wrap gap-2">
		{#if consoleUrl}
			<Button href={consoleUrl} target="_blank" rel="noopener">Manage sign-in and 2FA</Button>
		{/if}
		<Button variant="outline" onclick={() => session.signOut()}>Sign out</Button>
	</CardContent>
</Card>
