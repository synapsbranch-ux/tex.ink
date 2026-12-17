<script lang="ts">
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
		Spinner
	} from '@texink/ui';

	import { formatBytes, formatDate, formatRelative } from '#lib/format.ts';
	import { message, session } from '#lib/session.svelte.ts';

	type Request = Schema<'PrivacyRequest'>;

	let data = $state<Schema<'MyPrivacy'> | null>(null);
	let error = $state<string | null>(null);
	let busy = $state(false);

	const exports = $derived(data?.requests.filter((r) => r.kind === 'export') ?? []);
	const building = $derived(exports.some((r) => r.status === 'open' || r.status === 'processing'));

	async function load() {
		const { data: d } = await session.api.GET('/api/v1/me/privacy');
		data = d ?? null;
	}

	$effect(() => {
		load().catch((e) => (error = message(e)));
	});

	// While an archive is being built, look again every few seconds.
	$effect(() => {
		if (!building) return;
		const timer = setInterval(() => load().catch(() => {}), 5_000);
		return () => clearInterval(timer);
	});

	async function request() {
		busy = true;
		error = null;
		try {
			await session.api.POST('/api/v1/me/privacy/export');
			await load();
		} catch (e) {
			error = message(e);
		} finally {
			busy = false;
		}
	}

	async function download(r: Request) {
		error = null;
		try {
			const res = await session.authedFetch(`/api/v1/me/privacy/${r.id}/download`);
			if (!res.ok) throw new Error('This download has expired. Ask for a new copy.');
			const url = URL.createObjectURL(await res.blob());
			const link = document.createElement('a');
			link.href = url;
			link.download = `texink-data-${(r.completed_at ?? r.created_at).slice(0, 10)}.zip`;
			link.click();
			setTimeout(() => URL.revokeObjectURL(url), 10_000);
		} catch (e) {
			error = message(e);
		}
	}

	const available = (r: Request) =>
		r.status === 'done' && r.expires_at != null && new Date(r.expires_at).getTime() > Date.now();
	const LABEL: Record<string, string> = {
		open: 'Waiting',
		processing: 'Being prepared',
		done: 'Ready',
		failed: 'Failed',
		canceled: 'Canceled'
	};
</script>

<svelte:head><title>Your data · TexInk</title></svelte:head>

<div class="grid gap-6">
	<Card>
		<CardHeader>
			<CardTitle><h2>Get a copy of your data</h2></CardTitle>
			<CardDescription>
				One zip file with your account details, preferences, comments, chat messages, assistant
				conversations, support conversations and billing records, plus the files of every project
				you own. We email you when it is ready; the link works for {data?.export_days ?? 7} days.
			</CardDescription>
		</CardHeader>
		<CardContent class="grid gap-4">
			{#if error}<Alert variant="destructive">
					<AlertDescription>{error}</AlertDescription>
				</Alert>{/if}
			<div>
				<Button onclick={request} disabled={busy || building}>
					{#if building}<Spinner class="size-4" /> Preparing your copy…{:else}Ask for a copy{/if}
				</Button>
			</div>
			{#if exports.length > 0}
				<ul class="divide-y rounded-md border">
					{#each exports as r (r.id)}
						<li class="flex flex-wrap items-center justify-between gap-3 px-3 py-2.5 text-sm">
							<div class="min-w-0">
								<div>Asked {formatRelative(r.created_at)}</div>
								<div class="text-muted-foreground text-xs">
									{#if available(r)}
										{formatBytes(r.size_bytes ?? 0)} · available until {formatDate(r.expires_at!)}
									{:else if r.status === 'done'}
										Expired
									{:else if r.status === 'failed'}
										Something went wrong. Write to support and we will send it.
									{:else}
										Usually ready within a few minutes
									{/if}
								</div>
							</div>
							{#if available(r)}
								<Button size="sm" variant="secondary" onclick={() => download(r)}>Download</Button>
							{:else}
								<Badge variant={r.status === 'failed' ? 'destructive' : 'outline'}>
									{r.status === 'done' ? 'Expired' : (LABEL[r.status] ?? r.status)}
								</Badge>
							{/if}
						</li>
					{/each}
				</ul>
			{/if}
		</CardContent>
	</Card>

	<Card>
		<CardHeader>
			<CardTitle><h2>Erase your account</h2></CardTitle>
			<CardDescription>
				You can delete your account yourself at any time from
				<a href="/account/delete" class="underline">Delete account</a>. It takes effect at once. For
				any other request about your personal data, write to us from
				<a href="/account/support" class="underline">Support</a>.
			</CardDescription>
		</CardHeader>
	</Card>
</div>
