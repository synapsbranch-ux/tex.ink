<script lang="ts">
	import CircleAlertIcon from '@lucide/svelte/icons/circle-alert';
	import CircleCheckIcon from '@lucide/svelte/icons/circle-check';
	import WrenchIcon from '@lucide/svelte/icons/wrench';
	import { createApiClient, type Schema } from '@texink/api-client';
	import { Alert, AlertDescription, Skeleton } from '@texink/ui';

	import UptimeBars from '#lib/status/uptime-bars.svelte';

	// Public: works signed out, and refreshes itself every minute.

	const api = createApiClient();
	let page = $state<Schema<'StatusPage'> | null>(null);
	let failed = $state(false);

	async function load() {
		try {
			const { data } = await api.GET('/api/v1/status');
			page = data ?? null;
			failed = false;
		} catch {
			failed = true;
		}
	}

	$effect(() => {
		void load();
		const timer = setInterval(load, 60_000);
		return () => clearInterval(timer);
	});

	const STATUS: Record<string, string> = {
		operational: 'Operational',
		degraded: 'Degraded performance',
		outage: 'Outage',
		maintenance: 'Under maintenance'
	};
	const HEADLINE: Record<string, string> = {
		operational: 'All systems operational',
		degraded: 'Some systems are degraded',
		outage: 'Some systems are down',
		maintenance: 'Maintenance in progress'
	};
	const UPDATE: Record<string, string> = {
		investigating: 'Investigating',
		identified: 'Identified',
		monitoring: 'Monitoring',
		resolved: 'Resolved'
	};
	const IMPACT: Record<string, string> = {
		minor: 'Partial disruption',
		major: 'Major outage',
		maintenance: 'Planned maintenance'
	};

	const when = (iso: string) =>
		new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' }).format(
			new Date(iso)
		);
	const tone = $derived(
		page?.status === 'operational'
			? 'border-success/40 bg-success/10'
			: page?.status === 'maintenance'
				? 'border-primary/40 bg-primary/10'
				: page?.status === 'outage'
					? 'border-destructive/40 bg-destructive/10'
					: 'border-warning/50 bg-warning/10'
	);
</script>

<svelte:head><title>Status · TexInk</title></svelte:head>

{#snippet incident(i: Schema<'Incident'>)}
	<article class="bg-card rounded-lg border p-4">
		<h3 class="font-medium">{i.title}</h3>
		<p class="text-muted-foreground text-xs">
			{IMPACT[i.impact] ?? i.impact} · started {when(i.created_at)}{i.resolved_at
				? ` · resolved ${when(i.resolved_at)}`
				: ''}
		</p>
		<ol class="mt-3 grid gap-2.5 border-l pl-4">
			{#each [...i.updates].reverse() as u (u.created_at + u.status)}
				<li class="text-sm">
					<span class="font-medium">{UPDATE[u.status] ?? u.status}</span>
					<span class="text-muted-foreground text-xs"> · {when(u.created_at)}</span>
					<p class="mt-0.5 whitespace-pre-line">{u.message}</p>
				</li>
			{/each}
		</ol>
	</article>
{/snippet}

<div class="mx-auto flex min-h-dvh max-w-3xl flex-col gap-8 px-4 py-10">
	<header class="flex items-center justify-between gap-3">
		<a href="/" class="flex items-center gap-2 font-semibold">
			<img src="/favicon.svg" alt="" class="size-6" />
			TexInk status
		</a>
		{#if page}<span class="text-muted-foreground text-xs">
				Updated {when(page.updated_at)}
			</span>{/if}
	</header>

	{#if failed && !page}
		<Alert variant="destructive">
			<AlertDescription>
				The status could not be loaded. If this lasts, TexInk itself may be unreachable.
			</AlertDescription>
		</Alert>
	{:else if !page}
		<Skeleton class="h-16" />
		<Skeleton class="h-64" />
	{:else}
		<section class="flex items-center gap-3 rounded-lg border px-4 py-4 {tone}" aria-live="polite">
			{#if page.status === 'operational'}
				<CircleCheckIcon class="text-success size-6 shrink-0" />
			{:else if page.status === 'maintenance'}
				<WrenchIcon class="text-primary size-6 shrink-0" />
			{:else}
				<CircleAlertIcon
					class="{page.status === 'outage' ? 'text-destructive' : 'text-warning'} size-6 shrink-0"
				/>
			{/if}
			<h1 class="text-lg font-semibold">{HEADLINE[page.status] ?? page.status}</h1>
		</section>

		{#if page.active.length > 0}
			<section class="grid gap-3" aria-labelledby="active-title">
				<h2 id="active-title" class="text-base font-semibold">Current incidents</h2>
				{#each page.active as i (i.id)}{@render incident(i)}{/each}
			</section>
		{/if}

		<section class="bg-card grid gap-6 rounded-lg border p-5" aria-labelledby="components-title">
			<h2 id="components-title" class="sr-only">Components</h2>
			{#each page.components as c (c.key)}
				<UptimeBars
					name={c.name}
					status={c.status}
					statusLabel={STATUS[c.status] ?? c.status}
					uptime={c.uptime}
					days={c.days}
				/>
			{/each}
		</section>

		<section class="grid gap-3" aria-labelledby="past-title">
			<h2 id="past-title" class="text-base font-semibold">Past incidents, last 14 days</h2>
			{#each page.recent as i (i.id)}
				{@render incident(i)}
			{:else}
				<p class="text-muted-foreground text-sm">No incident in the last 14 days.</p>
			{/each}
		</section>
	{/if}
</div>
