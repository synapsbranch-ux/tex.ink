<script lang="ts">
	import CheckIcon from '@lucide/svelte/icons/check';
	import CopyIcon from '@lucide/svelte/icons/copy';
	import type { Schema } from '@texink/api-client';
	import {
		Alert,
		AlertDescription,
		AlertTitle,
		Badge,
		Button,
		Card,
		CardContent,
		CardDescription,
		CardHeader,
		CardTitle,
		Input,
		Label
	} from '@texink/ui';

	import { formatDate, formatRelative } from '#lib/format.ts';
	import { message, session } from '#lib/session.svelte.ts';
	import ConfirmDialog from '#lib/ui/confirm-dialog.svelte';
	import Select from '#lib/ui/select.svelte';

	let tokens = $state<Schema<'TokenInfo'>[]>([]);
	let error = $state<string | null>(null);
	let name = $state('');
	let scope = $state<Schema<'Scope'>>('read');
	let expires = $state('90');
	let created = $state<string | null>(null);
	let busy = $state(false);
	let revokeTarget = $state<Schema<'TokenInfo'> | null>(null);
	let revokeOpen = $state(false);
	let copied = $state<string | null>(null);

	const mcpUrl = `${location.origin}/mcp`;
	const secret = $derived(created ?? '<your token>');
	const claudeCommand = $derived(
		`claude mcp add --transport http texink ${mcpUrl} --header "Authorization: Bearer ${secret}"`
	);
	const jsonConfig = $derived(
		JSON.stringify(
			{ mcpServers: { texink: { url: mcpUrl, headers: { Authorization: `Bearer ${secret}` } } } },
			null,
			2
		)
	);

	async function copy(label: string, text: string) {
		await navigator.clipboard.writeText(text);
		copied = label;
		setTimeout(() => {
			if (copied === label) copied = null;
		}, 1500);
	}

	async function load() {
		try {
			const { data } = await session.api.GET('/api/v1/me/tokens');
			tokens = data ?? [];
		} catch (e) {
			error = message(e);
		}
	}

	$effect(() => {
		void load();
	});

	async function create(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		error = null;
		try {
			const { data } = await session.api.POST('/api/v1/me/tokens', {
				body: { name: name.trim(), scope, expires_in_days: expires ? Number(expires) : null }
			});
			created = data?.token ?? null;
			name = '';
			await load();
		} catch (e) {
			error = message(e);
		} finally {
			busy = false;
		}
	}
</script>

<svelte:head><title>Access tokens · TexInk</title></svelte:head>

<div class="grid gap-6">
	<Card>
		<CardHeader>
			<CardTitle>Personal access tokens</CardTitle>
			<CardDescription>
				Tokens let the TexInk command line, scripts and AI tools (MCP) use your account. Treat them
				like passwords.
			</CardDescription>
		</CardHeader>
		<CardContent class="grid gap-4">
			{#if created}
				<Alert>
					<AlertTitle>Copy your new token now</AlertTitle>
					<AlertDescription>
						<p>It is shown only once.</p>
						<div class="mt-2 flex w-full items-center gap-2">
							<code
								class="bg-muted flex-1 truncate rounded px-2 py-1 text-xs"
								data-testid="new-token"
							>
								{created}
							</code>
							<Button
								size="icon"
								variant="outline"
								aria-label="Copy token"
								onclick={() => navigator.clipboard.writeText(created ?? '')}
							>
								<CopyIcon />
							</Button>
						</div>
					</AlertDescription>
				</Alert>
			{/if}
			<form class="grid gap-3 sm:grid-cols-[1fr_auto_auto_auto] sm:items-end" onsubmit={create}>
				<div class="grid gap-2">
					<Label for="token-name">Name</Label>
					<Input
						id="token-name"
						bind:value={name}
						maxlength={100}
						placeholder="Laptop CLI"
						required
					/>
				</div>
				<div class="grid gap-2">
					<Label for="token-scope">Access</Label>
					<Select id="token-scope" bind:value={scope}>
						<option value="read">Read only</option>
						<option value="write">Read and write</option>
					</Select>
				</div>
				<div class="grid gap-2">
					<Label for="token-expiry">Expires</Label>
					<Select id="token-expiry" bind:value={expires}>
						<option value="30">In 30 days</option>
						<option value="90">In 90 days</option>
						<option value="366">In a year</option>
						<option value="">Never</option>
					</Select>
				</div>
				<Button type="submit" disabled={busy || !name.trim()}>Create token</Button>
			</form>
			{#if error}
				<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
			{/if}
		</CardContent>
	</Card>

	<Card data-testid="mcp-help">
		<CardHeader>
			<CardTitle>Connect an AI tool</CardTitle>
			<CardDescription>
				Claude, Cursor, VS Code and other tools that speak the Model Context Protocol (MCP) can open
				your projects with a token. They read files, search, compile and read the log; with a
				read-and-write token they also comment, create files and suggest edits. Suggested edits show
				up in the editor for you to accept or reject.
			</CardDescription>
		</CardHeader>
		<CardContent class="grid gap-4 text-sm">
			<div class="grid gap-1.5">
				<span class="font-medium">Server address</span>
				<div class="flex items-center gap-2">
					<code class="bg-muted flex-1 truncate rounded px-2 py-1 text-xs" data-testid="mcp-url">
						{mcpUrl}
					</code>
					<Button
						size="icon"
						variant="outline"
						aria-label="Copy server address"
						onclick={() => copy('url', mcpUrl)}
					>
						{#if copied === 'url'}<CheckIcon />{:else}<CopyIcon />{/if}
					</Button>
				</div>
			</div>
			<div class="grid gap-1.5">
				<span class="font-medium">Claude Code</span>
				<div class="flex items-start gap-2">
					<pre
						class="bg-muted flex-1 overflow-x-auto rounded px-2 py-1.5 text-xs whitespace-pre-wrap break-all"
						data-testid="mcp-claude">{claudeCommand}</pre>
					<Button
						size="icon"
						variant="outline"
						aria-label="Copy Claude Code command"
						onclick={() => copy('claude', claudeCommand)}
					>
						{#if copied === 'claude'}<CheckIcon />{:else}<CopyIcon />{/if}
					</Button>
				</div>
			</div>
			<div class="grid gap-1.5">
				<span class="font-medium">Other tools (JSON settings)</span>
				<div class="flex items-start gap-2">
					<pre
						class="bg-muted flex-1 overflow-x-auto rounded px-2 py-1.5 text-xs">{jsonConfig}</pre>
					<Button
						size="icon"
						variant="outline"
						aria-label="Copy JSON settings"
						onclick={() => copy('json', jsonConfig)}
					>
						{#if copied === 'json'}<CheckIcon />{:else}<CopyIcon />{/if}
					</Button>
				</div>
			</div>
			<p class="text-muted-foreground text-xs">
				{created
					? 'Your new token is already filled in above.'
					: 'Create a token above and it is filled in here.'} Tools act with your permissions on each
				project. Read-and-write tokens need a paid plan.
			</p>
		</CardContent>
	</Card>

	<Card>
		<CardHeader><CardTitle>Your tokens</CardTitle></CardHeader>
		<CardContent>
			{#if tokens.length === 0}
				<p class="text-muted-foreground text-sm">You have no tokens.</p>
			{:else}
				<ul class="divide-y">
					{#each tokens as token (token.id)}
						<li class="flex items-center gap-3 py-3 text-sm">
							<div class="min-w-0 flex-1">
								<div class="flex items-center gap-2 font-medium">
									{token.name}
									<Badge variant="secondary">
										{token.scope === 'write' ? 'Read and write' : 'Read only'}
									</Badge>
								</div>
								<div class="text-muted-foreground text-xs">
									<code>{token.prefix}…</code> · created {formatDate(token.created_at)} ·
									{token.last_used_at ? `used ${formatRelative(token.last_used_at)}` : 'never used'}
									· {token.expires_at ? `expires ${formatDate(token.expires_at)}` : 'no expiry'}
								</div>
							</div>
							<Button
								variant="outline"
								size="sm"
								onclick={() => {
									revokeTarget = token;
									revokeOpen = true;
								}}
							>
								Revoke
							</Button>
						</li>
					{/each}
				</ul>
			{/if}
		</CardContent>
	</Card>
</div>

<ConfirmDialog
	bind:open={revokeOpen}
	title="Revoke this token?"
	description={`Anything using “${revokeTarget?.name}” stops working at its next request.`}
	confirmLabel="Revoke"
	destructive
	onConfirm={async () => {
		if (!revokeTarget) return;
		await session.api.DELETE('/api/v1/me/tokens/{id}', {
			params: { path: { id: revokeTarget.id } }
		});
		await load();
	}}
/>
