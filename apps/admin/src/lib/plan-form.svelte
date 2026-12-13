<script lang="ts">
	import type { Schema } from '@texink/api-client';
	import {
		Alert,
		AlertDescription,
		Button,
		Dialog,
		DialogContent,
		DialogDescription,
		DialogFooter,
		DialogHeader,
		DialogTitle,
		Input,
		Label,
		Switch
	} from '@texink/ui';

	import { message } from './session.svelte.ts';

	type Plan = Schema<'PlanRow'>;

	interface Props {
		open: boolean;
		/** The plan to edit, or the template of a new contract plan. */
		plan: Plan | null;
		creating: boolean;
		onSave: (plan: Plan) => Promise<void>;
	}

	let { open = $bindable(), plan, creating, onSave }: Props = $props();

	const GIB = 1024 ** 3;
	let form = $state<Record<string, string>>({});
	let flags = $state<Record<string, boolean>>({});
	let error = $state<string | null>(null);
	let busy = $state(false);

	const NUMBERS: {
		key: keyof Plan;
		label: string;
		unit?: string;
		nullable?: boolean;
		gib?: boolean;
		cents?: boolean;
	}[] = [
		{ key: 'price_monthly_cents', label: 'Price, monthly', unit: 'USD', cents: true },
		{
			key: 'price_annual_monthly_cents',
			label: 'Price per month, annual',
			unit: 'USD',
			cents: true
		},
		{ key: 'compile_timeout_secs', label: 'Compile time limit', unit: 's' },
		{ key: 'concurrent_compiles', label: 'Simultaneous compiles' },
		{ key: 'compile_weight', label: 'Scheduling weight' },
		{ key: 'max_projects', label: 'Projects', nullable: true },
		{ key: 'collaborators_per_project', label: 'Collaborators per project', nullable: true },
		{ key: 'history_days', label: 'Version history', unit: 'days', nullable: true },
		{ key: 'storage_bytes', label: 'Storage', unit: 'GiB', gib: true },
		{ key: 'storage_bytes_per_seat', label: 'Storage per seat', unit: 'GiB', gib: true },
		{ key: 'ai_credits_monthly', label: 'AI credits a month' },
		{ key: 'images_monthly', label: 'Images a month' },
		{ key: 'personal_access_tokens', label: 'Access tokens' }
	];
	const FLAGS: { key: keyof Plan; label: string }[] = [
		{ key: 'per_seat', label: 'Priced per seat' },
		{ key: 'github_sync', label: 'GitHub sync' },
		{ key: 'mcp_write', label: 'MCP write access' },
		{ key: 'zotero', label: 'Zotero' },
		{ key: 'team_features', label: 'Team workspace and console' }
	];

	$effect(() => {
		if (!open || !plan) return;
		error = null;
		const f: Record<string, string> = {
			plan: creating ? '' : plan.plan,
			display_name: creating ? '' : plan.display_name
		};
		for (const n of NUMBERS) {
			const v = plan[n.key] as number | null;
			f[n.key] =
				v === null || v === undefined
					? ''
					: n.gib
						? String(+(v / GIB).toFixed(2))
						: n.cents
							? String(v / 100)
							: String(v);
		}
		form = f;
		flags = Object.fromEntries(FLAGS.map((x) => [x.key, Boolean(plan[x.key])]));
	});

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		if (!plan) return;
		const next: Record<string, unknown> = { ...plan, ...flags };
		next.plan = creating ? (form.plan ?? '').trim() : plan.plan;
		next.display_name = form.display_name ?? '';
		for (const n of NUMBERS) {
			const raw = (form[n.key] ?? '').trim();
			if (raw === '') {
				if (!n.nullable) {
					error = `${n.label} is required.`;
					return;
				}
				next[n.key] = null;
				continue;
			}
			const v = Number(raw);
			next[n.key] = n.gib ? Math.round(v * GIB) : n.cents ? Math.round(v * 100) : Math.round(v);
		}
		busy = true;
		error = null;
		try {
			await onSave(next as Plan);
			open = false;
		} catch (e) {
			error = message(e);
		} finally {
			busy = false;
		}
	}
</script>

<Dialog bind:open>
	<DialogContent class="max-h-[90dvh] overflow-y-auto sm:max-w-2xl">
		<form onsubmit={submit} class="grid gap-4">
			<DialogHeader>
				<DialogTitle>{creating ? 'New contract plan' : `Edit ${plan?.display_name}`}</DialogTitle>
				<DialogDescription>
					{#if creating}
						A plan for one institution with its own limits. It stays off the pricing page; assign it
						with a plan grant on the organization or the user.
					{:else}
						Every workspace on this plan gets the new limits on its next request. Leave a field
						empty for unlimited where that is allowed. Changing a price here does not change Stripe.
					{/if}
				</DialogDescription>
			</DialogHeader>
			<div class="grid gap-3 sm:grid-cols-2">
				{#if creating}
					<div class="grid gap-1.5">
						<Label for="plan-id">Plan id</Label>
						<Input
							id="plan-id"
							required
							placeholder="uni-lyon"
							pattern="[a-z][a-z0-9\-]{'{1,39}'}"
							bind:value={() => form.plan ?? '', (v) => (form.plan = v)}
						/>
					</div>
				{/if}
				<div class="grid gap-1.5">
					<Label for="plan-name">Name</Label>
					<Input
						id="plan-name"
						required
						maxlength={60}
						bind:value={() => form.display_name ?? '', (v) => (form.display_name = v)}
					/>
				</div>
			</div>
			<div class="grid gap-3 sm:grid-cols-3">
				{#each NUMBERS as n (n.key)}
					<div class="grid gap-1.5">
						<Label for="plan-{n.key}" class="text-xs">
							{n.label}{n.unit ? ` (${n.unit})` : ''}
						</Label>
						<Input
							id="plan-{n.key}"
							type="number"
							min="0"
							step={n.gib || n.cents ? 'any' : '1'}
							placeholder={n.nullable ? 'Unlimited' : ''}
							bind:value={
								() => form[n.key] ?? '', (v) => (form[n.key] = v == null ? '' : String(v))
							}
						/>
					</div>
				{/each}
			</div>
			<div class="grid gap-2 sm:grid-cols-2">
				{#each FLAGS as f (f.key)}
					<div class="flex items-center gap-2">
						<Switch
							id="plan-{f.key}"
							bind:checked={() => flags[f.key] ?? false, (v) => (flags[f.key] = v)}
						/>
						<Label for="plan-{f.key}">{f.label}</Label>
					</div>
				{/each}
			</div>
			{#if error}<Alert variant="destructive">
					<AlertDescription>{error}</AlertDescription>
				</Alert>{/if}
			<DialogFooter>
				<Button type="button" variant="outline" onclick={() => (open = false)}>Cancel</Button>
				<Button type="submit" disabled={busy}>{creating ? 'Create plan' : 'Save limits'}</Button>
			</DialogFooter>
		</form>
	</DialogContent>
</Dialog>
