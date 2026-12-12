<script lang="ts">
	import type { Schema } from '@texink/api-client';
	import {
		Alert,
		AlertDescription,
		Button,
		Card,
		CardContent,
		CardDescription,
		CardHeader,
		CardTitle,
		Input,
		Label,
		setMode,
		Skeleton,
		Switch
	} from '@texink/ui';

	import { message, session } from '#lib/session.svelte.ts';
	import Select from '#lib/ui/select.svelte';

	type Preferences = Schema<'Preferences'>;

	const FONTS = [
		['monospace', 'System monospace'],
		['jetbrains-mono', 'JetBrains Mono'],
		['fira-code', 'Fira Code'],
		['source-code-pro', 'Source Code Pro'],
		['ibm-plex-mono', 'IBM Plex Mono']
	] as const;
	const THEMES = [
		['default', 'TexInk'],
		['solarized', 'Solarized'],
		['one', 'One'],
		['github', 'GitHub'],
		['dracula', 'Dracula']
	] as const;

	let prefs = $state<Preferences | null>(null);
	let status = $state<{ ok: boolean; text: string } | null>(null);
	let saving = $state(false);

	$effect(() => {
		session.api
			.GET('/api/v1/me/preferences')
			.then(({ data }) => (prefs = data ?? null))
			.catch((error) => (status = { ok: false, text: message(error) }));
	});

	async function save(event: SubmitEvent) {
		event.preventDefault();
		if (!prefs) return;
		saving = true;
		status = null;
		try {
			const { data } = await session.api.PUT('/api/v1/me/preferences', { body: prefs });
			if (data) prefs = data;
			setMode(prefs.appearance as 'system' | 'light' | 'dark');
			status = { ok: true, text: 'Preferences saved.' };
		} catch (error) {
			status = { ok: false, text: message(error) };
		} finally {
			saving = false;
		}
	}
</script>

<svelte:head><title>Preferences · TexInk</title></svelte:head>

<Card>
	<CardHeader>
		<CardTitle>Preferences</CardTitle>
		<CardDescription>How the editor looks and behaves on every device you use.</CardDescription>
	</CardHeader>
	<CardContent>
		{#if !prefs}
			{#if status}
				<Alert variant="destructive"><AlertDescription>{status.text}</AlertDescription></Alert>
			{:else}
				<Skeleton class="h-64 w-full" />
			{/if}
		{:else}
			<form class="grid gap-5" onsubmit={save}>
				<div class="grid gap-4 sm:grid-cols-2">
					<div class="grid gap-2">
						<Label for="appearance">Appearance</Label>
						<Select id="appearance" bind:value={prefs.appearance}>
							<option value="system">Match the system</option>
							<option value="light">Light</option>
							<option value="dark">Dark</option>
						</Select>
					</div>
					<div class="grid gap-2">
						<Label for="syntax-theme">Syntax theme</Label>
						<Select id="syntax-theme" bind:value={prefs.syntax_theme}>
							{#each THEMES as [value, label] (value)}<option {value}>{label}</option>{/each}
						</Select>
					</div>
					<div class="grid gap-2">
						<Label for="font-family">Font</Label>
						<Select id="font-family" bind:value={prefs.font_family}>
							{#each FONTS as [value, label] (value)}<option {value}>{label}</option>{/each}
						</Select>
					</div>
					<div class="grid grid-cols-2 gap-4">
						<div class="grid gap-2">
							<Label for="font-size">Font size</Label>
							<Input id="font-size" type="number" min={10} max={28} bind:value={prefs.font_size} />
						</div>
						<div class="grid gap-2">
							<Label for="line-height">Line height</Label>
							<Input
								id="line-height"
								type="number"
								min={1}
								max={2.5}
								step={0.1}
								bind:value={prefs.line_height}
							/>
						</div>
					</div>
					<div class="grid gap-2">
						<Label for="keymap">Keyboard shortcuts</Label>
						<Select id="keymap" bind:value={prefs.keymap}>
							<option value="default">Default</option>
							<option value="vim">Vim</option>
							<option value="emacs">Emacs</option>
						</Select>
					</div>
					<div class="grid gap-2">
						<Label for="default-mode">Open documents in</Label>
						<Select id="default-mode" bind:value={prefs.default_mode}>
							<option value="code">Code mode</option>
							<option value="visual">Visual mode</option>
						</Select>
					</div>
				</div>
				<div class="flex flex-col gap-3">
					<Label class="font-normal">
						<Switch bind:checked={prefs.line_wrapping} /> Wrap long lines
					</Label>
					<Label class="font-normal">
						<Switch bind:checked={prefs.spellcheck} /> Check spelling
					</Label>
					<Label class="font-normal">
						<Switch bind:checked={prefs.ai_enabled} /> AI features (assistant and quick actions)
					</Label>
				</div>
				{#if status}
					<Alert variant={status.ok ? 'default' : 'destructive'}>
						<AlertDescription>{status.text}</AlertDescription>
					</Alert>
				{/if}
				<div><Button type="submit" disabled={saving}>Save preferences</Button></div>
			</form>
		{/if}
	</CardContent>
</Card>
