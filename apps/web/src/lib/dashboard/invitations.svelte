<script lang="ts">
	import MailIcon from '@lucide/svelte/icons/mail';
	import { goto } from '$app/navigation';
	import type { Schema } from '@texink/api-client';
	import { Alert, AlertDescription, Button } from '@texink/ui';

	import { notifications } from '#lib/notifications/center.svelte.ts';
	import { message, session } from '#lib/session.svelte.ts';
	import { ROLE_SENTENCES } from '#lib/sharing/sharing.ts';

	let invitations = $state<Schema<'ReceivedInvitation'>[]>([]);
	let teamInvitations = $state<Schema<'ReceivedTeamInvitation'>[]>([]);
	let suggestions = $state<Schema<'TeamSuggestion'>[]>([]);
	const count = $derived(invitations.length + teamInvitations.length + suggestions.length);
	let error = $state<string | null>(null);
	let busy = $state<string | null>(null);

	// Refetched when a new invitation notification arrives.
	const latestInvitation = $derived(
		notifications.items.find((n) => n.kind === 'invitation')?.id ?? null
	);

	$effect(() => {
		void latestInvitation;
		session.api
			.GET('/api/v1/me/invitations')
			.then(({ data }) => (invitations = data ?? []))
			.catch(() => (invitations = []));
		session.api
			.GET('/api/v1/me/team-invitations')
			.then(({ data }) => (teamInvitations = data ?? []))
			.catch(() => (teamInvitations = []));
		loadSuggestions();
	});

	function loadSuggestions() {
		session.api
			.GET('/api/v1/me/team-suggestions')
			.then(({ data }) => (suggestions = data ?? []))
			.catch(() => (suggestions = []));
	}

	async function joinSuggested(s: Schema<'TeamSuggestion'>) {
		busy = s.team_id;
		error = null;
		try {
			const { data } = await session.api.POST('/api/v1/me/team-suggestions/{team}/join', {
				params: { path: { team: s.team_id } }
			});
			if (data?.joined) await goto(`/teams/${s.team_id}`);
			else loadSuggestions();
		} catch (e) {
			error = message(e);
		} finally {
			busy = null;
		}
	}

	async function dismiss(s: Schema<'TeamSuggestion'>) {
		busy = s.team_id;
		try {
			await session.api.DELETE('/api/v1/me/team-suggestions/{team}', {
				params: { path: { team: s.team_id } }
			});
			suggestions = suggestions.filter((x) => x.team_id !== s.team_id);
		} catch (e) {
			error = message(e);
		} finally {
			busy = null;
		}
	}

	async function acceptTeam(invitation: Schema<'ReceivedTeamInvitation'>) {
		busy = invitation.id;
		error = null;
		try {
			const { data } = await session.api.POST('/api/v1/me/team-invitations/{invitation}/accept', {
				params: { path: { invitation: invitation.id } }
			});
			if (data) await goto(`/teams/${data.team_id}`);
		} catch (e) {
			error = message(e);
		} finally {
			busy = null;
		}
	}

	async function declineTeam(invitation: Schema<'ReceivedTeamInvitation'>) {
		busy = invitation.id;
		error = null;
		try {
			await session.api.DELETE('/api/v1/me/team-invitations/{invitation}', {
				params: { path: { invitation: invitation.id } }
			});
			teamInvitations = teamInvitations.filter((i) => i.id !== invitation.id);
		} catch (e) {
			error = message(e);
		} finally {
			busy = null;
		}
	}

	async function accept(invitation: Schema<'ReceivedInvitation'>) {
		busy = invitation.id;
		error = null;
		try {
			const { data } = await session.api.POST('/api/v1/me/invitations/{invitation}/accept', {
				params: { path: { invitation: invitation.id } }
			});
			if (data) await goto(`/project/${data.project_id}`);
		} catch (e) {
			error = message(e);
		} finally {
			busy = null;
		}
	}

	async function decline(invitation: Schema<'ReceivedInvitation'>) {
		busy = invitation.id;
		error = null;
		try {
			await session.api.DELETE('/api/v1/me/invitations/{invitation}', {
				params: { path: { invitation: invitation.id } }
			});
			invitations = invitations.filter((i) => i.id !== invitation.id);
		} catch (e) {
			error = message(e);
		} finally {
			busy = null;
		}
	}
</script>

{#if count > 0}
	<section class="rounded-lg border" aria-label="Invitations" data-testid="invitations">
		<h2 class="flex items-center gap-2 border-b px-4 py-2.5 text-sm font-medium">
			<MailIcon class="text-muted-foreground size-4" />
			{count === 1 ? 'An invitation' : `${count} invitations`}
		</h2>
		{#if error}
			<Alert variant="destructive" class="m-3 w-auto">
				<AlertDescription>{error}</AlertDescription>
			</Alert>
		{/if}
		<ul class="divide-y">
			{#each suggestions as s (s.team_id)}
				<li class="flex flex-wrap items-center gap-3 px-4 py-3" data-testid="team-suggestion">
					<p class="min-w-0 flex-1 text-sm">
						<span class="font-medium">“{s.team_name}”</span> uses TexInk for your organization.
						<span class="text-muted-foreground">
							{s.requested
								? 'Your request is waiting for an admin.'
								: s.policy === 'invite'
									? 'You can join right away.'
									: 'Ask to join and an admin will approve.'}
						</span>
					</p>
					<div class="flex gap-2">
						{#if !s.requested}
							<Button size="sm" disabled={busy === s.team_id} onclick={() => joinSuggested(s)}>
								{s.policy === 'invite' ? 'Join' : 'Ask to join'}
							</Button>
						{/if}
						<Button
							size="sm"
							variant="ghost"
							disabled={busy === s.team_id}
							onclick={() => dismiss(s)}
						>
							{s.requested ? 'Withdraw' : 'Not now'}
						</Button>
					</div>
				</li>
			{/each}
			{#each teamInvitations as invitation (invitation.id)}
				<li class="flex flex-wrap items-center gap-3 px-4 py-3" data-testid="team-invitation">
					<p class="min-w-0 flex-1 text-sm">
						<span class="font-medium">{invitation.invited_by ?? 'Someone'}</span> invited you to
						join the team
						<span class="font-medium">“{invitation.team_name}”</span>{invitation.role === 'admin'
							? ' as an admin'
							: ''}.
					</p>
					<div class="flex gap-2">
						<Button
							size="sm"
							disabled={busy === invitation.id}
							onclick={() => acceptTeam(invitation)}
						>
							Join
						</Button>
						<Button
							size="sm"
							variant="ghost"
							disabled={busy === invitation.id}
							onclick={() => declineTeam(invitation)}
						>
							Decline
						</Button>
					</div>
				</li>
			{/each}
			{#each invitations as invitation (invitation.id)}
				<li class="flex flex-wrap items-center gap-3 px-4 py-3">
					<p class="min-w-0 flex-1 text-sm">
						<span class="font-medium">{invitation.invited_by ?? 'Someone'}</span> invited you to
						<span class="font-medium">“{invitation.project_name}”</span>
						<span class="text-muted-foreground">to {ROLE_SENTENCES[invitation.role]}.</span>
					</p>
					<div class="flex gap-2">
						<Button size="sm" disabled={busy === invitation.id} onclick={() => accept(invitation)}>
							Accept
						</Button>
						<Button
							size="sm"
							variant="ghost"
							disabled={busy === invitation.id}
							onclick={() => decline(invitation)}
						>
							Decline
						</Button>
					</div>
				</li>
			{/each}
		</ul>
	</section>
{/if}
