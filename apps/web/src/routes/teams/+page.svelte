<script lang="ts">
	import PlusIcon from '@lucide/svelte/icons/plus';
	import UsersIcon from '@lucide/svelte/icons/users';
	import { goto } from '$app/navigation';
	import type { Schema } from '@texink/api-client';
	import {
		Alert,
		AlertDescription,
		Badge,
		Button,
		Dialog,
		DialogContent,
		DialogDescription,
		DialogFooter,
		DialogHeader,
		DialogTitle,
		Input,
		Label,
		Skeleton
	} from '@texink/ui';

	import Invitations from '#lib/dashboard/invitations.svelte';
	import { message, session } from '#lib/session.svelte.ts';

	let teams = $state<Schema<'TeamSummary'>[] | null>(null);
	let error = $state<string | null>(null);
	let creating = $state(false);
	let name = $state('');
	let busy = $state(false);
	let createError = $state<string | null>(null);

	$effect(() => {
		session.api
			.GET('/api/v1/teams')
			.then(({ data }) => (teams = data ?? []))
			.catch((e) => (error = message(e)));
	});

	async function create(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		createError = null;
		try {
			const { data } = await session.api.POST('/api/v1/teams', { body: { name } });
			if (data) await goto(`/teams/${data.id}`);
		} catch (e) {
			createError = message(e);
		} finally {
			busy = false;
		}
	}
</script>

<svelte:head><title>Teams · TexInk</title></svelte:head>

<div class="mx-auto flex max-w-6xl flex-col gap-6 px-4 py-8">
	<div class="flex flex-wrap items-center justify-between gap-3">
		<div class="grid gap-1">
			<h1 class="text-2xl font-semibold tracking-tight">Teams</h1>
			<p class="text-muted-foreground text-sm">
				Shared projects, templates, storage and AI credits for a lab, a class or a company.
			</p>
		</div>
		<Button onclick={() => (creating = true)}><PlusIcon />New team</Button>
	</div>

	<Invitations />

	{#if error}
		<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
	{:else if teams === null}
		<div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
			<Skeleton class="h-28" /><Skeleton class="h-28" />
		</div>
	{:else if teams.length === 0}
		<div
			class="flex flex-col items-center gap-3 rounded-lg border border-dashed px-6 py-14 text-center"
		>
			<UsersIcon class="text-muted-foreground size-8" />
			<p class="font-medium">You are not in a team yet</p>
			<p class="text-muted-foreground max-w-sm text-sm">
				Create one to share projects with everyone in it, keep team templates and see who uses what.
			</p>
			<Button variant="outline" onclick={() => (creating = true)}>Create a team</Button>
		</div>
	{:else}
		<ul class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3" data-testid="team-list">
			{#each teams as team (team.id)}
				<li>
					<a
						href="/teams/{team.id}"
						class="hover:bg-accent/50 flex h-full flex-col gap-3 rounded-lg border p-4 transition-colors"
					>
						<div class="flex items-start justify-between gap-2">
							<span class="flex min-w-0 items-center gap-2.5">
								<span
									class="bg-primary/10 text-primary grid size-9 shrink-0 place-items-center rounded-md text-sm font-semibold"
									aria-hidden="true"
								>
									{team.name.slice(0, 1).toUpperCase()}
								</span>
								<span class="truncate font-medium">{team.name}</span>
							</span>
							{#if team.role === 'admin'}<Badge variant="secondary">Admin</Badge>{/if}
						</div>
						<p class="text-muted-foreground mt-auto text-sm">
							{team.members}
							{team.members === 1 ? 'member' : 'members'} · {team.plan_name} plan
						</p>
					</a>
				</li>
			{/each}
		</ul>
	{/if}
</div>

<Dialog bind:open={creating}>
	<DialogContent class="sm:max-w-md">
		<form onsubmit={create} class="grid gap-4">
			<DialogHeader>
				<DialogTitle>New team</DialogTitle>
				<DialogDescription>
					You will be its admin. You can invite people once the team plan is on.
				</DialogDescription>
			</DialogHeader>
			<div class="grid gap-2">
				<Label for="team-name">Team name</Label>
				<Input id="team-name" bind:value={name} maxlength={80} placeholder="Physics Lab" required />
			</div>
			{#if createError}
				<Alert variant="destructive"><AlertDescription>{createError}</AlertDescription></Alert>
			{/if}
			<DialogFooter>
				<Button type="button" variant="ghost" onclick={() => (creating = false)}>Cancel</Button>
				<Button type="submit" disabled={busy || name.trim() === ''}>
					{busy ? 'Creating…' : 'Create team'}
				</Button>
			</DialogFooter>
		</form>
	</DialogContent>
</Dialog>
