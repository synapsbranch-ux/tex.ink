<script lang="ts">
	import PencilIcon from '@lucide/svelte/icons/pencil';
	import PlusIcon from '@lucide/svelte/icons/plus';
	import type { Schema } from '@texink/api-client';
	import { Alert, AlertDescription, Badge, Button } from '@texink/ui';

	import { formatBytes, formatLimit, formatNumber } from '#lib/format.ts';
	import PageHeader from '#lib/page-header.svelte';
	import PlanForm from '#lib/plan-form.svelte';
	import { message, session } from '#lib/session.svelte.ts';
	import Table from '#lib/table.svelte';

	type Plan = Schema<'PlanRow'>;
	let plans = $state<Plan[]>([]);
	let error = $state<string | null>(null);
	let notice = $state<string | null>(null);
	let editing = $state<Plan | null>(null);
	let creating = $state(false);
	let open = $state(false);

	async function load() {
		try {
			const { data } = await session.api.GET('/api/v1/admin/plans');
			plans = data ?? [];
		} catch (e) {
			error = message(e);
		}
	}

	$effect(() => {
		void load();
	});

	async function save(plan: Plan) {
		if (creating) {
			await session.api.POST('/api/v1/admin/plans', { body: plan });
			notice = `${plan.display_name} created. Assign it with a plan grant.`;
		} else {
			await session.api.PUT('/api/v1/admin/plans/{plan}', {
				params: { path: { plan: plan.plan } },
				body: plan
			});
			notice = `${plan.display_name} saved.`;
		}
		await load();
	}

	const price = (cents: number) =>
		cents === 0
			? 'Free'
			: (cents / 100).toLocaleString('en-US', { style: 'currency', currency: 'USD' });
</script>

<PageHeader
	title="Plans"
	description="The limits of every plan. Changes apply at once; every change is in the audit log."
>
	{#snippet actions()}
		<Button
			size="sm"
			onclick={() => {
				editing = plans.find((p) => p.plan === 'team') ?? plans[0] ?? null;
				creating = true;
				open = true;
			}}
		>
			<PlusIcon />New contract plan
		</Button>
	{/snippet}
</PageHeader>

{#if error}
	<Alert variant="destructive" class="mb-3"><AlertDescription>{error}</AlertDescription></Alert>
{/if}
{#if notice}
	<Alert class="mb-3"><AlertDescription>{notice}</AlertDescription></Alert>
{/if}

<Table label="Plans">
	<thead>
		<tr>
			<th>Plan</th>
			<th class="num">Price</th>
			<th class="num">Compile</th>
			<th class="num">Storage</th>
			<th class="num">AI credits</th>
			<th class="num">Images</th>
			<th class="num">Collaborators</th>
			<th>Features</th>
			<th class="num">In use</th>
			<th><span class="sr-only">Edit</span></th>
		</tr>
	</thead>
	<tbody>
		{#each plans as p (p.plan)}
			<tr>
				<td>
					<div class="font-medium">{p.display_name}</div>
					<div class="text-muted-foreground flex items-center gap-1 text-xs">
						{p.plan}
						{#if p.custom}<Badge variant="outline">contract</Badge>{/if}
						{#if p.per_seat}<Badge variant="outline">per seat</Badge>{/if}
					</div>
				</td>
				<td class="num whitespace-nowrap">
					{price(p.price_monthly_cents)}
					{#if p.price_annual_monthly_cents !== p.price_monthly_cents}
						<div class="text-muted-foreground text-xs">
							{price(p.price_annual_monthly_cents)} annual
						</div>
					{/if}
				</td>
				<td class="num whitespace-nowrap">{p.compile_timeout_secs} s · {p.concurrent_compiles}×</td>
				<td class="num whitespace-nowrap">
					{formatBytes(p.storage_bytes)}{#if p.storage_bytes_per_seat}<div
							class="text-muted-foreground text-xs"
						>
							+{formatBytes(p.storage_bytes_per_seat)}/seat
						</div>{/if}
				</td>
				<td class="num">{formatNumber(p.ai_credits_monthly)}</td>
				<td class="num">{formatNumber(p.images_monthly)}</td>
				<td class="num">{formatLimit(p.collaborators_per_project)}</td>
				<td>
					<div class="flex flex-wrap gap-1">
						{#if p.github_sync}<Badge variant="secondary">GitHub</Badge>{/if}
						{#if p.mcp_write}<Badge variant="secondary">MCP write</Badge>{/if}
						{#if p.team_features}<Badge variant="secondary">Teams</Badge>{/if}
					</div>
				</td>
				<td class="num">{formatNumber(p.in_use ?? 0)}</td>
				<td>
					<Button
						variant="ghost"
						size="icon-sm"
						aria-label="Edit {p.display_name}"
						onclick={() => {
							editing = p;
							creating = false;
							open = true;
						}}
					>
						<PencilIcon />
					</Button>
				</td>
			</tr>
		{/each}
	</tbody>
</Table>

<PlanForm bind:open plan={editing} {creating} onSave={save} />
