<script lang="ts">
	import UsersIcon from '@lucide/svelte/icons/users';
	import type { Schema } from '@texink/api-client';
	import { Alert, AlertDescription, Label, Switch } from '@texink/ui';

	import { message, session } from '#lib/session.svelte.ts';
	import Select from '#lib/ui/select.svelte';

	// A team project's defaults for the whole team: what every member may do
	// with it, and whether members can start new projects from it.

	let { projectId }: { projectId: string } = $props();

	let info = $state<Schema<'ProjectTeam'> | null>(null);
	let error = $state<string | null>(null);
	let saving = $state(false);

	$effect(() => {
		session.api
			.GET('/api/v1/projects/{id}/team', { params: { path: { id: projectId } } })
			.then(({ data }) => (info = data ?? null))
			.catch(() => (info = null));
	});

	const access = $derived(info?.access ?? 'none');

	async function save(next: { access: Schema<'ProjectRole'> | null; template: boolean }) {
		saving = true;
		error = null;
		try {
			const { data } = await session.api.PUT('/api/v1/projects/{id}/team', {
				params: { path: { id: projectId } },
				body: next
			});
			if (data) info = data;
		} catch (e) {
			error = message(e);
		} finally {
			saving = false;
		}
	}

	function onAccess(value: string) {
		const next = value === 'none' ? null : (value as Schema<'ProjectRole'>);
		void save({ access: next, template: next === null ? false : (info?.template ?? false) });
	}
</script>

{#if info?.team}
	<section class="bg-muted/40 grid gap-3 rounded-lg border p-3" data-testid="project-team">
		<div class="flex flex-wrap items-center gap-x-3 gap-y-2">
			<UsersIcon class="text-muted-foreground size-4 shrink-0" />
			<Label for="team-access" class="min-w-0 flex-1 text-sm font-normal">
				<span>Everyone in <span class="font-medium">{info.team_name}</span></span>
			</Label>
			<Select
				id="team-access"
				size="sm"
				class="w-40"
				value={access}
				disabled={!info.can_manage || saving}
				onchange={(e) => onAccess(e.currentTarget.value)}
			>
				<option value="none">Only people invited</option>
				<option value="viewer">Can view</option>
				<option value="reviewer">Can comment</option>
				<option value="editor">Can edit</option>
			</Select>
		</div>
		<div class="flex items-center gap-3">
			<Switch
				id="team-template"
				checked={info.template}
				disabled={!info.can_manage || saving}
				onCheckedChange={(on) =>
					save({ access: info?.access ?? (on ? 'viewer' : null), template: on })}
			/>
			<Label for="team-template" class="grid gap-0.5 text-sm font-normal">
				Team template
				<span class="text-muted-foreground text-xs">
					Members can start new projects from a copy of this one.
				</span>
			</Label>
		</div>
		{#if error}
			<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
		{/if}
	</section>
{/if}
