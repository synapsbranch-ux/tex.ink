<script lang="ts">
	import ArrowLeftIcon from '@lucide/svelte/icons/arrow-left';
	import CreditCardIcon from '@lucide/svelte/icons/credit-card';
	import DownloadIcon from '@lucide/svelte/icons/download';
	import EllipsisIcon from '@lucide/svelte/icons/ellipsis';
	import FileTextIcon from '@lucide/svelte/icons/file-text';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import type { Schema } from '@texink/api-client';
	import {
		Alert,
		AlertDescription,
		AlertTitle,
		Badge,
		Button,
		Card,
		CardContent,
		CardDescription,
		CardHeader,
		CardTitle,
		cn,
		DropdownMenu,
		DropdownMenuContent,
		DropdownMenuItem,
		DropdownMenuTrigger,
		Input,
		Label,
		Skeleton,
		Spinner,
		Switch,
		Tabs,
		TabsContent,
		TabsList,
		TabsTrigger
	} from '@texink/ui';

	import { formatBytes, formatDate, formatRelative } from '#lib/format.ts';
	import JoinRequests from '#lib/teams/join-requests.svelte';
	import TeamActivity from '#lib/teams/team-activity.svelte';
	import TeamDomains from '#lib/teams/team-domains.svelte';
	import TeamSso from '#lib/teams/team-sso.svelte';
	import { message, session } from '#lib/session.svelte.ts';
	import ConfirmDialog from '#lib/ui/confirm-dialog.svelte';
	import Select from '#lib/ui/select.svelte';

	type Team = Schema<'TeamDetail'>;
	type Member = Schema<'TeamMemberView'>;

	const id = $derived(page.params.id ?? '');
	let team = $state<Team | null>(null);
	let error = $state<string | null>(null);
	let notice = $state<string | null>(null);
	let tab = $state('members');
	let templates = $state<Schema<'TeamTemplate'>[]>([]);
	let projects = $state<Schema<'TeamProjects'> | null>(null);
	let usage = $state<Schema<'TeamUsage'> | null>(null);
	let email = $state('');
	let inviteRole = $state<'member' | 'admin'>('member');
	let busy = $state<string | null>(null);
	let annual = $state(false);
	let rename = $state('');
	let activating = $state(page.url.searchParams.get('checkout') === 'success');
	let confirm = $state<{
		title: string;
		description: string;
		action: string;
		run: () => Promise<void>;
	} | null>(null);

	const admin = $derived(team?.role === 'admin');
	const me = $derived(session.me?.id ?? '');
	const sub = $derived(team?.billing?.subscription ?? null);
	const liveSub = $derived(sub != null && sub.status !== 'canceled');

	async function load() {
		const { data } = await session.api.GET('/api/v1/teams/{id}', {
			params: { path: { id } }
		});
		team = data ?? null;
		if (team) rename = team.name;
		if (activating && team?.team_features) {
			activating = false;
			history.replaceState(history.state, '', `/teams/${id}`);
		}
		const t = await session.api.GET('/api/v1/teams/{id}/templates', {
			params: { path: { id } }
		});
		templates = t.data ?? [];
	}

	$effect(() => {
		void id;
		load().catch((e) => (error = message(e)));
	});

	// Back from Checkout: Stripe's webhook turns the plan on within moments.
	$effect(() => {
		if (!activating) return;
		let tries = 0;
		const timer = setInterval(async () => {
			tries += 1;
			await load().catch(() => {});
			if (team?.team_features || tries >= 20) {
				clearInterval(timer);
				activating = false;
			}
		}, 1500);
		return () => clearInterval(timer);
	});

	async function loadTab(value: string) {
		try {
			if (value === 'projects') {
				const { data } = await session.api.GET('/api/v1/teams/{id}/projects', {
					params: { path: { id } }
				});
				projects = data ?? null;
			} else if (value === 'usage') {
				const { data } = await session.api.GET('/api/v1/teams/{id}/usage', {
					params: { path: { id } }
				});
				usage = data ?? null;
			}
		} catch (e) {
			error = message(e);
		}
	}

	async function act(key: string, run: () => Promise<unknown>, done?: string) {
		busy = key;
		error = null;
		notice = null;
		try {
			await run();
			await load();
			if (done) notice = done;
		} catch (e) {
			error = message(e);
		} finally {
			busy = null;
		}
	}

	function invite(event: SubmitEvent) {
		event.preventDefault();
		const address = email.trim();
		void act(
			'invite',
			() =>
				session.api.POST('/api/v1/teams/{id}/invitations', {
					params: { path: { id } },
					body: { email: address, role: inviteRole }
				}),
			`Invitation sent to ${address}.`
		).then(() => {
			if (!error) email = '';
		});
	}

	function setRole(member: Member, role: 'admin' | 'member') {
		void act(`role-${member.user_id}`, () =>
			session.api.PATCH('/api/v1/teams/{id}/members/{user}', {
				params: { path: { id, user: member.user_id } },
				body: { role }
			})
		);
	}

	function remove(member: Member) {
		const self = member.user_id === me;
		confirm = {
			title: self ? `Leave ${team?.name}?` : `Remove ${member.name}?`,
			description: self
				? 'You lose access to the team’s projects. Projects you own pass to an admin.'
				: `${member.name} loses access to the team’s projects. Projects they own pass to you.`,
			action: self ? 'Leave team' : 'Remove',
			run: async () => {
				await session.api.DELETE('/api/v1/teams/{id}/members/{user}', {
					params: { path: { id, user: member.user_id } }
				});
				if (self) await goto('/teams');
				else await load();
			}
		};
	}

	function cancelInvitation(invitation: Schema<'TeamInvitationView'>) {
		void act(`inv-${invitation.id}`, () =>
			session.api.DELETE('/api/v1/teams/{id}/invitations/{invitation}', {
				params: { path: { id, invitation: invitation.id } }
			})
		);
	}

	async function redirect(kind: 'checkout' | 'portal') {
		busy = kind;
		error = null;
		try {
			const { data } =
				kind === 'portal'
					? await session.api.POST('/api/v1/teams/{id}/billing/portal', {
							params: { path: { id } }
						})
					: await session.api.POST('/api/v1/teams/{id}/billing/checkout', {
							params: { path: { id } },
							body: { period: annual ? 'annual' : 'monthly' }
						});
			if (data?.url) window.location.assign(data.url);
			else busy = null;
		} catch (e) {
			error = message(e);
			busy = null;
		}
	}

	function saveSettings(event: SubmitEvent) {
		event.preventDefault();
		void act(
			'rename',
			() =>
				session.api.PATCH('/api/v1/teams/{id}', {
					params: { path: { id } },
					body: { name: rename }
				}),
			'Saved.'
		);
	}

	function setAi(on: boolean) {
		void act('ai', () =>
			session.api.PATCH('/api/v1/teams/{id}', {
				params: { path: { id } },
				body: { ai_enabled: on }
			})
		);
	}

	async function downloadAudit() {
		busy = 'audit';
		try {
			const response = await session.authedFetch(`/api/v1/teams/${id}/audit.csv`);
			if (!response.ok) throw new Error('The export could not be made.');
			const url = URL.createObjectURL(await response.blob());
			const a = document.createElement('a');
			a.href = url;
			a.download = `${team?.name ?? 'team'} audit.csv`;
			a.click();
			URL.revokeObjectURL(url);
		} catch (e) {
			error = message(e);
		} finally {
			busy = null;
		}
	}

	async function useTemplate(template: Schema<'TeamTemplate'>) {
		busy = `tpl-${template.id}`;
		error = null;
		try {
			const { data } = await session.api.POST('/api/v1/projects/{id}/copy', {
				params: { path: { id: template.id } },
				body: { name: `${template.name} (copy)`, workspace_id: id }
			});
			if (data) await goto(`/project/${data.id}`);
		} catch (e) {
			error = message(e);
			busy = null;
		}
	}

	const money = (cents: number) =>
		cents % 100 === 0 ? `$${cents / 100}` : `$${(cents / 100).toFixed(2)}`;
	const percent = (used: number, limit: number) =>
		limit > 0 ? Math.min(100, Math.round((used / limit) * 100)) : 0;
	const ACCESS_LABELS: Record<string, string> = {
		viewer: 'Members can view',
		reviewer: 'Members can comment',
		editor: 'Members can edit'
	};
</script>

<svelte:head><title>{team?.name ?? 'Team'} · TexInk</title></svelte:head>

<div class="mx-auto flex max-w-6xl flex-col gap-6 px-4 py-8">
	<a
		href="/teams"
		class="text-muted-foreground hover:text-foreground -mb-2 inline-flex w-fit items-center gap-1 text-sm"
	>
		<ArrowLeftIcon class="size-4" />Teams
	</a>

	{#if !team && !error}
		<Skeleton class="h-10 w-64" />
		<Skeleton class="h-64 w-full" />
	{:else if team}
		<div class="flex flex-wrap items-center gap-3">
			<span
				class="bg-primary/10 text-primary grid size-10 shrink-0 place-items-center rounded-md font-semibold"
				aria-hidden="true"
			>
				{team.name.slice(0, 1).toUpperCase()}
			</span>
			<div class="grid min-w-0 flex-1 gap-0.5">
				<h1 class="truncate text-2xl font-semibold tracking-tight">{team.name}</h1>
				<p class="text-muted-foreground text-sm" data-testid="team-plan">
					{team.plan_name} plan · {team.members.length}
					{team.members.length === 1 ? 'member' : 'members'}{team.team_features
						? ` · ${team.seats} ${team.seats === 1 ? 'seat' : 'seats'}`
						: ''}
				</p>
			</div>
			{#if admin}<Badge variant="secondary">You are an admin</Badge>{/if}
		</div>
	{/if}

	{#if notice}
		<Alert><AlertDescription>{notice}</AlertDescription></Alert>
	{/if}
	{#if error}
		<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
	{/if}

	{#if team}
		{#if activating}
			<Alert data-testid="team-activating">
				<Spinner class="size-4" />
				<AlertTitle>Thank you!</AlertTitle>
				<AlertDescription>The Team plan is being switched on.</AlertDescription>
			</Alert>
		{/if}

		{#if admin && !team.team_features && !activating}
			<Card data-testid="team-upgrade">
				<CardHeader>
					<div class="flex flex-wrap items-center justify-between gap-3">
						<div class="grid gap-1.5">
							<CardTitle>Start the Team plan</CardTitle>
							<CardDescription>
								Invite people, share templates and pool storage and AI credits. One seat per member;
								seats follow the team as people join and leave.
							</CardDescription>
						</div>
						<div
							class="bg-muted inline-flex rounded-md p-0.5"
							role="radiogroup"
							aria-label="Billing period"
						>
							{#each [{ v: false, l: 'Monthly' }, { v: true, l: 'Yearly −20%' }] as o (o.l)}
								<button
									type="button"
									role="radio"
									aria-checked={annual === o.v}
									class={cn(
										'rounded px-2.5 py-1 text-xs font-medium',
										annual === o.v
											? 'bg-background shadow-sm'
											: 'text-muted-foreground hover:text-foreground'
									)}
									onclick={() => (annual = o.v)}
								>
									{o.l}
								</button>
							{/each}
						</div>
					</div>
				</CardHeader>
				<CardContent class="flex flex-wrap items-end justify-between gap-4">
					<p class="flex items-baseline gap-1">
						<span class="text-2xl font-semibold tracking-tight">
							{money(annual ? team.seat_price_annual_monthly_cents : team.seat_price_monthly_cents)}
						</span>
						<span class="text-muted-foreground text-sm">per seat / month</span>
					</p>
					<Button
						onclick={() => redirect('checkout')}
						disabled={busy != null || !team.billing?.available}
					>
						{#if busy === 'checkout'}<Spinner class="size-4" />{/if}
						Start for {team.members.length}
						{team.members.length === 1 ? 'seat' : 'seats'}
					</Button>
				</CardContent>
			</Card>
		{/if}

		{#if admin && sub && liveSub && (sub.status === 'past_due' || sub.status === 'unpaid')}
			<Alert variant="destructive" data-testid="team-past-due">
				<AlertTitle>A payment for the team failed</AlertTitle>
				<AlertDescription>
					Update the card{sub.grace_until ? ` by ${formatDate(sub.grace_until)}` : ''} to keep the Team
					plan.
				</AlertDescription>
			</Alert>
		{/if}

		<Tabs bind:value={tab} onValueChange={loadTab}>
			<TabsList class="no-scrollbar max-w-full overflow-x-auto">
				<TabsTrigger value="members">Members</TabsTrigger>
				<TabsTrigger value="templates">Templates</TabsTrigger>
				{#if admin}
					<TabsTrigger value="projects">Projects</TabsTrigger>
					<TabsTrigger value="usage">Usage</TabsTrigger>
					<TabsTrigger value="settings">Settings</TabsTrigger>
				{/if}
			</TabsList>

			<TabsContent value="members" class="grid gap-4 pt-3">
				{#if admin}
					<form class="flex flex-wrap items-end gap-2" onsubmit={invite}>
						<div class="grid min-w-56 flex-1 gap-1.5">
							<Label for="invite-email">Invite by email</Label>
							<Input
								id="invite-email"
								type="email"
								placeholder="name@example.org"
								bind:value={email}
								disabled={!team.team_features}
							/>
						</div>
						<Select
							aria-label="Role"
							bind:value={inviteRole}
							class="w-32"
							disabled={!team.team_features}
						>
							<option value="member">Member</option>
							<option value="admin">Admin</option>
						</Select>
						<Button
							type="submit"
							disabled={!team.team_features || busy === 'invite' || email.trim() === ''}
						>
							Invite
						</Button>
					</form>
					{#if !team.team_features}
						<p class="text-muted-foreground -mt-2 text-xs">Inviting people needs the Team plan.</p>
					{/if}
				{/if}

				<ul class="divide-y rounded-lg border" data-testid="team-members">
					{#each team.members as member (member.user_id)}
						<li class="flex flex-wrap items-center gap-3 px-4 py-3" data-testid="team-member">
							<span
								class="bg-muted grid size-8 shrink-0 place-items-center rounded-full text-xs font-medium"
								aria-hidden="true"
							>
								{member.name.slice(0, 1).toUpperCase()}
							</span>
							<div class="grid min-w-0 flex-1 gap-0.5">
								<p class="truncate text-sm font-medium">
									{member.name}{member.user_id === me ? ' (you)' : ''}
								</p>
								<p class="text-muted-foreground truncate text-xs">
									{member.email ?? ''}{member.email ? ' · ' : ''}{member.last_seen_at
										? `active ${formatRelative(member.last_seen_at)}`
										: `joined ${formatDate(member.joined_at)}`}
								</p>
							</div>
							{#if admin && member.user_id !== me}
								<Select
									aria-label="Role of {member.name}"
									size="sm"
									class="w-28"
									value={member.role}
									disabled={busy === `role-${member.user_id}`}
									onchange={(e) => setRole(member, e.currentTarget.value as 'admin' | 'member')}
								>
									<option value="member">Member</option>
									<option value="admin">Admin</option>
								</Select>
							{:else}
								<span class="text-muted-foreground text-sm">
									{member.role === 'admin' ? 'Admin' : 'Member'}
								</span>
							{/if}
							{#if admin || member.user_id === me}
								<DropdownMenu>
									<DropdownMenuTrigger>
										{#snippet child({ props })}
											<Button
												{...props}
												variant="ghost"
												size="icon"
												class="size-8"
												aria-label="More for {member.name}"
											>
												<EllipsisIcon />
											</Button>
										{/snippet}
									</DropdownMenuTrigger>
									<DropdownMenuContent align="end">
										<DropdownMenuItem variant="destructive" onclick={() => remove(member)}>
											{member.user_id === me ? 'Leave team' : 'Remove from team'}
										</DropdownMenuItem>
									</DropdownMenuContent>
								</DropdownMenu>
							{/if}
						</li>
					{/each}
				</ul>

				{#if admin}
					<JoinRequests teamId={id} onchange={() => load()} />
				{/if}

				{#if admin && team.invitations.length > 0}
					<section class="grid gap-2" aria-label="Pending invitations">
						<h2 class="text-muted-foreground text-xs font-medium tracking-wide uppercase">
							Pending invitations
						</h2>
						<ul class="divide-y rounded-lg border">
							{#each team.invitations as invitation (invitation.id)}
								<li class="flex flex-wrap items-center gap-x-3 gap-y-1 px-4 py-2.5 text-sm">
									<span class="min-w-0 flex-1 basis-full truncate sm:basis-auto">
										{invitation.email}
									</span>
									<span class="text-muted-foreground text-xs">
										{invitation.role === 'admin' ? 'Admin' : 'Member'} · sent {formatRelative(
											invitation.sent_at
										)}
									</span>
									<Button
										size="sm"
										variant="ghost"
										disabled={busy === `inv-${invitation.id}`}
										onclick={() => cancelInvitation(invitation)}
									>
										Cancel
									</Button>
								</li>
							{/each}
						</ul>
					</section>
				{/if}
			</TabsContent>

			<TabsContent value="templates" class="grid gap-3 pt-3">
				{#if templates.length === 0}
					<p
						class="text-muted-foreground rounded-lg border border-dashed px-4 py-8 text-center text-sm"
					>
						No team templates yet. Open a team project, choose Share and turn on Team template.
					</p>
				{:else}
					<ul class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3" data-testid="team-templates">
						{#each templates as template (template.id)}
							<li class="flex flex-col gap-3 rounded-lg border p-4">
								<div class="flex items-start gap-2.5">
									<FileTextIcon class="text-muted-foreground mt-0.5 size-4 shrink-0" />
									<div class="grid min-w-0 gap-0.5">
										<p class="truncate text-sm font-medium">{template.name}</p>
										<p class="text-muted-foreground text-xs">By {template.owner_name}</p>
									</div>
								</div>
								<Button
									size="sm"
									variant="outline"
									class="mt-auto"
									disabled={busy != null}
									onclick={() => useTemplate(template)}
								>
									{#if busy === `tpl-${template.id}`}<Spinner class="size-4" />{/if}
									Use this template
								</Button>
							</li>
						{/each}
					</ul>
				{/if}
			</TabsContent>

			{#if admin}
				<TabsContent value="projects" class="grid gap-4 pt-3">
					{#if !projects}
						<Skeleton class="h-40" />
					{:else}
						<div class="grid grid-cols-3 gap-3" data-testid="team-project-counts">
							{#each [{ l: 'Active', n: projects.active }, { l: 'Archived', n: projects.archived }, { l: 'In trash', n: projects.trashed }] as c (c.l)}
								<div class="rounded-lg border p-3">
									<p class="text-muted-foreground text-xs">{c.l}</p>
									<p class="text-2xl font-semibold tabular-nums">{c.n}</p>
								</div>
							{/each}
						</div>
						<ul class="divide-y rounded-lg border">
							{#each projects.projects as p (p.id)}
								<li class="flex flex-wrap items-center gap-x-3 gap-y-1 px-4 py-2.5 text-sm">
									<a
										href="/project/{p.id}"
										class="min-w-0 flex-1 truncate font-medium hover:underline"
									>
										{p.name}
									</a>
									{#if p.template}<Badge variant="secondary">Template</Badge>{/if}
									<span class="text-muted-foreground text-xs">
										{p.owner_name} · {p.team_access
											? ACCESS_LABELS[p.team_access]
											: 'Shared by invitation'} · {p.state === 'active'
											? formatRelative(p.last_activity_at)
											: p.state === 'archived'
												? 'Archived'
												: 'In trash'}
									</span>
								</li>
							{:else}
								<li class="text-muted-foreground px-4 py-6 text-center text-sm">
									No team projects yet. Create one from Projects and pick this team.
								</li>
							{/each}
						</ul>
					{/if}
				</TabsContent>

				<TabsContent value="usage" class="grid gap-4 pt-3">
					{#if !usage}
						<Skeleton class="h-40" />
					{:else}
						<div class="grid gap-3 sm:grid-cols-2">
							{#each [{ l: 'Storage', used: usage.storage_bytes, limit: usage.storage_limit_bytes, text: `${formatBytes(usage.storage_bytes)} of ${formatBytes(usage.storage_limit_bytes)}` }, { l: 'AI credits this month', used: usage.ai_credits, limit: usage.ai_credits_monthly, text: `${Math.round(usage.ai_credits).toLocaleString('en-US')} of ${usage.ai_credits_monthly.toLocaleString('en-US')}` }] as m (m.l)}
								<div class="grid gap-2 rounded-lg border p-4">
									<div class="flex items-baseline justify-between gap-2 text-sm">
										<span class="font-medium">{m.l}</span>
										<span class="text-muted-foreground tabular-nums">{m.text}</span>
									</div>
									<div class="bg-muted h-1.5 overflow-hidden rounded-full">
										<div
											class="bg-primary h-full rounded-full"
											style="width: {percent(m.used, m.limit)}%"
										></div>
									</div>
								</div>
							{/each}
						</div>
						<div class="overflow-x-auto rounded-lg border">
							<table class="w-full text-sm" data-testid="team-usage">
								<thead class="text-muted-foreground border-b text-left text-xs">
									<tr>
										<th class="px-4 py-2 font-medium">Member</th>
										<th class="px-4 py-2 text-right font-medium">Projects</th>
										<th class="px-4 py-2 text-right font-medium">Storage</th>
										<th class="px-4 py-2 text-right font-medium">AI credits</th>
										<th class="px-4 py-2 text-right font-medium">Compiles</th>
									</tr>
								</thead>
								<tbody class="divide-y">
									{#each usage.members as row (row.user_id)}
										<tr>
											<td class="px-4 py-2">{row.name}</td>
											<td class="px-4 py-2 text-right tabular-nums">{row.projects}</td>
											<td class="px-4 py-2 text-right tabular-nums">
												{formatBytes(row.storage_bytes)}
											</td>
											<td class="px-4 py-2 text-right tabular-nums">
												{row.ai_credits.toLocaleString('en-US', { maximumFractionDigits: 1 })}
											</td>
											<td class="px-4 py-2 text-right tabular-nums">{row.compiles}</td>
										</tr>
									{/each}
								</tbody>
							</table>
						</div>
						<p class="text-muted-foreground text-xs">Since {formatDate(usage.since)}.</p>
					{/if}
				</TabsContent>

				<TabsContent value="settings" class="grid gap-4 pt-3">
					<Card>
						<CardHeader>
							<CardTitle>Team</CardTitle>
						</CardHeader>
						<CardContent class="grid gap-5">
							<form class="flex flex-wrap items-end gap-2" onsubmit={saveSettings}>
								<div class="grid min-w-56 flex-1 gap-1.5">
									<Label for="team-rename">Name</Label>
									<Input id="team-rename" bind:value={rename} maxlength={80} />
								</div>
								<Button
									type="submit"
									variant="outline"
									disabled={busy === 'rename' || rename.trim() === '' || rename === team.name}
								>
									Save
								</Button>
							</form>
							<div class="flex items-center gap-3">
								<Switch
									id="team-ai"
									checked={team.ai_enabled}
									disabled={busy === 'ai'}
									onCheckedChange={setAi}
								/>
								<Label for="team-ai" class="grid gap-0.5 font-normal">
									AI assistant for the team
									<span class="text-muted-foreground text-xs">
										When off, nobody can use AI in the team’s projects.
									</span>
								</Label>
							</div>
						</CardContent>
					</Card>
					<TeamDomains teamId={id} enabled={team.team_features} />
					<TeamSso teamId={id} enabled={team.team_features} />
					<Card>
						<CardHeader>
							<CardTitle>Audit trail</CardTitle>
							<CardDescription>
								Every invitation, role change, share, access and plan change in the team. The
								spreadsheet has the full history.
							</CardDescription>
						</CardHeader>
						<CardContent class="grid gap-3">
							<TeamActivity teamId={id} />
							<Button
								variant="outline"
								class="justify-self-start"
								onclick={downloadAudit}
								disabled={busy === 'audit'}
							>
								<DownloadIcon />Download CSV
							</Button>
						</CardContent>
					</Card>
					{#if team.billing?.can_manage}
						<Card>
							<CardHeader>
								<CardTitle>Billing</CardTitle>
								<CardDescription>
									{#if sub && liveSub}
										{sub.seats}
										{sub.seats === 1 ? 'seat' : 'seats'}, billed {sub.period === 'annual'
											? 'yearly'
											: 'monthly'}. {sub.cancel_at_period_end ? 'Ends' : 'Renews'} on {formatDate(
											sub.current_period_end
										)}.
									{:else}
										Invoices and the card on file.
									{/if}
								</CardDescription>
							</CardHeader>
							<CardContent>
								<Button
									variant="outline"
									onclick={() => redirect('portal')}
									disabled={busy != null}
								>
									<CreditCardIcon />Manage billing
								</Button>
							</CardContent>
						</Card>
					{/if}
				</TabsContent>
			{/if}
		</Tabs>
	{/if}
</div>

{#if confirm}
	<ConfirmDialog
		open={true}
		title={confirm.title}
		description={confirm.description}
		confirmLabel={confirm.action}
		destructive
		onConfirm={async () => {
			const c = confirm;
			if (c) await c.run();
			confirm = null;
		}}
	/>
{/if}
