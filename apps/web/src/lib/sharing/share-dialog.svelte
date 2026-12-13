<script lang="ts">
	import CheckIcon from '@lucide/svelte/icons/check';
	import CopyIcon from '@lucide/svelte/icons/copy';
	import EllipsisIcon from '@lucide/svelte/icons/ellipsis';
	import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
	import type { Schema } from '@texink/api-client';
	import {
		Alert,
		AlertDescription,
		Button,
		Dialog,
		DialogContent,
		DialogDescription,
		DialogHeader,
		DialogTitle,
		DropdownMenu,
		DropdownMenuContent,
		DropdownMenuItem,
		DropdownMenuTrigger,
		Input,
		Label,
		Switch,
		Tabs,
		TabsContent,
		TabsList,
		TabsTrigger
	} from '@texink/ui';

	import { formatRelative } from '#lib/format.ts';
	import { message, session } from '#lib/session.svelte.ts';
	import ProjectTeam from '#lib/teams/project-team.svelte';
	import ConfirmDialog from '#lib/ui/confirm-dialog.svelte';
	import Select from '#lib/ui/select.svelte';

	import { describe, initials, LINK_TEXT, ROLE_LABELS, type LinkKind } from './sharing.ts';

	type Role = Schema<'ProjectRole'>;
	type Member = Schema<'Member'>;

	interface Props {
		open: boolean;
		projectId: string;
		projectName: string;
		/** Called after the caller left the project. */
		onLeft?: () => void;
	}

	let { open = $bindable(), projectId, projectName, onLeft }: Props = $props();

	let info = $state<Schema<'SharingInfo'> | null>(null);
	let events = $state<Schema<'SharingEvent'>[] | null>(null);
	let error = $state<string | null>(null);
	let notice = $state<string | null>(null);
	let tab = $state('people');
	let email = $state('');
	let role = $state<Role>('editor');
	let inviting = $state(false);
	let copied = $state<string | null>(null);
	let confirm = $state<{
		title: string;
		description: string;
		label: string;
		run: () => Promise<void>;
	} | null>(null);
	let confirmOpen = $state(false);

	const path = $derived({ params: { path: { id: projectId } } });
	const full = $derived(
		info?.collaborators.limit != null && info.collaborators.used >= info.collaborators.limit
	);

	async function load() {
		try {
			const { data } = await session.api.GET('/api/v1/projects/{id}/sharing', path);
			info = data ?? null;
			error = null;
			if (info?.can_manage && tab === 'activity') await loadEvents();
		} catch (e) {
			error = message(e);
		}
	}

	async function loadEvents() {
		try {
			const { data } = await session.api.GET('/api/v1/projects/{id}/sharing/events', path);
			events = data ?? [];
		} catch (e) {
			error = message(e);
		}
	}

	$effect(() => {
		if (open) {
			notice = null;
			void load();
		}
	});

	async function run(task: () => Promise<unknown>, done?: string) {
		error = null;
		notice = null;
		try {
			await task();
			if (done) notice = done;
		} catch (e) {
			error = message(e);
		}
		await load();
	}

	async function invite(event: SubmitEvent) {
		event.preventDefault();
		const address = email.trim();
		if (!address) return;
		inviting = true;
		await run(async () => {
			await session.api.POST('/api/v1/projects/{id}/invitations', {
				...path,
				body: { email: address, role }
			});
			email = '';
		}, `Invitation sent to ${address}.`);
		inviting = false;
	}

	function changeRole(member: Member, next: Role) {
		void run(() =>
			session.api.PATCH('/api/v1/projects/{id}/members/{user}', {
				params: { path: { id: projectId, user: member.user_id } },
				body: { role: next }
			})
		);
	}

	function ask(title: string, description: string, label: string, task: () => Promise<unknown>) {
		confirm = {
			title,
			description,
			label,
			run: async () => {
				await task();
				await load();
			}
		};
		confirmOpen = true;
	}

	function remove(member: Member) {
		ask(
			`Remove ${member.name}?`,
			'They lose access at once, including any editor they have open.',
			'Remove',
			() =>
				session.api.DELETE('/api/v1/projects/{id}/members/{user}', {
					params: { path: { id: projectId, user: member.user_id } }
				})
		);
	}

	function transfer(member: Member) {
		ask(
			`Make ${member.name} the owner?`,
			'They will manage sharing, settings and deletion. You stay on as an editor.',
			'Transfer ownership',
			async () => {
				await session.api.POST('/api/v1/projects/{id}/transfer', {
					...path,
					body: { user_id: member.user_id }
				});
				window.location.reload();
			}
		);
	}

	function leave() {
		ask(
			'Leave this project?',
			'You lose access until someone shares it with you again.',
			'Leave',
			async () => {
				await session.api.POST('/api/v1/projects/{id}/leave', path);
				open = false;
				onLeft?.();
			}
		);
	}

	function setLink(kind: LinkKind, on: boolean) {
		void run(() =>
			on
				? session.api.PUT('/api/v1/projects/{id}/links/{kind}', {
						params: { path: { id: projectId, kind } }
					})
				: session.api.DELETE('/api/v1/projects/{id}/links/{kind}', {
						params: { path: { id: projectId, kind } }
					})
		);
	}

	function regenerate(kind: LinkKind) {
		ask(
			'Make a new link?',
			'The current link stops working. People who already joined keep their access.',
			'New link',
			() =>
				session.api.PUT('/api/v1/projects/{id}/links/{kind}', {
					params: { path: { id: projectId, kind } }
				})
		);
	}

	async function copy(text: string, key: string) {
		await navigator.clipboard?.writeText(text).catch(() => undefined);
		copied = key;
		setTimeout(() => {
			if (copied === key) copied = null;
		}, 1500);
	}

	const linkOf = (kind: LinkKind) => info?.links.find((l) => l.kind === kind) ?? null;
</script>

{#snippet people()}
	{#if info}
		{#if info.can_manage}
			<form class="grid gap-2" onsubmit={invite}>
				<Label for="invite-email">Invite by email</Label>
				<div class="flex flex-col gap-2 sm:flex-row">
					<Input
						id="invite-email"
						type="email"
						placeholder="name@example.org"
						autocomplete="off"
						bind:value={email}
						class="sm:flex-1"
						data-testid="invite-email"
					/>
					<div class="flex gap-2">
						<Select
							bind:value={role}
							aria-label="Role"
							class="flex-1 sm:w-36"
							data-testid="invite-role"
						>
							<option value="viewer">{ROLE_LABELS.viewer}</option>
							<option value="reviewer">{ROLE_LABELS.reviewer}</option>
							<option value="editor">{ROLE_LABELS.editor}</option>
						</Select>
						<Button
							type="submit"
							disabled={inviting || !email.trim() || full}
							data-testid="invite-submit"
						>
							{inviting ? 'Sending…' : 'Invite'}
						</Button>
					</div>
				</div>
				{#if info.collaborators.limit != null}
					<p class="text-muted-foreground text-xs" data-testid="collaborator-limit">
						{info.collaborators.used} of {info.collaborators.limit}
						{info.collaborators.limit === 1 ? 'collaborator' : 'collaborators'} on your plan.
						{#if full}<a href="/account/plan" class="text-foreground underline underline-offset-2">
								Upgrade for more
							</a>{/if}
					</p>
				{/if}
			</form>
		{/if}

		<section class="grid gap-1" aria-label="People with access">
			<h3 class="text-muted-foreground mt-2 text-xs font-medium tracking-wide uppercase">
				People with access
			</h3>
			<ul class="divide-y">
				{#each info.members as member (member.user_id)}
					<li class="flex items-center gap-3 py-2" data-testid="member-row">
						<span
							class="bg-muted text-muted-foreground flex size-8 shrink-0 items-center justify-center rounded-full text-xs font-medium"
							aria-hidden="true"
						>
							{initials(member.name)}
						</span>
						<div class="min-w-0 flex-1">
							<p class="truncate text-sm font-medium">
								{member.name}
								{#if member.you}<span class="text-muted-foreground font-normal">(you)</span>{/if}
							</p>
							{#if member.email}<p class="text-muted-foreground truncate text-xs">
									{member.email}
								</p>{/if}
						</div>
						{#if member.role === 'owner'}
							<span class="text-muted-foreground px-2 text-sm">Owner</span>
						{:else if info.can_manage}
							<Select
								size="sm"
								value={member.role}
								aria-label={`Role of ${member.name}`}
								class="w-32"
								onchange={(e) => changeRole(member, e.currentTarget.value as Role)}
							>
								<option value="viewer">{ROLE_LABELS.viewer}</option>
								<option value="reviewer">{ROLE_LABELS.reviewer}</option>
								<option value="editor">{ROLE_LABELS.editor}</option>
							</Select>
							<DropdownMenu>
								<DropdownMenuTrigger>
									{#snippet child({ props })}
										<Button
											{...props}
											variant="ghost"
											size="icon-sm"
											aria-label={`More for ${member.name}`}
										>
											<EllipsisIcon />
										</Button>
									{/snippet}
								</DropdownMenuTrigger>
								<DropdownMenuContent align="end" class="w-48">
									<DropdownMenuItem onSelect={() => transfer(member)}>Make owner</DropdownMenuItem>
									<DropdownMenuItem variant="destructive" onSelect={() => remove(member)}>
										Remove from project
									</DropdownMenuItem>
								</DropdownMenuContent>
							</DropdownMenu>
						{:else}
							<span class="text-muted-foreground px-2 text-sm">{ROLE_LABELS[member.role]}</span>
						{/if}
					</li>
				{/each}
				{#each info.invitations as invitation (invitation.id)}
					<li class="flex items-center gap-3 py-2" data-testid="invitation-row">
						<span
							class="text-muted-foreground flex size-8 shrink-0 items-center justify-center rounded-full border border-dashed text-xs"
							aria-hidden="true"
						>
							@
						</span>
						<div class="min-w-0 flex-1">
							<p class="truncate text-sm">{invitation.email}</p>
							<p class="text-muted-foreground text-xs">
								Invited {formatRelative(invitation.sent_at)} · {ROLE_LABELS[invitation.role]}
							</p>
						</div>
						<Button
							variant="ghost"
							size="sm"
							onclick={() =>
								run(
									() =>
										session.api.POST('/api/v1/projects/{id}/invitations/{invitation}/resend', {
											params: { path: { id: projectId, invitation: invitation.id } }
										}),
									`Invitation sent again to ${invitation.email}.`
								)}
						>
							Resend
						</Button>
						<Button
							variant="ghost"
							size="sm"
							onclick={() =>
								run(() =>
									session.api.DELETE('/api/v1/projects/{id}/invitations/{invitation}', {
										params: { path: { id: projectId, invitation: invitation.id } }
									})
								)}
						>
							Cancel
						</Button>
					</li>
				{/each}
			</ul>
		</section>
		{#if !info.can_manage}
			<div class="flex justify-end border-t pt-3">
				<Button variant="outline" onclick={leave}>Leave project</Button>
			</div>
		{/if}
	{:else}
		<p class="text-muted-foreground py-6 text-center text-sm">Loading…</p>
	{/if}
{/snippet}

<Dialog bind:open>
	<DialogContent class="max-h-[92dvh] overflow-y-auto sm:max-w-xl" data-testid="share-dialog">
		<DialogHeader>
			<DialogTitle class="truncate pr-6">Share “{projectName}”</DialogTitle>
			<DialogDescription>
				{#if info?.can_manage}
					Invite people by email or turn on a link. Changes apply at once, even in open editors.
				{:else}
					People with access to this project. Only the owner changes who can see it.
				{/if}
			</DialogDescription>
		</DialogHeader>

		{#if error}
			<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
		{/if}
		{#if notice}<p class="text-muted-foreground text-sm" role="status">{notice}</p>{/if}

		{#if info?.can_manage}
			<Tabs bind:value={tab} onValueChange={(v) => v === 'activity' && loadEvents()}>
				<TabsList class="w-full sm:w-auto">
					<TabsTrigger value="people">People</TabsTrigger>
					<TabsTrigger value="links">Links</TabsTrigger>
					<TabsTrigger value="activity">Activity</TabsTrigger>
				</TabsList>
				<TabsContent value="people" class="grid gap-3 pt-2">
					<ProjectTeam {projectId} />
					{@render people()}
				</TabsContent>
				<TabsContent value="links" class="grid gap-3 pt-2">
					{#each ['read', 'edit', 'public'] as const as kind (kind)}
						{@const link = linkOf(kind)}
						<div class="grid gap-2 rounded-md border p-3" data-testid={`link-${kind}`}>
							<div class="flex items-start gap-3">
								<div class="min-w-0 flex-1">
									<p class="text-sm font-medium">{LINK_TEXT[kind].title}</p>
									<p class="text-muted-foreground text-xs">{LINK_TEXT[kind].description}</p>
								</div>
								<Switch
									checked={link !== null}
									onCheckedChange={(on) => setLink(kind, on)}
									aria-label={LINK_TEXT[kind].title}
									disabled={kind !== 'public' && full && link === null}
								/>
							</div>
							{#if link}
								<div class="flex gap-2">
									<Input
										readonly
										value={link.url}
										class="font-mono text-xs"
										data-testid={`link-url-${kind}`}
									/>
									<Button
										variant="outline"
										size="icon"
										aria-label="Copy link"
										title="Copy link"
										onclick={() => copy(link.url, kind)}
									>
										{#if copied === kind}<CheckIcon />{:else}<CopyIcon />{/if}
									</Button>
									<Button
										variant="outline"
										size="icon"
										aria-label="Make a new link"
										title="Make a new link"
										onclick={() => regenerate(kind)}
									>
										<RefreshCwIcon />
									</Button>
								</div>
							{/if}
						</div>
					{/each}
				</TabsContent>
				<TabsContent value="activity" class="pt-2">
					{#if events === null}
						<p class="text-muted-foreground py-6 text-center text-sm">Loading…</p>
					{:else if events.length === 0}
						<p class="text-muted-foreground py-6 text-center text-sm">Nothing yet.</p>
					{:else}
						<ol class="divide-y text-sm" data-testid="sharing-activity">
							{#each events as event (event.id)}
								<li class="flex items-baseline gap-3 py-2">
									<p class="min-w-0 flex-1">
										<span class="font-medium">{event.actor ?? 'Someone'}</span>
										{describe(event)}
									</p>
									<time class="text-muted-foreground shrink-0 text-xs" datetime={event.at}>
										{formatRelative(event.at)}
									</time>
								</li>
							{/each}
						</ol>
					{/if}
				</TabsContent>
			</Tabs>
		{:else}
			<div class="grid gap-3">{@render people()}</div>
		{/if}
	</DialogContent>
</Dialog>

{#if confirm}
	<ConfirmDialog
		bind:open={confirmOpen}
		title={confirm.title}
		description={confirm.description}
		confirmLabel={confirm.label}
		destructive={confirm.label !== 'New link' && confirm.label !== 'Transfer ownership'}
		onConfirm={confirm.run}
	/>
{/if}
