<script lang="ts">
	import BanIcon from '@lucide/svelte/icons/ban';
	import RotateCcwIcon from '@lucide/svelte/icons/rotate-ccw';
	import { resolve } from '$app/paths';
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
		CardHeader,
		CardTitle,
		Dialog,
		DialogContent,
		DialogDescription,
		DialogFooter,
		DialogHeader,
		DialogTitle,
		Input,
		Label,
		Skeleton,
		Tabs,
		TabsContent,
		TabsList,
		TabsTrigger
	} from '@texink/ui';

	import AuditList from '#lib/audit-list.svelte';
	import BackLink from '#lib/back-link.svelte';
	import BarList from '#lib/bar-list.svelte';
	import BillingPanel from '#lib/billing-panel.svelte';
	import { HEALTH_LABEL, healthTone } from '#lib/crm.ts';
	import CustomerNotes from '#lib/customer-notes.svelte';
	import CustomerRelationship from '#lib/customer-relationship.svelte';
	import {
		formatDate,
		formatDateTime,
		formatNumber,
		formatRelative,
		formatUsd
	} from '#lib/format.ts';
	import GrantsCard from '#lib/grants-card.svelte';
	import LifetimePanel from '#lib/lifetime-panel.svelte';
	import PageHeader from '#lib/page-header.svelte';
	import PlanSummary from '#lib/plan-summary.svelte';
	import ProjectTable from '#lib/project-table.svelte';
	import SupportList from '#lib/support-list.svelte';
	import { message, session } from '#lib/session.svelte.ts';
	import Timeline from '#lib/timeline.svelte';
	import ConfirmDialog from '#lib/ui/confirm-dialog.svelte';
	import ViewAsButton from '#lib/view-as-button.svelte';
	import WorkspaceActions from '#lib/workspace-actions.svelte';

	const id = $derived(page.params.id ?? '');
	let detail = $state<Schema<'AdminUserDetail'> | null>(null);
	let error = $state<string | null>(null);
	let banOpen = $state(false);
	let unbanOpen = $state(false);
	let reason = $state('');
	let busy = $state(false);
	let banError = $state<string | null>(null);
	let crm = $state<Schema<'CustomerCrm'> | null>(null);
	let tab = $state<
		'billing' | 'timeline' | 'relationship' | 'support' | 'notes' | 'projects' | 'usage' | 'audit'
	>((page.url.searchParams.get('tab') as 'billing' | null) ?? 'billing');

	async function load() {
		try {
			const { data } = await session.api.GET('/api/v1/admin/users/{id}', {
				params: { path: { id } }
			});
			detail = data ?? null;
			error = null;
		} catch (e) {
			error = message(e);
		}
	}

	$effect(() => {
		void id;
		void load();
		crm = null;
		session.api
			.GET('/api/v1/admin/users/{id}/crm', { params: { path: { id } } })
			.then(({ data }) => (crm = data ?? null))
			.catch(() => undefined);
	});

	async function ban(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		banError = null;
		try {
			await session.api.POST('/api/v1/admin/users/{id}/ban', {
				params: { path: { id } },
				body: { reason }
			});
			banOpen = false;
			await load();
		} catch (e) {
			banError = message(e);
		} finally {
			busy = false;
		}
	}

	const user = $derived(detail?.user);
	const self = $derived(user?.id === session.me?.id);
</script>

{#if error}
	<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
{:else if !detail || !user}
	<Skeleton class="mb-4 h-12 w-72" />
	<div class="grid gap-4 lg:grid-cols-3">
		<Skeleton class="h-72 lg:col-span-2" /><Skeleton class="h-72" />
	</div>
{:else}
	<PageHeader title={user.display_name} description={user.email}>
		{#snippet back()}<BackLink href={resolve('/users')} label="Users" />{/snippet}
		{#snippet actions()}
			{#if crm?.health}
				<Badge variant={healthTone(crm.health.level)} title="Account health score">
					{HEALTH_LABEL[crm.health.level] ?? crm.health.level} · {crm.health.score}
				</Badge>
			{/if}
			{#if !self}<ViewAsButton user={user.id} name={user.display_name || user.email} />{/if}
			<WorkspaceActions workspace={detail!.workspace_id} name={user.email} onChange={load} />
			{#if user.banned_at}
				<Button variant="outline" size="sm" onclick={() => (unbanOpen = true)}>
					<RotateCcwIcon />Lift ban
				</Button>
			{:else if !self}
				<Button
					variant="destructive"
					size="sm"
					onclick={() => {
						reason = '';
						banError = null;
						banOpen = true;
					}}
				>
					<BanIcon />Ban
				</Button>
			{/if}
		{/snippet}
	</PageHeader>

	{#if user.banned_at}
		<Alert variant="destructive" class="mb-4">
			<AlertTitle>Banned {formatRelative(user.banned_at)}</AlertTitle>
			<AlertDescription>{user.ban_reason}</AlertDescription>
		</Alert>
	{/if}

	<div class="mb-4"><LifetimePanel userId={id} onChange={load} /></div>

	<div class="grid gap-4 lg:grid-cols-3">
		<div class="lg:col-span-2">
			<PlanSummary
				entitlements={detail.entitlements}
				usage={detail.usage}
				credits={detail.credits}
			/>
		</div>
		<Card>
			<CardHeader><CardTitle class="text-base">Account</CardTitle></CardHeader>
			<CardContent>
				<dl class="space-y-2 text-sm">
					<div class="flex justify-between gap-2">
						<dt class="text-muted-foreground">Joined</dt>
						<dd>{formatDate(user.created_at)}</dd>
					</div>
					<div class="flex justify-between gap-2">
						<dt class="text-muted-foreground">Last seen</dt>
						<dd>{user.last_seen_at ? formatDateTime(user.last_seen_at) : 'Never'}</dd>
					</div>
					<div class="flex justify-between gap-2">
						<dt class="text-muted-foreground">Active days, last 30</dt>
						<dd class="tabular-nums">{detail.active_days_30}</dd>
					</div>
					<div class="flex justify-between gap-2">
						<dt class="text-muted-foreground">AI this month</dt>
						<dd class="tabular-nums">
							{formatNumber(detail.usage.ai_calls_month)} calls · {formatUsd(
								detail.usage.ai_cost_month_micro_usd
							)}
						</dd>
					</div>
					<div>
						<dt class="text-muted-foreground mb-1">Teams</dt>
						<dd class="flex flex-wrap gap-1">
							{#each detail.teams as t (t.id)}
								<a href={resolve('/teams/[id]', { id: t.id })}>
									<Badge variant="secondary">{t.name} · {t.role}</Badge>
								</a>
							{:else}
								<span class="text-muted-foreground">None</span>
							{/each}
						</dd>
					</div>
					<div class="flex justify-between gap-2">
						<dt class="text-muted-foreground">User id</dt>
						<dd class="truncate font-mono text-xs">{user.id}</dd>
					</div>
				</dl>
			</CardContent>
		</Card>
	</div>

	<Tabs value={tab} onValueChange={(v) => (tab = v as typeof tab)} class="mt-8">
		<div class="-mx-1 overflow-x-auto px-1">
			<TabsList>
				<TabsTrigger value="billing">Billing</TabsTrigger>
				<TabsTrigger value="timeline">Timeline</TabsTrigger>
				<TabsTrigger value="relationship">Relationship</TabsTrigger>
				<TabsTrigger value="support">Support</TabsTrigger>
				<TabsTrigger value="notes">Notes</TabsTrigger>
				<TabsTrigger value="projects">Projects ({detail.projects.length})</TabsTrigger>
				<TabsTrigger value="usage">AI and grants</TabsTrigger>
				<TabsTrigger value="audit">Admin actions</TabsTrigger>
			</TabsList>
		</div>
		<TabsContent value="billing" class="pt-3">
			<BillingPanel workspace={detail.workspace_id} onChange={load} />
		</TabsContent>
		<TabsContent value="timeline" class="pt-3">
			<Timeline workspace={detail.workspace_id} />
		</TabsContent>
		<TabsContent value="relationship" class="pt-3">
			{#if crm}<CustomerRelationship {crm} />{:else}<Skeleton class="h-48" />{/if}
		</TabsContent>
		<TabsContent value="support" class="pt-3">
			<SupportList user={user.id} />
		</TabsContent>
		<TabsContent value="notes" class="pt-3">
			<div class="max-w-2xl"><CustomerNotes user={user.id} /></div>
		</TabsContent>
		<TabsContent value="projects" class="pt-3">
			<ProjectTable projects={detail.projects} empty="No projects." />
		</TabsContent>
		<TabsContent value="usage" class="pt-3">
			<div class="grid gap-4 lg:grid-cols-2">
				<BarList
					title="AI usage this month, by feature"
					format={formatUsd}
					empty="No AI calls this month."
					rows={detail.ai_month.map((r) => ({
						key: r.key,
						label: r.label,
						value: r.cost_micro_usd,
						detail: `${formatNumber(r.calls)} calls`
					}))}
				/>
				<GrantsCard
					workspace={detail.workspace_id}
					subscriptions={detail.subscriptions}
					grants={detail.grants}
					creditGrants={detail.credit_grants}
					onChange={load}
				/>
			</div>
		</TabsContent>
		<TabsContent value="audit" class="pt-3">
			<Card>
				<CardContent class="pt-4"><AuditList entries={detail.audit} /></CardContent>
			</Card>
		</TabsContent>
	</Tabs>

	<Dialog bind:open={banOpen}>
		<DialogContent>
			<form onsubmit={ban} class="grid gap-4">
				<DialogHeader>
					<DialogTitle>Ban {user.email}?</DialogTitle>
					<DialogDescription>
						They are signed out everywhere at once and every request is refused. Their projects stay
						as they are, and collaborators keep access.
					</DialogDescription>
				</DialogHeader>
				<div class="grid gap-1.5">
					<Label for="ban-reason">Reason</Label>
					<Input
						id="ban-reason"
						required
						maxlength={300}
						placeholder="Spam projects"
						bind:value={reason}
					/>
				</div>
				{#if banError}<Alert variant="destructive">
						<AlertDescription>{banError}</AlertDescription>
					</Alert>{/if}
				<DialogFooter>
					<Button type="button" variant="outline" onclick={() => (banOpen = false)}>Cancel</Button>
					<Button type="submit" variant="destructive" disabled={busy}>Ban account</Button>
				</DialogFooter>
			</form>
		</DialogContent>
	</Dialog>

	<ConfirmDialog
		bind:open={unbanOpen}
		title="Lift the ban on {user.email}?"
		description="They can sign in and work again at once."
		confirmLabel="Lift ban"
		onConfirm={async () => {
			await session.api.DELETE('/api/v1/admin/users/{id}/ban', { params: { path: { id } } });
			await load();
		}}
	/>
{/if}
