<script lang="ts">
	import CheckIcon from '@lucide/svelte/icons/check';
	import CopyIcon from '@lucide/svelte/icons/copy';
	import Trash2Icon from '@lucide/svelte/icons/trash-2';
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
		Label
	} from '@texink/ui';

	import { message, session } from '#lib/session.svelte.ts';
	import Select from '#lib/ui/select.svelte';

	// Email domains the team owns: proven with a DNS TXT record, then people
	// with an address there join at once or ask to join.

	let { teamId, enabled }: { teamId: string; enabled: boolean } = $props();

	let domains = $state<Schema<'DomainView'>[]>([]);
	let input = $state('');
	let busy = $state<string | null>(null);
	let error = $state<string | null>(null);
	let notice = $state<string | null>(null);
	let copied = $state<string | null>(null);

	async function load() {
		const { data } = await session.api.GET('/api/v1/teams/{id}/domains', {
			params: { path: { id: teamId } }
		});
		domains = data ?? [];
	}

	$effect(() => {
		void teamId;
		load().catch(() => (domains = []));
	});

	async function run(key: string, action: () => Promise<unknown>, done?: string) {
		busy = key;
		error = null;
		notice = null;
		try {
			await action();
			await load();
			if (done) notice = done;
		} catch (e) {
			error = message(e);
		} finally {
			busy = null;
		}
	}

	function add(event: SubmitEvent) {
		event.preventDefault();
		void run('add', () =>
			session.api.POST('/api/v1/teams/{id}/domains', {
				params: { path: { id: teamId } },
				body: { domain: input }
			})
		).then(() => {
			if (!error) input = '';
		});
	}

	const path = (d: Schema<'DomainView'>) => ({ params: { path: { id: teamId, domain: d.id } } });

	async function copy(text: string) {
		await navigator.clipboard.writeText(text);
		copied = text;
		setTimeout(() => (copied = null), 1500);
	}

	const POLICIES: Record<Schema<'JoinPolicy'>, string> = {
		invite: 'Join at once',
		request: 'Ask an admin',
		off: 'Do not suggest'
	};
</script>

<Card data-testid="team-domains">
	<CardHeader>
		<CardTitle>Email domains</CardTitle>
		<CardDescription>
			Prove the team owns a domain, and people who sign in with an address there are offered the
			team.
		</CardDescription>
	</CardHeader>
	<CardContent class="grid gap-4">
		<form class="flex flex-wrap items-end gap-2" onsubmit={add}>
			<div class="grid min-w-56 flex-1 gap-1.5">
				<Label for="domain-input">Domain</Label>
				<Input
					id="domain-input"
					placeholder="univ-lyon.fr"
					bind:value={input}
					disabled={!enabled}
				/>
			</div>
			<Button
				type="submit"
				variant="outline"
				disabled={!enabled || busy === 'add' || input.trim() === ''}
			>
				Add domain
			</Button>
		</form>
		{#if !enabled}
			<p class="text-muted-foreground -mt-2 text-xs">Domains need the Team plan.</p>
		{/if}
		{#if error}
			<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
		{/if}
		{#if notice}
			<Alert><AlertDescription>{notice}</AlertDescription></Alert>
		{/if}
		{#each domains as d (d.id)}
			<div class="grid gap-3 rounded-lg border p-3" data-testid="team-domain">
				<div class="flex flex-wrap items-center gap-2">
					<span class="font-medium">{d.domain}</span>
					{#if d.verified}
						<Badge variant="secondary"><CheckIcon />Verified</Badge>
					{:else}
						<Badge variant="outline">Not verified yet</Badge>
					{/if}
					<span class="ml-auto flex items-center gap-2">
						{#if d.verified}
							<Select
								aria-label="When someone from {d.domain} signs in"
								size="sm"
								class="w-36"
								value={d.policy}
								disabled={busy === d.id}
								onchange={(e) =>
									run(d.id, () =>
										session.api.PATCH('/api/v1/teams/{id}/domains/{domain}', {
											...path(d),
											body: { policy: e.currentTarget.value as Schema<'JoinPolicy'> }
										})
									)}
							>
								{#each Object.entries(POLICIES) as [value, label] (value)}
									<option {value}>{label}</option>
								{/each}
							</Select>
						{/if}
						<Button
							variant="ghost"
							size="icon"
							class="size-8"
							aria-label="Remove {d.domain}"
							disabled={busy === d.id}
							onclick={() =>
								run(d.id, () => session.api.DELETE('/api/v1/teams/{id}/domains/{domain}', path(d)))}
						>
							<Trash2Icon />
						</Button>
					</span>
				</div>
				{#if !d.verified}
					<p class="text-muted-foreground text-sm">
						Add this TXT record at your DNS provider, then press Verify. It can take a few minutes
						to appear.
					</p>
					<dl class="bg-muted/50 grid gap-2 rounded-md p-3 font-mono text-xs">
						{#each [{ k: 'Name', v: d.record_name }, { k: 'Value', v: d.record_value }] as row (row.k)}
							<div class="flex items-center gap-2">
								<dt class="text-muted-foreground w-12 shrink-0 font-sans">{row.k}</dt>
								<dd class="min-w-0 flex-1 truncate" title={row.v}>{row.v}</dd>
								<Button
									variant="ghost"
									size="icon"
									class="size-7"
									aria-label="Copy {row.k.toLowerCase()}"
									onclick={() => copy(row.v)}
								>
									{#if copied === row.v}<CheckIcon />{:else}<CopyIcon />{/if}
								</Button>
							</div>
						{/each}
					</dl>
					<div>
						<Button
							size="sm"
							disabled={busy === d.id}
							onclick={() =>
								run(
									d.id,
									() => session.api.POST('/api/v1/teams/{id}/domains/{domain}/verify', path(d)),
									`${d.domain} is verified.`
								)}
						>
							Verify
						</Button>
					</div>
				{/if}
			</div>
		{/each}
	</CardContent>
</Card>
