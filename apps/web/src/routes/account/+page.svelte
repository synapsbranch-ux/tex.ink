<script lang="ts">
	import {
		Badge,
		Button,
		Card,
		CardContent,
		CardDescription,
		CardHeader,
		CardTitle
	} from '@texink/ui';

	import { formatDate } from '#lib/format.ts';
	import { session } from '#lib/session.svelte.ts';

	const me = $derived(session.me);
	const profileUrl = $derived(
		session.config ? `${session.config.issuer.replace(/\/$/, '')}/ui/console/users/me` : null
	);
</script>

<svelte:head><title>Profile · TexInk</title></svelte:head>

{#if me}
	<Card>
		<CardHeader>
			<CardTitle>Profile</CardTitle>
			<CardDescription>
				Your name, email and picture come from your sign-in account. Change them there and they
				update here at your next sign-in.
			</CardDescription>
		</CardHeader>
		<CardContent class="grid gap-4">
			<div class="flex items-center gap-4">
				{#if me.avatar_url}
					<img src={me.avatar_url} alt="" class="size-14 rounded-full" />
				{/if}
				<div>
					<div class="text-lg font-medium">{me.display_name}</div>
					<div class="text-muted-foreground flex items-center gap-2 text-sm">
						{me.email}
						{#if me.email_verified}
							<Badge variant="secondary">Verified</Badge>
						{:else}
							<Badge variant="outline">Not verified</Badge>
						{/if}
					</div>
				</div>
			</div>
			<p class="text-muted-foreground text-sm">Member since {formatDate(me.created_at)}.</p>
			{#if profileUrl}
				<div>
					<Button variant="outline" href={profileUrl} target="_blank" rel="noopener">
						Edit profile
					</Button>
				</div>
			{/if}
		</CardContent>
	</Card>
{/if}
