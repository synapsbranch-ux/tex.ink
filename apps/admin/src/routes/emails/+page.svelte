<script lang="ts">
	import type { Schema } from '@texink/api-client';
	import {
		Alert,
		AlertDescription,
		Badge,
		Button,
		Card,
		CardContent,
		Dialog,
		DialogContent,
		DialogDescription,
		DialogFooter,
		DialogHeader,
		DialogTitle,
		Input,
		Label,
		Switch,
		Textarea
	} from '@texink/ui';

	import { LIFECYCLE } from '#lib/crm.ts';
	import { formatNumber, formatRelative } from '#lib/format.ts';
	import PageHeader from '#lib/page-header.svelte';
	import { message, session } from '#lib/session.svelte.ts';

	let list = $state<Schema<'LifecycleList'> | null>(null);
	let error = $state<string | null>(null);
	let notice = $state<string | null>(null);
	let editing = $state<Schema<'LifecycleTemplate'> | null>(null);
	let editOpen = $state(false);
	let subject = $state('');
	let body = $state('');
	let button = $state('');
	let path = $state('');
	let busy = $state(false);
	let dialogError = $state<string | null>(null);

	async function load() {
		const { data } = await session.api.GET('/api/v1/admin/lifecycle');
		list = data ?? null;
	}

	$effect(() => {
		load().catch((e) => (error = message(e)));
	});

	async function toggle(t: Schema<'LifecycleTemplate'>, enabled: boolean) {
		error = null;
		try {
			await session.api.PATCH('/api/v1/admin/lifecycle/{kind}', {
				params: { path: { kind: t.kind } },
				body: { enabled }
			});
			await load();
		} catch (e) {
			error = message(e);
			await load();
		}
	}

	function edit(t: Schema<'LifecycleTemplate'>) {
		editing = t;
		subject = t.subject;
		body = t.body;
		button = t.button;
		path = t.path;
		dialogError = null;
		editOpen = true;
	}

	async function save(event: SubmitEvent) {
		event.preventDefault();
		if (!editing) return;
		busy = true;
		dialogError = null;
		try {
			await session.api.PATCH('/api/v1/admin/lifecycle/{kind}', {
				params: { path: { kind: editing.kind } },
				body: { subject, body, button, path }
			});
			await load();
			editOpen = false;
			notice = `“${LIFECYCLE[editing.kind]?.title ?? editing.kind}” saved.`;
		} catch (e) {
			dialogError = message(e);
		} finally {
			busy = false;
		}
	}

	async function test(t: Schema<'LifecycleTemplate'>) {
		error = null;
		notice = null;
		try {
			await session.api.POST('/api/v1/admin/lifecycle/{kind}/test', {
				params: { path: { kind: t.kind } }
			});
			notice = `A test of “${LIFECYCLE[t.kind]?.title ?? t.kind}” went to ${session.me?.email ?? 'you'}.`;
		} catch (e) {
			error = message(e);
		}
	}
</script>

<PageHeader
	title="Automatic emails"
	description="Sent on their own at key moments. Each person gets each one at most once."
/>

{#if list && !list.running}
	<Alert class="mb-3">
		<AlertDescription>
			Automatic emails are switched off for this installation (TEXINK_CRM__LIFECYCLE_EMAILS). You
			can still edit them and send yourself tests.
		</AlertDescription>
	</Alert>
{/if}
{#if error}<Alert variant="destructive" class="mb-3">
		<AlertDescription>{error}</AlertDescription>
	</Alert>{/if}
{#if notice}<Alert class="mb-3"><AlertDescription>{notice}</AlertDescription></Alert>{/if}

<div class="grid gap-3">
	{#each list?.templates ?? [] as t (t.kind)}
		{@const info = LIFECYCLE[t.kind]}
		<Card>
			<CardContent class="flex flex-wrap items-start gap-4 py-4">
				<Switch
					checked={t.enabled}
					onCheckedChange={(v) => toggle(t, v)}
					aria-label="Send “{info?.title ?? t.kind}”"
					class="mt-0.5"
				/>
				<div class="min-w-0 flex-1">
					<div class="flex flex-wrap items-center gap-2">
						<h2 class="font-medium">{info?.title ?? t.kind}</h2>
						{#if info?.marketing}<Badge variant="outline">Needs news consent</Badge>{/if}
						{#if !t.enabled}<Badge variant="secondary">Off</Badge>{/if}
					</div>
					<p class="text-muted-foreground text-sm">{info?.when}</p>
					<p class="mt-2 truncate text-sm">
						<span class="text-muted-foreground">Subject:</span>
						{t.subject}
					</p>
				</div>
				<div class="flex shrink-0 flex-col items-end gap-2">
					<span class="text-muted-foreground text-xs tabular-nums">
						{formatNumber(t.sent_30d)} sent in 30 days · edited {formatRelative(t.updated_at)}
					</span>
					<div class="flex gap-2">
						<Button variant="outline" size="sm" onclick={() => test(t)}>Send me a test</Button>
						<Button variant="outline" size="sm" onclick={() => edit(t)}>Edit</Button>
					</div>
				</div>
			</CardContent>
		</Card>
	{:else}
		<p class="text-muted-foreground py-8 text-center text-sm">
			{list ? 'Nothing here.' : 'Loading…'}
		</p>
	{/each}
</div>

<Dialog bind:open={editOpen}>
	<DialogContent class="sm:max-w-xl">
		<form onsubmit={save} class="grid gap-4">
			<DialogHeader>
				<DialogTitle>{editing ? (LIFECYCLE[editing.kind]?.title ?? editing.kind) : ''}</DialogTitle>
				<DialogDescription>
					Write <code>{'{name}'}</code> for the person’s first name.
				</DialogDescription>
			</DialogHeader>
			<div class="grid gap-1.5">
				<Label for="l-subject">Subject</Label>
				<Input id="l-subject" required maxlength={200} bind:value={subject} />
			</div>
			<div class="grid gap-1.5">
				<Label for="l-body">Message</Label>
				<Textarea id="l-body" required rows={8} maxlength={20000} bind:value={body} />
			</div>
			<div class="grid gap-3 sm:grid-cols-2">
				<div class="grid gap-1.5">
					<Label for="l-button">Button</Label>
					<Input id="l-button" maxlength={60} bind:value={button} />
				</div>
				<div class="grid gap-1.5">
					<Label for="l-path">Button opens</Label>
					<Input id="l-path" bind:value={path} />
				</div>
			</div>
			{#if dialogError}<Alert variant="destructive">
					<AlertDescription>{dialogError}</AlertDescription>
				</Alert>{/if}
			<DialogFooter>
				<Button type="button" variant="outline" onclick={() => (editOpen = false)}>Cancel</Button>
				<Button type="submit" disabled={busy}>Save</Button>
			</DialogFooter>
		</form>
	</DialogContent>
</Dialog>
