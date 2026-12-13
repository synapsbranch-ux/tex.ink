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
		Input,
		Label,
		Switch
	} from '@texink/ui';
	import BoxesIcon from '@lucide/svelte/icons/boxes';
	import KeyRoundIcon from '@lucide/svelte/icons/key-round';

	import ModelPicker from '#lib/ai/model-picker.svelte';
	import { aiModels, SLOTS, type ModelSlot } from '#lib/ai/models.svelte.ts';

	import { message, session } from '#lib/session.svelte.ts';

	// Bring your own AI key: an OpenRouter key that pays for this member's AI
	// calls instead of the workspace's credits. The key is checked, stored
	// encrypted, and never shown again (only its last characters).

	let status = $state<Schema<'OwnKeyStatus'> | null>(null);
	let draft = $state('');
	let replacing = $state(false);
	let busy = $state(false);
	let error = $state<string | null>(null);
	let notice = $state<string | null>(null);

	const key = $derived(status?.key ?? null);
	const date = (iso?: string | null) =>
		iso ? new Date(iso).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' }) : '';
	const usd = (n?: number | null) => (n == null ? '' : `$${n.toFixed(2)}`);
	const details = $derived.by(() => {
		if (!key) return '';
		const parts = [
			key.last_error
				? `${key.last_error}.`
				: key.verified_at
					? `Checked ${date(key.verified_at)}.`
					: '',
			key.last_used_at ? `Last used ${date(key.last_used_at)}.` : '',
			key.usage_usd != null
				? `Spent on OpenRouter: ${usd(key.usage_usd)}${key.limit_usd != null ? ` of ${usd(key.limit_usd)}` : ''}.`
				: ''
		];
		return parts.filter(Boolean).join(' ');
	});

	async function load() {
		try {
			const { data } = await session.api.GET('/api/v1/me/ai-key');
			status = data ?? null;
		} catch (e) {
			error = message(e);
		}
	}

	$effect(() => {
		void load();
		void aiModels.load(true);
	});

	/** The slot whose "other model" box is open. */
	let other = $state<ModelSlot | null>(null);
	let otherId = $state('');

	async function saveOther(event: SubmitEvent) {
		event.preventDefault();
		if (!other || !otherId.trim()) return;
		if (await aiModels.choose(other, otherId.trim())) {
			other = null;
			otherId = '';
		}
	}

	async function act(run: () => Promise<Schema<'OwnKeyStatus'> | undefined>, done: string) {
		busy = true;
		error = null;
		notice = null;
		try {
			const next = await run();
			if (next) status = next;
			notice = done;
			// The key decides whether any OpenRouter model may be chosen.
			void aiModels.load(true);
		} catch (e) {
			error = message(e);
		} finally {
			busy = false;
		}
	}

	const save = (event: SubmitEvent) => {
		event.preventDefault();
		if (!draft.trim()) return;
		void act(async () => {
			const { data } = await session.api.PUT('/api/v1/me/ai-key', { body: { key: draft } });
			draft = '';
			replacing = false;
			return data;
		}, 'OpenRouter accepted the key. Your AI requests now use it.');
	};

	const test = () =>
		act(async () => (await session.api.POST('/api/v1/me/ai-key/test')).data, 'The key works.');

	const toggle = (enabled: boolean) =>
		act(
			async () => (await session.api.PATCH('/api/v1/me/ai-key', { body: { enabled } })).data,
			enabled ? 'Your AI requests use your key again.' : 'Your AI requests use credits again.'
		);

	const remove = () =>
		act(async () => {
			await session.api.DELETE('/api/v1/me/ai-key');
			await load();
			return status ?? undefined;
		}, 'The key is deleted.');
</script>

<svelte:head><title>AI · TexInk</title></svelte:head>

<div class="flex flex-col gap-4">
	{#if notice}
		<Alert role="status"><AlertDescription>{notice}</AlertDescription></Alert>
	{/if}
	{#if error}
		<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
	{/if}
	<Card>
		<CardHeader>
			<CardTitle class="flex items-center gap-2">
				<BoxesIcon class="size-5" /> Models
			</CardTitle>
			<CardDescription>
				Choose which AI model does each job. Every request is billed at the model's real price, so
				cheaper models make your credits last longer.
				{#if aiModels.settings?.custom_allowed}
					With your own key you can also use any other OpenRouter model.
				{:else}
					Add your own key below to use any other OpenRouter model.
				{/if}
			</CardDescription>
		</CardHeader>
		<CardContent class="flex flex-col divide-y" data-testid="ai-models">
			{#if aiModels.error}
				<Alert variant="destructive" class="mb-3">
					<AlertDescription>{aiModels.error}</AlertDescription>
				</Alert>
			{/if}
			{#each SLOTS as s (s.slot)}
				<div class="flex flex-col gap-2 py-3 first:pt-0 last:pb-0 sm:flex-row sm:items-center">
					<div class="min-w-0 flex-1">
						<p class="text-sm font-medium">{s.label}</p>
						<p class="text-muted-foreground text-xs">{s.hint}</p>
					</div>
					<ModelPicker
						slot={s.slot}
						kind={s.kind}
						label="{s.label} model"
						onother={aiModels.settings?.custom_allowed ? () => (other = s.slot) : undefined}
					/>
				</div>
				{#if other === s.slot}
					<form class="flex flex-col gap-2 pb-3 sm:flex-row" onsubmit={saveOther}>
						<Input
							aria-label="OpenRouter model id"
							placeholder="maker/model, like meta-llama/llama-4-maverick"
							spellcheck={false}
							autocomplete="off"
							bind:value={otherId}
							class="font-mono sm:flex-1"
						/>
						<div class="flex gap-2">
							<Button type="submit" disabled={!otherId.trim() || aiModels.saving}>Use it</Button>
							<Button variant="ghost" type="button" onclick={() => (other = null)}>Cancel</Button>
						</div>
					</form>
				{/if}
			{/each}
		</CardContent>
	</Card>

	<Card>
		<CardHeader>
			<CardTitle class="flex items-center gap-2">
				<KeyRoundIcon class="size-5" /> Your own AI key
			</CardTitle>
			<CardDescription>
				Use your own <a
					class="underline"
					href="https://openrouter.ai/keys"
					target="_blank"
					rel="noreferrer"
				>
					OpenRouter
				</a>
				key for the assistant, quick actions, figures and images. Your requests are then paid on your
				OpenRouter account and use no TexInk credits. The key is stored encrypted and only you use it,
				in every project.
			</CardDescription>
		</CardHeader>
		<CardContent class="flex flex-col gap-4" data-testid="ai-key">
			{#if !status}
				<p class="text-muted-foreground text-sm">Loading…</p>
			{:else if !status.supported}
				<p class="text-muted-foreground text-sm">This server cannot store AI keys.</p>
			{:else}
				{#if key}
					<div class="flex flex-col gap-3 rounded-lg border p-3 sm:flex-row sm:items-center">
						<div class="flex min-w-0 flex-1 flex-col gap-1">
							<div class="flex flex-wrap items-center gap-2 text-sm">
								<span class="font-medium">OpenRouter key</span>
								<code class="text-muted-foreground" data-testid="ai-key-hint">{key.hint}</code>
								{#if key.last_error}
									<Badge variant="destructive">Refused</Badge>
								{:else if key.enabled}
									<Badge>In use</Badge>
								{:else}
									<Badge variant="secondary">Off</Badge>
								{/if}
							</div>
							<p class="text-muted-foreground text-xs" data-testid="ai-key-details">{details}</p>
						</div>
						<Label class="flex items-center gap-2 text-sm font-normal">
							<Switch
								checked={key.enabled}
								disabled={busy}
								onCheckedChange={(v: boolean) => toggle(v)}
								aria-label="Use my key"
							/>
							Use my key
						</Label>
					</div>
					<div class="flex flex-wrap gap-2">
						<Button variant="outline" size="sm" disabled={busy} onclick={test}>Test the key</Button>
						<Button
							variant="outline"
							size="sm"
							disabled={busy}
							onclick={() => (replacing = !replacing)}
						>
							Replace
						</Button>
						<Button variant="ghost" size="sm" disabled={busy} onclick={remove}>Delete</Button>
					</div>
				{/if}
				{#if !key || replacing}
					<form class="flex flex-col gap-2" onsubmit={save}>
						<Label for="ai-key-input">{key ? 'New OpenRouter key' : 'OpenRouter key'}</Label>
						<div class="flex flex-col gap-2 sm:flex-row">
							<Input
								id="ai-key-input"
								type="password"
								autocomplete="off"
								spellcheck={false}
								placeholder="sk-or-v1-…"
								bind:value={draft}
								class="font-mono sm:flex-1"
							/>
							<Button type="submit" disabled={busy || !draft.trim()}>
								{busy ? 'Checking…' : 'Check and save'}
							</Button>
						</div>
						<p class="text-muted-foreground text-xs">
							Create one at openrouter.ai/keys. TexInk checks it with OpenRouter before saving it.
						</p>
					</form>
				{/if}
				{#if !status.server_ai && !key}
					<p class="text-muted-foreground text-sm">
						This server does not provide AI itself: add a key to use the AI features.
					</p>
				{/if}
			{/if}
		</CardContent>
	</Card>
</div>
