<script lang="ts">
	import type { Schema } from '@texink/api-client';
	import {
		Alert,
		AlertDescription,
		Card,
		CardContent,
		CardDescription,
		CardHeader,
		CardTitle,
		Switch
	} from '@texink/ui';
	import BellIcon from '@lucide/svelte/icons/bell';
	import MailIcon from '@lucide/svelte/icons/mail';

	import EmailChoices from '#lib/account/email-choices.svelte';
	import { message, session } from '#lib/session.svelte.ts';

	// Which notifications show in the app and which come by email.

	type Pref = Schema<'NotificationPref'>;

	const KINDS: Record<Pref['kind'], { label: string; hint: string }> = {
		mention: { label: 'Mentions', hint: 'Someone @mentions you in a comment or the chat.' },
		assigned: { label: 'Assigned comments', hint: 'Someone assigns a comment thread to you.' },
		invitation: { label: 'Invitations', hint: 'Someone shares a project with you.' },
		suggestion: {
			label: 'Your suggestions',
			hint: 'An editor accepts or rejects changes you suggested.'
		},
		role: { label: 'Role changes', hint: 'The owner changes what you can do in a project.' },
		transfer: { label: 'Project transfers', hint: 'Someone makes you the owner of a project.' },
		billing: { label: 'Billing', hint: 'Payments, renewals and plan changes.' },
		print: { label: 'Print orders', hint: 'Your printed copies are paid, shipped or refunded.' },
		support: {
			label: 'Support answers',
			hint: 'Support answers your question. Answers are always emailed too.'
		}
	};

	let prefs = $state<Pref[]>([]);
	let emails = $state<Schema<'EmailPreferences'> | null>(null);
	let emailSaved = $state(false);
	let error = $state<string | null>(null);
	let saved = $state(false);

	$effect(() => {
		session.api
			.GET('/api/v1/me/notifications/preferences')
			.then(({ data }) => (prefs = data ?? []))
			.catch((e: unknown) => (error = message(e)));
		session.api
			.GET('/api/v1/me/email-preferences')
			.then(({ data }) => (emails = data ?? null))
			.catch((e: unknown) => (error = message(e)));
	});

	async function changeEmails(field: 'product_news' | 'tips', value: boolean) {
		error = null;
		emailSaved = false;
		try {
			const { data } = await session.api.PUT('/api/v1/me/email-preferences', {
				body: { [field]: value }
			});
			if (data) emails = data;
			emailSaved = true;
		} catch (e) {
			error = message(e);
		}
	}

	async function change(kind: Pref['kind'], field: 'in_app' | 'email', value: boolean) {
		const current = prefs.find((p) => p.kind === kind);
		if (!current) return;
		const next = { ...current, [field]: value };
		prefs = prefs.map((p) => (p.kind === kind ? next : p));
		error = null;
		saved = false;
		try {
			const { data } = await session.api.PUT('/api/v1/me/notifications/preferences', {
				body: [next]
			});
			if (data) prefs = data;
			saved = true;
		} catch (e) {
			error = message(e);
		}
	}
</script>

<svelte:head><title>Notifications · TexInk</title></svelte:head>

<Card>
	<CardHeader>
		<CardTitle class="flex items-center gap-2"><BellIcon class="size-5" /> Notifications</CardTitle>
		<CardDescription>
			Choose what shows under the bell and what comes by email. Emails are grouped: several
			notifications within a few minutes arrive as one message, and ones you have already read in
			the app are not emailed. Invitations to a project are always emailed, since that is how people
			without an account join.
		</CardDescription>
	</CardHeader>
	<CardContent>
		{#if error}
			<Alert variant="destructive" class="mb-3"><AlertDescription>{error}</AlertDescription></Alert>
		{/if}
		<table class="w-full text-sm" data-testid="notification-prefs">
			<thead>
				<tr class="text-muted-foreground border-b text-left text-xs">
					<th class="pb-2 font-medium">Notification</th>
					<th class="w-16 pb-2 text-center font-medium">In app</th>
					<th class="w-16 pb-2 text-center font-medium">Email</th>
				</tr>
			</thead>
			<tbody>
				{#each prefs as p (p.kind)}
					{@const info = KINDS[p.kind]}
					<tr class="border-b last:border-0">
						<td class="py-3 pr-3">
							<span class="block font-medium">{info.label}</span>
							<span class="text-muted-foreground block text-xs">{info.hint}</span>
						</td>
						<td class="text-center">
							<Switch
								checked={p.in_app}
								disabled={p.kind === 'billing'}
								aria-label="{info.label} in the app"
								onCheckedChange={(v: boolean) => change(p.kind, 'in_app', v)}
							/>
						</td>
						<td class="text-center">
							<Switch
								checked={p.email}
								aria-label="{info.label} by email"
								onCheckedChange={(v: boolean) => change(p.kind, 'email', v)}
							/>
						</td>
					</tr>
				{/each}
			</tbody>
		</table>
		<p class="text-muted-foreground mt-3 h-4 text-xs" role="status">{saved ? 'Saved.' : ''}</p>
	</CardContent>
</Card>

<Card class="mt-4">
	<CardHeader>
		<CardTitle class="flex items-center gap-2">
			<MailIcon class="size-5" /> Emails from TexInk
		</CardTitle>
		<CardDescription>Every one of these emails has a link to stop them.</CardDescription>
	</CardHeader>
	<CardContent>
		{#if emails}
			<EmailChoices productNews={emails.product_news} tips={emails.tips} onChange={changeEmails} />
		{/if}
		<p class="text-muted-foreground mt-3 h-4 text-xs" role="status">
			{emailSaved ? 'Saved.' : ''}
		</p>
	</CardContent>
</Card>
