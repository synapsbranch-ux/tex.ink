<script lang="ts">
	import XIcon from '@lucide/svelte/icons/x';
	import { resolve } from '$app/paths';
	import type { Schema } from '@texink/api-client';
	import {
		Alert,
		AlertDescription,
		Badge,
		Button,
		Input,
		Label,
		Switch,
		Textarea
	} from '@texink/ui';

	import { formatRelative } from '#lib/format.ts';
	import { describeRules } from '#lib/ops.ts';
	import PageHeader from '#lib/page-header.svelte';
	import { message, session } from '#lib/session.svelte.ts';
	import Table from '#lib/table.svelte';
	import ConfirmDialog from '#lib/ui/confirm-dialog.svelte';
	import Select from '#lib/ui/select.svelte';

	type Flag = Schema<'FeatureFlag'>;

	/** Lowercase letters, digits, dots, dashes, underscores; starts with a letter. */
	const KEY_PATTERN = '[a-z][a-z0-9_.\\-]{1,62}';

	let flags = $state<Flag[]>([]);
	let plans = $state<{ id: string; name: string }[]>([]);
	let error = $state<string | null>(null);
	let notice = $state<string | null>(null);

	let newKey = $state('');
	let newDescription = $state('');

	let editing = $state<string | null>(null);
	let description = $state('');
	let everyone = $state(false);
	let percent = $state(0);
	let chosenPlans = $state<string[]>([]);
	let overrides = $state<Schema<'FlagOverride'>[]>([]);
	let overrideEmail = $state('');
	let overrideOn = $state('on');
	let busy = $state(false);
	let deleteOpen = $state(false);

	async function load() {
		const [f, p] = await Promise.all([
			session.api.GET('/api/v1/admin/flags'),
			session.api.GET('/api/v1/admin/plans')
		]);
		flags = f.data ?? [];
		plans = (p.data ?? []).map((x) => ({ id: x.plan, name: x.display_name }));
	}

	$effect(() => {
		load().catch((e) => (error = message(e)));
	});

	async function open(flag: Flag) {
		editing = flag.key;
		description = flag.description;
		everyone = flag.everyone;
		percent = flag.percent;
		chosenPlans = [...flag.plans];
		notice = null;
		const { data } = await session.api.GET('/api/v1/admin/flags/{key}/overrides', {
			params: { path: { key: flag.key } }
		});
		overrides = data ?? [];
	}

	async function create(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		error = null;
		try {
			const { data } = await session.api.POST('/api/v1/admin/flags', {
				body: { key: newKey, description: newDescription }
			});
			newKey = '';
			newDescription = '';
			await load();
			if (data) await open(data);
		} catch (e) {
			error = message(e);
		} finally {
			busy = false;
		}
	}

	async function save(event: SubmitEvent) {
		event.preventDefault();
		if (!editing) return;
		busy = true;
		error = null;
		try {
			await session.api.PUT('/api/v1/admin/flags/{key}', {
				params: { path: { key: editing } },
				body: { description, everyone, percent: Number(percent), plans: chosenPlans }
			});
			notice = 'Saved. Open apps pick up the change on their next page load.';
			await load();
		} catch (e) {
			error = message(e);
		} finally {
			busy = false;
		}
	}

	async function addOverride(event: SubmitEvent) {
		event.preventDefault();
		if (!editing) return;
		error = null;
		try {
			const { data } = await session.api.POST('/api/v1/admin/flags/{key}/overrides', {
				params: { path: { key: editing } },
				body: { email: overrideEmail, enabled: overrideOn === 'on' }
			});
			overrides = data ?? [];
			overrideEmail = '';
			await load();
		} catch (e) {
			error = message(e);
		}
	}

	async function removeOverride(user: string) {
		if (!editing) return;
		try {
			await session.api.DELETE('/api/v1/admin/flags/{key}/overrides/{user_id}', {
				params: { path: { key: editing, user_id: user } }
			});
			overrides = overrides.filter((o) => o.user_id !== user);
			await load();
		} catch (e) {
			error = message(e);
		}
	}

	async function remove() {
		if (!editing) return;
		await session.api.DELETE('/api/v1/admin/flags/{key}', {
			params: { path: { key: editing } }
		});
		editing = null;
		await load();
	}

	function togglePlan(id: string, on: boolean) {
		chosenPlans = on ? [...chosenPlans, id] : chosenPlans.filter((p) => p !== id);
	}
</script>

<PageHeader
	title="Feature flags"
	description="Turn a feature on for everyone, some plans, a share of accounts, or chosen people, without a new release."
/>

{#if error}<Alert variant="destructive" class="mb-3">
		<AlertDescription>{error}</AlertDescription>
	</Alert>{/if}

<div class="grid items-start gap-4 lg:grid-cols-[1fr_24rem]">
	<div class="grid gap-4">
		<Table label="Feature flags">
			<thead>
				<tr>
					<th>Flag</th>
					<th>On for</th>
					<th>Off by exception</th>
					<th>Changed</th>
				</tr>
			</thead>
			<tbody>
				{#each flags as f (f.key)}
					<tr
						data-href
						class={editing === f.key ? 'bg-muted' : ''}
						onclick={() => open(f)}
						onkeydown={(e) => e.key === 'Enter' && open(f)}
						tabindex="0"
					>
						<td>
							<div class="font-mono text-xs font-medium">{f.key}</div>
							{#if f.description}<div class="text-muted-foreground text-xs">
									{f.description}
								</div>{/if}
						</td>
						<td>
							<Badge variant={f.everyone ? 'secondary' : 'outline'}>{describeRules(f)}</Badge>
						</td>
						<td class="tabular-nums">{f.forced_off || '–'}</td>
						<td class="text-muted-foreground">{formatRelative(f.updated_at)}</td>
					</tr>
				{:else}
					<tr><td colspan="4" class="text-muted-foreground">No flag yet.</td></tr>
				{/each}
			</tbody>
		</Table>
		<p class="text-muted-foreground text-xs">
			The app reads the caller's flags from <code>/api/v1/me/features</code>. A per-account
			exception always wins; then everyone, the plans, and the share of accounts (the same people
			stay in the share as it grows).
		</p>
	</div>

	{#if editing}
		<section class="bg-card grid gap-4 rounded-lg border p-4" aria-labelledby="edit-title">
			<header class="flex items-center justify-between gap-2">
				<h2 id="edit-title" class="font-mono text-sm font-medium">{editing}</h2>
				<Button variant="ghost" size="icon" aria-label="Close" onclick={() => (editing = null)}>
					<XIcon class="size-4" />
				</Button>
			</header>
			<form class="grid gap-3" onsubmit={save}>
				<div class="grid gap-1.5">
					<Label for="flag-description">What it does</Label>
					<Textarea id="flag-description" rows={2} bind:value={description} />
				</div>
				<div class="flex items-center gap-2">
					<Switch id="flag-everyone" bind:checked={everyone} />
					<Label for="flag-everyone">On for everyone</Label>
				</div>
				{#if !everyone}
					<div class="grid gap-1.5">
						<Label for="flag-percent">Share of accounts: {percent}%</Label>
						<input
							id="flag-percent"
							type="range"
							min="0"
							max="100"
							step="5"
							bind:value={percent}
							class="accent-primary"
						/>
					</div>
					<fieldset class="grid gap-2">
						<legend class="mb-1 text-sm font-medium">Plans</legend>
						{#each plans as p (p.id)}
							<div class="flex items-center gap-2">
								<Switch
									id="flag-plan-{p.id}"
									checked={chosenPlans.includes(p.id)}
									onCheckedChange={(v) => togglePlan(p.id, v)}
								/>
								<Label for="flag-plan-{p.id}">{p.name}</Label>
							</div>
						{/each}
					</fieldset>
				{/if}
				{#if notice}<p class="text-muted-foreground text-xs" role="status">{notice}</p>{/if}
				<div class="flex justify-between gap-2">
					<Button type="button" variant="outline" onclick={() => (deleteOpen = true)}>
						Delete flag
					</Button>
					<Button type="submit" disabled={busy}>Save rules</Button>
				</div>
			</form>

			<div class="grid gap-2 border-t pt-4">
				<h3 class="text-sm font-medium">Exceptions</h3>
				<form class="flex flex-wrap gap-2" onsubmit={addOverride}>
					<Input
						type="email"
						required
						placeholder="Email address"
						aria-label="Email address"
						bind:value={overrideEmail}
						class="min-w-40 flex-1"
					/>
					<Select bind:value={overrideOn} aria-label="On or off" class="w-24">
						<option value="on">On</option>
						<option value="off">Off</option>
					</Select>
					<Button type="submit" variant="secondary">Add</Button>
				</form>
				<ul class="grid gap-1">
					{#each overrides as o (o.user_id)}
						<li class="flex items-center justify-between gap-2 text-sm">
							<a
								href={resolve('/users/[id]', { id: o.user_id })}
								class="min-w-0 truncate hover:underline"
							>
								{o.email}
							</a>
							<span class="flex items-center gap-1">
								<Badge variant={o.enabled ? 'secondary' : 'outline'}>
									{o.enabled ? 'On' : 'Off'}
								</Badge>
								<Button
									variant="ghost"
									size="icon"
									class="size-7"
									aria-label="Remove the exception for {o.email}"
									onclick={() => removeOverride(o.user_id)}
								>
									<XIcon class="size-3.5" />
								</Button>
							</span>
						</li>
					{:else}
						<li class="text-muted-foreground text-xs">No exception.</li>
					{/each}
				</ul>
			</div>
		</section>
	{:else}
		<form class="bg-card grid gap-3 rounded-lg border p-4" onsubmit={create}>
			<h2 class="text-sm font-medium">New flag</h2>
			<div class="grid gap-1.5">
				<Label for="new-key">Key</Label>
				<Input
					id="new-key"
					required
					placeholder="new_pdf_viewer"
					pattern={KEY_PATTERN}
					bind:value={newKey}
					class="font-mono"
				/>
			</div>
			<div class="grid gap-1.5">
				<Label for="new-description">What it does</Label>
				<Textarea id="new-description" rows={2} bind:value={newDescription} />
			</div>
			<p class="text-muted-foreground text-xs">
				A new flag is off for everybody until you set rules.
			</p>
			<Button type="submit" disabled={busy}>Create flag</Button>
		</form>
	{/if}
</div>

<ConfirmDialog
	bind:open={deleteOpen}
	title="Delete this flag?"
	description="The feature turns off for everyone who had it, and its exceptions are removed."
	confirmLabel="Delete flag"
	destructive
	onConfirm={remove}
/>
