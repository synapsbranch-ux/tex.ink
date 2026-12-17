<script lang="ts">
	import ExternalLinkIcon from '@lucide/svelte/icons/external-link';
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

	import { formatDateTime, formatRelative } from '#lib/format.ts';
	import {
		COMPONENT_LABEL,
		COMPONENT_STATUS_LABEL,
		IMPACT_LABEL,
		INCIDENT_STATUS_LABEL
	} from '#lib/ops.ts';
	import PageHeader from '#lib/page-header.svelte';
	import { message, session } from '#lib/session.svelte.ts';
	import ConfirmDialog from '#lib/ui/confirm-dialog.svelte';
	import Select from '#lib/ui/select.svelte';
	import UptimeBars from '#lib/uptime-bars.svelte';

	type Incident = Schema<'Incident'>;

	let data = $state<Schema<'AdminStatus'> | null>(null);
	let settings = $state<Schema<'OpsSettings'> | null>(null);
	let error = $state<string | null>(null);
	let busy = $state(false);

	let maintenanceMessage = $state('');
	let maintenanceOpen = $state(false);
	/** What the open dialog will do: turn maintenance on (true) or off. */
	let maintenanceTarget = $state(true);

	let title = $state('');
	let impact = $state('minor');
	let status = $state('investigating');
	let components = $state<string[]>([]);
	let text = $state('');

	let updateStatus = $state<Record<string, string>>({});
	let updateText = $state<Record<string, string>>({});
	let deleting = $state<Incident | null>(null);
	let deleteOpen = $state(false);

	async function load() {
		const [s, o] = await Promise.all([
			session.api.GET('/api/v1/admin/status'),
			session.api.GET('/api/v1/admin/settings')
		]);
		data = s.data ?? null;
		settings = o.data ?? null;
		if (settings && !maintenanceMessage) maintenanceMessage = settings.maintenance.message;
	}

	$effect(() => {
		load().catch((e) => (error = message(e)));
	});

	function askMaintenance(enabled: boolean) {
		maintenanceTarget = enabled;
		maintenanceOpen = true;
	}

	async function setMaintenance() {
		const enabled = maintenanceTarget;
		const { data: d } = await session.api.PUT('/api/v1/admin/settings/maintenance', {
			body: { enabled, message: maintenanceMessage }
		});
		settings = d ?? settings;
		await load();
	}

	async function create(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		error = null;
		try {
			const { data: d } = await session.api.POST('/api/v1/admin/status/incidents', {
				body: { title, impact, status, components, message: text }
			});
			data = d ?? data;
			title = '';
			text = '';
			components = [];
		} catch (e) {
			error = message(e);
		} finally {
			busy = false;
		}
	}

	async function postUpdate(event: SubmitEvent, i: Incident) {
		event.preventDefault();
		error = null;
		try {
			const { data: d } = await session.api.POST('/api/v1/admin/status/incidents/{id}/updates', {
				params: { path: { id: i.id } },
				body: { status: updateStatus[i.id] ?? i.status, message: updateText[i.id] ?? '' }
			});
			data = d ?? data;
			updateText[i.id] = '';
		} catch (e) {
			error = message(e);
		}
	}

	async function remove() {
		if (!deleting) return;
		await session.api.DELETE('/api/v1/admin/status/incidents/{id}', {
			params: { path: { id: deleting.id } }
		});
		await load();
	}

	function toggle(key: string, on: boolean) {
		components = on ? [...components, key] : components.filter((c) => c !== key);
	}

	const impactTone = (i: string) =>
		i === 'major' ? 'destructive' : i === 'maintenance' ? 'secondary' : 'outline';
</script>

<PageHeader
	title="Status and maintenance"
	description="The public status page, the incidents on it, and maintenance mode."
>
	{#snippet actions()}
		<Button variant="outline" href="/status" target="_blank" rel="noopener">
			Public page <ExternalLinkIcon class="size-3.5" />
		</Button>
	{/snippet}
</PageHeader>

{#if error}<Alert variant="destructive" class="mb-3">
		<AlertDescription>{error}</AlertDescription>
	</Alert>{/if}

{#if settings}
	<section
		class="bg-card mb-4 grid gap-3 rounded-lg border p-4 {settings.maintenance.enabled
			? 'border-warning'
			: ''}"
		aria-labelledby="maintenance-title"
	>
		<div class="flex flex-wrap items-center justify-between gap-2">
			<div>
				<h2 id="maintenance-title" class="text-sm font-medium">
					Maintenance mode
					<Badge variant={settings.maintenance.enabled ? 'destructive' : 'outline'} class="ml-1">
						{settings.maintenance.enabled ? 'On' : 'Off'}
					</Badge>
				</h2>
				<p class="text-muted-foreground text-xs">
					While on, people can open and read their projects but changes are refused; a red banner
					shows your message. You and other operators keep full access.
				</p>
			</div>
			<Button
				variant={settings.maintenance.enabled ? 'default' : 'destructive'}
				onclick={() => askMaintenance(!settings?.maintenance.enabled)}
			>
				{settings.maintenance.enabled ? 'End maintenance' : 'Start maintenance'}
			</Button>
		</div>
		<div class="grid gap-1.5">
			<Label for="maintenance-message">Message in the banner</Label>
			<Input
				id="maintenance-message"
				maxlength={300}
				placeholder="TexInk is under maintenance. You can read your projects; changes are paused for a few minutes."
				bind:value={maintenanceMessage}
			/>
		</div>
	</section>
{/if}

{#if data}
	<div class="mb-6 grid items-start gap-4 lg:grid-cols-[1fr_22rem]">
		<section class="bg-card grid gap-5 rounded-lg border p-4" aria-labelledby="preview-title">
			<div class="flex items-center justify-between gap-2">
				<h2 id="preview-title" class="text-sm font-medium">What visitors see, last 90 days</h2>
				<Badge variant={data.page.status === 'operational' ? 'secondary' : 'destructive'}>
					{COMPONENT_STATUS_LABEL[data.page.status] ?? data.page.status}
				</Badge>
			</div>
			{#each data.page.components as c (c.key)}
				<UptimeBars
					name={c.name}
					status={c.status}
					statusLabel={COMPONENT_STATUS_LABEL[c.status] ?? c.status}
					uptime={c.uptime}
					days={c.days}
				/>
			{/each}
			<p class="text-muted-foreground text-xs">
				Checked every 5 minutes: the database, the compile queue and its workers, the sign-in
				service, and the AI provider's setup.
			</p>
		</section>

		<form class="bg-card grid gap-3 rounded-lg border p-4" onsubmit={create}>
			<h2 class="text-sm font-medium">Report an incident</h2>
			<div class="grid gap-1.5">
				<Label for="incident-title">Title</Label>
				<Input id="incident-title" required placeholder="Compiles are slow" bind:value={title} />
			</div>
			<div class="grid grid-cols-2 gap-2">
				<div class="grid gap-1.5">
					<Label for="incident-impact">Impact</Label>
					<Select id="incident-impact" bind:value={impact}>
						{#each Object.entries(IMPACT_LABEL) as [k, v] (k)}<option value={k}>{v}</option>{/each}
					</Select>
				</div>
				<div class="grid gap-1.5">
					<Label for="incident-status">Status</Label>
					<Select id="incident-status" bind:value={status}>
						{#each Object.entries(INCIDENT_STATUS_LABEL) as [k, v] (k)}<option value={k}>
								{v}
							</option>{/each}
					</Select>
				</div>
			</div>
			<fieldset class="grid gap-2">
				<legend class="mb-1 text-sm font-medium">Affects</legend>
				{#each Object.entries(COMPONENT_LABEL) as [k, v] (k)}
					<div class="flex items-center gap-2">
						<Switch
							id="incident-c-{k}"
							checked={components.includes(k)}
							onCheckedChange={(on) => toggle(k, on)}
						/>
						<Label for="incident-c-{k}">{v}</Label>
					</div>
				{/each}
				<p class="text-muted-foreground text-xs">None chosen: the whole service.</p>
			</fieldset>
			<div class="grid gap-1.5">
				<Label for="incident-message">First update</Label>
				<Textarea
					id="incident-message"
					required
					rows={3}
					placeholder="We are looking into slower compiles."
					bind:value={text}
				/>
			</div>
			<Button type="submit" disabled={busy}>Publish</Button>
		</form>
	</div>

	<h2 class="mb-3 text-base font-semibold">Incidents, last 90 days</h2>
	<div class="grid gap-3">
		{#each data.incidents as i (i.id)}
			<article class="bg-card rounded-lg border">
				<header class="flex flex-wrap items-center justify-between gap-2 border-b px-4 py-2.5">
					<div class="flex min-w-0 items-center gap-2">
						<h3 class="truncate text-sm font-medium">{i.title}</h3>
						<Badge variant={impactTone(i.impact)}>{IMPACT_LABEL[i.impact] ?? i.impact}</Badge>
						<Badge variant={i.resolved_at ? 'secondary' : 'outline'}>
							{INCIDENT_STATUS_LABEL[i.status] ?? i.status}
						</Badge>
					</div>
					<span class="text-muted-foreground text-xs">
						{i.components.length > 0
							? i.components.map((c) => COMPONENT_LABEL[c] ?? c).join(', ')
							: 'Whole service'} · {formatRelative(i.created_at)}
					</span>
				</header>
				<ol class="grid gap-2 px-4 py-3">
					{#each [...i.updates].reverse() as u (u.created_at + u.status)}
						<li class="text-sm">
							<span class="font-medium">{INCIDENT_STATUS_LABEL[u.status] ?? u.status}</span>
							<span class="text-muted-foreground text-xs"> · {formatDateTime(u.created_at)}</span>
							<p class="mt-0.5 whitespace-pre-line">{u.message}</p>
						</li>
					{/each}
				</ol>
				<footer class="flex flex-wrap items-end gap-2 border-t px-4 py-3">
					{#if !i.resolved_at}
						<form
							class="flex min-w-0 flex-1 flex-wrap items-end gap-2"
							onsubmit={(e) => postUpdate(e, i)}
						>
							<Select
								size="sm"
								aria-label="New status"
								class="w-36"
								bind:value={
									() => updateStatus[i.id] ?? i.status, (v) => (updateStatus[i.id] = v ?? i.status)
								}
							>
								{#each Object.entries(INCIDENT_STATUS_LABEL) as [k, v] (k)}<option value={k}>
										{v}
									</option>{/each}
							</Select>
							<Input
								class="h-7 min-w-48 flex-1 text-xs"
								required
								aria-label="Update"
								placeholder="What changed"
								bind:value={() => updateText[i.id] ?? '', (v) => (updateText[i.id] = v)}
							/>
							<Button type="submit" size="sm" variant="secondary">Post update</Button>
						</form>
					{/if}
					<Button
						size="sm"
						variant="ghost"
						class="ml-auto"
						onclick={() => ((deleting = i), (deleteOpen = true))}
					>
						Delete
					</Button>
				</footer>
			</article>
		{:else}
			<p class="text-muted-foreground text-sm">No incident in the last 90 days.</p>
		{/each}
	</div>
{/if}

<ConfirmDialog
	bind:open={maintenanceOpen}
	title={maintenanceTarget ? 'Start maintenance?' : 'End maintenance?'}
	description={maintenanceTarget
		? 'Everyone but operators stops being able to save changes, and sees the banner, within a few seconds.'
		: 'Everyone can make changes again and the banner goes away.'}
	confirmLabel={maintenanceTarget ? 'Start maintenance' : 'End maintenance'}
	destructive={maintenanceTarget}
	onConfirm={setMaintenance}
/>

<ConfirmDialog
	bind:open={deleteOpen}
	title="Delete this incident?"
	description="It disappears from the public page and its history. Resolve it instead to keep a record."
	confirmLabel="Delete"
	destructive
	onConfirm={remove}
/>
