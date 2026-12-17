<script lang="ts">
	import PinIcon from '@lucide/svelte/icons/pin';
	import PinOffIcon from '@lucide/svelte/icons/pin-off';
	import Trash2Icon from '@lucide/svelte/icons/trash-2';
	import type { Schema } from '@texink/api-client';
	import {
		Alert,
		AlertDescription,
		Button,
		Card,
		CardContent,
		CardHeader,
		CardTitle,
		Label,
		Switch,
		Textarea
	} from '@texink/ui';

	import { formatDateTime, formatRelative } from './format.ts';
	import { message, session } from './session.svelte.ts';
	import ConfirmDialog from './ui/confirm-dialog.svelte';

	/** Notes operators keep on a person or a team. Only operators see them. */
	let { user, workspace }: { user?: string; workspace?: string } = $props();

	let notes = $state<Schema<'CustomerNote'>[] | null>(null);
	let body = $state('');
	let pinned = $state(false);
	let busy = $state(false);
	let error = $state<string | null>(null);
	let removing = $state<Schema<'CustomerNote'> | null>(null);
	let removeOpen = $state(false);
	const id = $props.id();

	async function load() {
		try {
			const { data } = user
				? await session.api.GET('/api/v1/admin/users/{id}/notes', {
						params: { path: { id: user } }
					})
				: await session.api.GET('/api/v1/admin/workspaces/{id}/notes', {
						params: { path: { id: workspace ?? '' } }
					});
			notes = data ?? [];
			error = null;
		} catch (e) {
			error = message(e);
		}
	}

	$effect(() => {
		void user;
		void workspace;
		void load();
	});

	async function add(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		error = null;
		try {
			const input = { body, pinned };
			if (user)
				await session.api.POST('/api/v1/admin/users/{id}/notes', {
					params: { path: { id: user } },
					body: input
				});
			else
				await session.api.POST('/api/v1/admin/workspaces/{id}/notes', {
					params: { path: { id: workspace ?? '' } },
					body: input
				});
			body = '';
			pinned = false;
			await load();
		} catch (e) {
			error = message(e);
		} finally {
			busy = false;
		}
	}

	async function pin(note: Schema<'CustomerNote'>) {
		try {
			await session.api.PATCH('/api/v1/admin/notes/{id}', {
				params: { path: { id: note.id } },
				body: { pinned: !note.pinned }
			});
			await load();
		} catch (e) {
			error = message(e);
		}
	}
</script>

<Card>
	<CardHeader><CardTitle class="text-base">Notes</CardTitle></CardHeader>
	<CardContent class="space-y-4">
		<form onsubmit={add} class="space-y-2">
			<Label for="{id}-body" class="sr-only">New note</Label>
			<Textarea
				id="{id}-body"
				bind:value={body}
				rows={3}
				maxlength={5000}
				placeholder="What should the next person know? Only operators see notes."
			/>
			<div class="flex items-center justify-between gap-3">
				<div class="flex items-center gap-2">
					<Switch id="{id}-pin" bind:checked={pinned} />
					<Label for="{id}-pin" class="text-sm font-normal">Pin to the top</Label>
				</div>
				<Button type="submit" size="sm" disabled={busy || !body.trim()}>Add note</Button>
			</div>
		</form>
		{#if error}
			<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
		{/if}
		<ul class="space-y-3">
			{#each notes ?? [] as note (note.id)}
				<li
					class={[
						'rounded-md border p-3 text-sm',
						note.pinned && 'border-amber-300 bg-amber-50 dark:border-amber-800 dark:bg-amber-950/30'
					]}
				>
					<p class="whitespace-pre-wrap">{note.body}</p>
					<div class="text-muted-foreground mt-2 flex items-center gap-2 text-xs">
						{#if note.pinned}<PinIcon class="size-3" aria-label="Pinned" />{/if}
						<span title={formatDateTime(note.created_at)}>
							{note.author_email ?? 'An operator'} · {formatRelative(note.created_at)}
						</span>
						<span class="ml-auto flex gap-1">
							<Button
								variant="ghost"
								size="icon"
								class="size-7"
								aria-label={note.pinned ? 'Unpin' : 'Pin'}
								onclick={() => pin(note)}
							>
								{#if note.pinned}<PinOffIcon />{:else}<PinIcon />{/if}
							</Button>
							<Button
								variant="ghost"
								size="icon"
								class="size-7"
								aria-label="Delete note"
								onclick={() => {
									removing = note;
									removeOpen = true;
								}}
							>
								<Trash2Icon />
							</Button>
						</span>
					</div>
				</li>
			{:else}
				<li class="text-muted-foreground text-sm">{notes ? 'No notes yet.' : 'Loading…'}</li>
			{/each}
		</ul>
	</CardContent>
</Card>

<ConfirmDialog
	bind:open={removeOpen}
	title="Delete this note?"
	description="It is removed for every operator. The audit log keeps that it existed."
	confirmLabel="Delete"
	destructive
	onConfirm={async () => {
		if (!removing) return;
		await session.api.DELETE('/api/v1/admin/notes/{id}', {
			params: { path: { id: removing.id } }
		});
		await load();
	}}
/>
