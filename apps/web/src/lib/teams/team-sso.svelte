<script lang="ts">
	import CheckIcon from '@lucide/svelte/icons/check';
	import CopyIcon from '@lucide/svelte/icons/copy';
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
		Label
	} from '@texink/ui';

	import { formatDate } from '#lib/format.ts';
	import { message, session } from '#lib/session.svelte.ts';

	// The team's own identity provider (OIDC or SAML). People on the team's
	// verified domains then sign in with their institutional account.

	let { teamId, enabled }: { teamId: string; enabled: boolean } = $props();

	let info = $state<Schema<'SsoInfo'> | null>(null);
	let kind = $state<'oidc' | 'saml'>('oidc');
	let name = $state('');
	let issuer = $state('');
	let clientId = $state('');
	let clientSecret = $state('');
	let metadataUrl = $state('');
	let editing = $state(false);
	let busy = $state(false);
	let error = $state<string | null>(null);
	let copied = $state(false);

	async function load() {
		const { data } = await session.api.GET('/api/v1/teams/{id}/sso', {
			params: { path: { id: teamId } }
		});
		info = data ?? null;
	}

	$effect(() => {
		void teamId;
		load().catch(() => (info = null));
	});

	async function save(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		error = null;
		try {
			const { data } = await session.api.PUT('/api/v1/teams/{id}/sso', {
				params: { path: { id: teamId } },
				body:
					kind === 'oidc'
						? { kind, name, issuer, client_id: clientId, client_secret: clientSecret }
						: { kind, name, metadata_url: metadataUrl }
			});
			info = data ?? info;
			editing = false;
			clientSecret = '';
		} catch (e) {
			error = message(e);
		} finally {
			busy = false;
		}
	}

	async function remove() {
		busy = true;
		error = null;
		try {
			await session.api.DELETE('/api/v1/teams/{id}/sso', { params: { path: { id: teamId } } });
			await load();
		} catch (e) {
			error = message(e);
		} finally {
			busy = false;
		}
	}

	async function copyRedirect() {
		if (!info?.redirect_uri) return;
		await navigator.clipboard.writeText(info.redirect_uri);
		copied = true;
		setTimeout(() => (copied = false), 1500);
	}
</script>

<Card data-testid="team-sso">
	<CardHeader>
		<CardTitle class="flex items-center gap-2">
			Company sign-in
			{#if info?.kind}<Badge variant="secondary"><CheckIcon />Connected</Badge>{/if}
		</CardTitle>
		<CardDescription>
			Connect your university’s or company’s login (SAML or OpenID Connect). People on your verified
			domains then sign in with their institutional account.
		</CardDescription>
	</CardHeader>
	<CardContent class="grid gap-4">
		{#if error}
			<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
		{/if}
		{#if info && !info.available}
			<p class="text-muted-foreground text-sm">
				Company sign-in is not set up on this TexInk installation.
			</p>
		{:else if info?.kind && !editing}
			<dl class="grid gap-1.5 text-sm">
				<div class="flex gap-2">
					<dt class="text-muted-foreground w-28 shrink-0">Button</dt>
					<dd>{info.name}</dd>
				</div>
				<div class="flex gap-2">
					<dt class="text-muted-foreground w-28 shrink-0">Protocol</dt>
					<dd>{info.kind === 'saml' ? 'SAML 2.0' : 'OpenID Connect'}</dd>
				</div>
				<div class="flex min-w-0 gap-2">
					<dt class="text-muted-foreground w-28 shrink-0">
						{info.kind === 'saml' ? 'Metadata' : 'Issuer'}
					</dt>
					<dd class="min-w-0 truncate">{info.metadata_url ?? info.issuer}</dd>
				</div>
				{#if info.connected_at}
					<div class="flex gap-2">
						<dt class="text-muted-foreground w-28 shrink-0">Connected</dt>
						<dd>{formatDate(info.connected_at)}</dd>
					</div>
				{/if}
			</dl>
			<div class="flex flex-wrap gap-2">
				<Button variant="outline" onclick={() => (editing = true)} disabled={busy}>Replace</Button>
				<Button variant="ghost" onclick={remove} disabled={busy}>Disconnect</Button>
			</div>
		{:else if info}
			<form class="grid gap-4" onsubmit={save}>
				<div
					class="bg-muted inline-flex w-fit rounded-md p-0.5"
					role="radiogroup"
					aria-label="Protocol"
				>
					{#each [{ v: 'oidc', l: 'OpenID Connect' }, { v: 'saml', l: 'SAML 2.0' }] as const as o (o.v)}
						<button
							type="button"
							role="radio"
							aria-checked={kind === o.v}
							class={cn(
								'rounded px-2.5 py-1 text-xs font-medium',
								kind === o.v
									? 'bg-background shadow-sm'
									: 'text-muted-foreground hover:text-foreground'
							)}
							onclick={() => (kind = o.v)}
						>
							{o.l}
						</button>
					{/each}
				</div>
				<div class="grid gap-1.5">
					<Label for="sso-name">Button name</Label>
					<Input id="sso-name" bind:value={name} placeholder="University of Lyon" required />
				</div>
				{#if kind === 'oidc'}
					<div class="grid gap-1.5">
						<Label for="sso-issuer">Issuer</Label>
						<Input
							id="sso-issuer"
							bind:value={issuer}
							placeholder="https://login.univ-lyon.fr"
							required
						/>
					</div>
					<div class="grid gap-3 sm:grid-cols-2">
						<div class="grid gap-1.5">
							<Label for="sso-client">Client ID</Label>
							<Input id="sso-client" bind:value={clientId} required />
						</div>
						<div class="grid gap-1.5">
							<Label for="sso-secret">Client secret</Label>
							<Input
								id="sso-secret"
								type="password"
								autocomplete="off"
								bind:value={clientSecret}
								required
							/>
						</div>
					</div>
				{:else}
					<div class="grid gap-1.5">
						<Label for="sso-metadata">Metadata URL</Label>
						<Input
							id="sso-metadata"
							bind:value={metadataUrl}
							placeholder="https://idp.univ-lyon.fr/metadata.xml"
							required
						/>
					</div>
				{/if}
				{#if info.redirect_uri}
					<div class="grid gap-1.5">
						<span class="text-sm font-medium">Redirect address to register with your provider</span>
						<div class="bg-muted/50 flex items-center gap-2 rounded-md px-3 py-2 font-mono text-xs">
							<span class="min-w-0 flex-1 truncate">{info.redirect_uri}</span>
							<Button
								type="button"
								variant="ghost"
								size="icon"
								class="size-7"
								aria-label="Copy the redirect address"
								onclick={copyRedirect}
							>
								{#if copied}<CheckIcon />{:else}<CopyIcon />{/if}
							</Button>
						</div>
					</div>
				{/if}
				<p class="text-muted-foreground text-xs">
					The client secret goes straight to the sign-in service; TexInk does not keep it.
				</p>
				<div class="flex flex-wrap gap-2">
					<Button type="submit" disabled={busy || !enabled}>Connect</Button>
					{#if editing}
						<Button type="button" variant="ghost" onclick={() => (editing = false)}>Cancel</Button>
					{/if}
				</div>
				{#if !enabled}
					<p class="text-muted-foreground -mt-2 text-xs">Company sign-in needs the Team plan.</p>
				{/if}
			</form>
		{/if}
	</CardContent>
</Card>
