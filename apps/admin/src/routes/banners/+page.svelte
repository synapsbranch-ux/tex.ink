<script lang="ts">
	import CircleAlertIcon from '@lucide/svelte/icons/circle-alert';
	import InfoIcon from '@lucide/svelte/icons/info';
	import TriangleAlertIcon from '@lucide/svelte/icons/triangle-alert';
	import type { Schema } from '@texink/api-client';
	import {
		Alert,
		AlertDescription,
		Badge,
		Button,
		Card,
		CardContent,
		CardDescription,
		CardHeader,
		CardTitle,
		cn,
		Input,
		Label,
		Textarea
	} from '@texink/ui';

	import { formatDateTime } from '#lib/format.ts';
	import PageHeader from '#lib/page-header.svelte';
	import { message, session } from '#lib/session.svelte.ts';
	import ConfirmDialog from '#lib/ui/confirm-dialog.svelte';
	import Select from '#lib/ui/select.svelte';

	let banners = $state<Schema<'BannerRow'>[]>([]);
	let text = $state('');
	let level = $state<'info' | 'warning' | 'critical'>('info');
	let link = $state('');
	let starts = $state('');
	let ends = $state('');
	let busy = $state(false);
	let error = $state<string | null>(null);
	let notice = $state<string | null>(null);
	let ending = $state<Schema<'BannerRow'> | null>(null);
	let confirmOpen = $state(false);

	async function load() {
		const { data } = await session.api.GET('/api/v1/admin/banners');
		banners = data ?? [];
	}

	$effect(() => {
		load().catch((e) => (error = message(e)));
	});

	/** `datetime-local` value (the operator's time zone) to RFC 3339. */
	const iso = (local: string) => (local ? new Date(local).toISOString() : null);

	async function publish(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		error = null;
		notice = null;
		try {
			const { data } = await session.api.POST('/api/v1/admin/banners', {
				body: {
					message: text,
					level,
					link_url: link.trim() || null,
					starts_at: iso(starts),
					ends_at: iso(ends)
				}
			});
			notice =
				data?.status === 'scheduled'
					? `Scheduled for ${formatDateTime(data.starts_at)}.`
					: 'Published. It is showing in every open session now.';
			text = '';
			link = '';
			starts = '';
			ends = '';
			await load();
		} catch (e) {
			error = message(e);
		} finally {
			busy = false;
		}
	}

	const LEVEL = {
		info: { icon: InfoIcon, cls: 'border-primary/30 bg-primary/5' },
		warning: { icon: TriangleAlertIcon, cls: 'border-warning/50 bg-warning/10' },
		critical: { icon: CircleAlertIcon, cls: 'border-destructive/40 bg-destructive/10' }
	} as const;
	const preview = $derived(LEVEL[level]);
</script>

<PageHeader
	title="Banners"
	description="A message at the top of every page of the app, for maintenance windows and incidents."
/>

<div class="grid gap-4 lg:grid-cols-5">
	<Card class="lg:col-span-2">
		<CardHeader>
			<CardTitle class="text-base">New banner</CardTitle>
			<CardDescription>Starts now unless you pick a start time.</CardDescription>
		</CardHeader>
		<CardContent>
			<form onsubmit={publish} class="grid gap-3">
				<div class="grid gap-1.5">
					<Label for="banner-message">Message</Label>
					<Textarea
						id="banner-message"
						required
						maxlength={500}
						rows={3}
						placeholder="Scheduled maintenance tonight from 22:00 to 22:30 UTC. Compiles may be slower."
						bind:value={text}
					/>
				</div>
				<div class="grid gap-3 sm:grid-cols-2">
					<div class="grid gap-1.5">
						<Label for="banner-level">Level</Label>
						<Select id="banner-level" bind:value={level}>
							<option value="info">Information</option>
							<option value="warning">Warning</option>
							<option value="critical">Critical</option>
						</Select>
					</div>
					<div class="grid gap-1.5">
						<Label for="banner-link">Link (optional)</Label>
						<Input id="banner-link" placeholder="https://status.tex.ink" bind:value={link} />
					</div>
					<div class="grid gap-1.5">
						<Label for="banner-starts">Starts</Label>
						<Input id="banner-starts" type="datetime-local" bind:value={starts} />
					</div>
					<div class="grid gap-1.5">
						<Label for="banner-ends">Ends</Label>
						<Input id="banner-ends" type="datetime-local" bind:value={ends} />
					</div>
				</div>
				{#if text.trim()}
					<div
						class={cn('flex items-start gap-2 rounded-md border px-3 py-2 text-sm', preview.cls)}
						aria-label="Preview"
					>
						<preview.icon class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
						<span>
							{text}{#if link.trim()}<span class="ml-1 underline">Details</span>{/if}
						</span>
					</div>
				{/if}
				{#if error}<Alert variant="destructive">
						<AlertDescription>{error}</AlertDescription>
					</Alert>{/if}
				{#if notice}<Alert><AlertDescription>{notice}</AlertDescription></Alert>{/if}
				<Button type="submit" disabled={busy || !text.trim()}>
					{starts && new Date(starts) > new Date() ? 'Schedule banner' : 'Publish now'}
				</Button>
			</form>
		</CardContent>
	</Card>

	<div class="lg:col-span-3">
		<h2 class="mb-2 text-base font-semibold">Recent banners</h2>
		<ul class="space-y-2">
			{#each banners as b (b.id)}
				{@const L = LEVEL[b.level as keyof typeof LEVEL] ?? LEVEL.info}
				<li class="bg-card flex items-start gap-3 rounded-lg border p-3">
					<L.icon class="text-muted-foreground mt-0.5 size-4 shrink-0" aria-hidden="true" />
					<div class="min-w-0 flex-1">
						<p class="text-sm">{b.message}</p>
						<p class="text-muted-foreground mt-1 text-xs">
							{b.level} · {formatDateTime(b.starts_at)}{b.ends_at
								? ` to ${formatDateTime(b.ends_at)}`
								: ''}
							· {b.created_by}
						</p>
					</div>
					<div class="flex shrink-0 flex-col items-end gap-1.5">
						<Badge
							variant={b.status === 'live'
								? 'success'
								: b.status === 'scheduled'
									? 'secondary'
									: 'outline'}
							class="capitalize"
						>
							{b.status}
						</Badge>
						{#if b.status !== 'ended'}
							<Button
								variant="ghost"
								size="sm"
								class="h-7"
								onclick={() => {
									ending = b;
									confirmOpen = true;
								}}
							>
								{b.status === 'scheduled' ? 'Cancel' : 'End now'}
							</Button>
						{/if}
					</div>
				</li>
			{:else}
				<li class="text-muted-foreground text-sm">No banners yet.</li>
			{/each}
		</ul>
	</div>
</div>

<ConfirmDialog
	bind:open={confirmOpen}
	title={ending?.status === 'scheduled' ? 'Cancel this banner?' : 'End this banner?'}
	description="It disappears from every open session at once."
	confirmLabel={ending?.status === 'scheduled' ? 'Cancel banner' : 'End banner'}
	destructive
	onConfirm={async () => {
		if (!ending) return;
		await session.api.DELETE('/api/v1/admin/banners/{id}', { params: { path: { id: ending.id } } });
		await load();
	}}
/>
