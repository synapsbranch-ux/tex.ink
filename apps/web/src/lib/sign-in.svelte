<script lang="ts">
	import { Button, Card, CardContent, CardDescription, CardHeader, CardTitle } from '@texink/ui';

	import { session } from './session.svelte';
</script>

<svelte:head><title>Sign in · TexInk</title></svelte:head>

<main class="flex min-h-screen items-center justify-center px-4">
	<Card class="w-full max-w-sm">
		<CardHeader>
			<CardTitle><h1>Sign in to TexInk</h1></CardTitle>
			<CardDescription>Write, compile and review LaTeX with your co-authors.</CardDescription>
		</CardHeader>
		<CardContent class="flex flex-col gap-3">
			<Button onclick={() => session.signIn()}>Sign in</Button>
			<Button variant="outline" onclick={() => session.signIn(undefined, 'create')}>
				Create an account
			</Button>
		</CardContent>
	</Card>
</main>
