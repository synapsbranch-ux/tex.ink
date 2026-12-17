<script lang="ts">
	import EyeIcon from '@lucide/svelte/icons/eye';
	import ExternalLinkIcon from '@lucide/svelte/icons/external-link';
	import {
		Button,
		Dialog,
		DialogContent,
		DialogDescription,
		DialogFooter,
		DialogHeader,
		DialogTitle,
		Label
	} from '@texink/ui';

	import { formatDateTime } from './format.ts';
	import ReasonDialog from './reason-dialog.svelte';
	import { session } from './session.svelte.ts';
	import Select from './ui/select.svelte';

	/** Opens the app as this person sees it: read-only, for a while, audited. */
	let {
		user,
		name,
		size = 'sm'
	}: { user: string; name: string; size?: 'sm' | 'default' } = $props();

	let asking = $state(false);
	let minutes = $state('30');
	let started = $state<{ url: string; expires_at: string } | null>(null);
	let ready = $state(false);
	const id = $props.id();
</script>

<Button variant="outline" {size} onclick={() => (asking = true)}>
	<EyeIcon />View as customer
</Button>

<ReasonDialog
	bind:open={asking}
	title="See the app as {name}?"
	description="You see exactly what they see, read-only: nothing can be changed or compiled, and they are not shown as present. The view ends by itself, and the audit log keeps who looked, when and why."
	confirmLabel="Start the view"
	onConfirm={async (reason) => {
		const { data } = await session.api.POST('/api/v1/admin/users/{id}/view-as', {
			params: { path: { id: user } },
			body: { reason, minutes: Number(minutes) }
		});
		if (data) {
			started = data;
			ready = true;
		}
	}}
>
	{#snippet fields()}
		<div class="grid gap-1.5">
			<Label for="{id}-minutes">For</Label>
			<Select id="{id}-minutes" bind:value={minutes}>
				<option value="15">15 minutes</option>
				<option value="30">30 minutes</option>
				<option value="60">1 hour</option>
			</Select>
		</div>
	{/snippet}
</ReasonDialog>

<Dialog bind:open={ready}>
	<DialogContent>
		<DialogHeader>
			<DialogTitle>The view is ready</DialogTitle>
			<DialogDescription>
				It opens in a new tab and lasts until {started ? formatDateTime(started.expires_at) : ''}.
				Keep the link to yourself. Press “Exit” in the tab’s banner to end it sooner.
			</DialogDescription>
		</DialogHeader>
		<DialogFooter>
			<Button variant="outline" onclick={() => (ready = false)}>Close</Button>
			{#if started}
				<Button
					href={started.url}
					target="_blank"
					rel="noopener noreferrer"
					onclick={() => (ready = false)}
				>
					<ExternalLinkIcon />Open as {name}
				</Button>
			{/if}
		</DialogFooter>
	</DialogContent>
</Dialog>
