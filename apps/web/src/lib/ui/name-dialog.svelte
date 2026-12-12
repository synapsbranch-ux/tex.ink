<script lang="ts">
	import {
		Alert,
		AlertDescription,
		Button,
		Dialog,
		DialogContent,
		DialogDescription,
		DialogFooter,
		DialogHeader,
		DialogTitle,
		Input,
		Label
	} from '@texink/ui';

	import { message } from '../session.svelte';

	interface Props {
		open: boolean;
		title: string;
		description?: string;
		label?: string;
		initial?: string;
		submitLabel: string;
		/** Throws to show an error and keep the dialog open. */
		onSubmit: (name: string) => Promise<void>;
	}

	let {
		open = $bindable(),
		title,
		description,
		label = 'Name',
		initial = '',
		submitLabel,
		onSubmit
	}: Props = $props();

	let name = $state('');
	let busy = $state(false);
	let error = $state<string | null>(null);

	$effect(() => {
		if (open) {
			name = initial;
			error = null;
		}
	});

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		if (!name.trim()) return;
		busy = true;
		error = null;
		try {
			await onSubmit(name.trim());
			open = false;
		} catch (e) {
			error = message(e);
		} finally {
			busy = false;
		}
	}
</script>

<Dialog bind:open>
	<DialogContent>
		<form class="grid gap-4" onsubmit={submit}>
			<DialogHeader>
				<DialogTitle>{title}</DialogTitle>
				{#if description}<DialogDescription>{description}</DialogDescription>{/if}
			</DialogHeader>
			<div class="grid gap-2">
				<Label for="name-dialog-input">{label}</Label>
				<Input id="name-dialog-input" bind:value={name} maxlength={255} autofocus required />
			</div>
			{#if error}
				<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
			{/if}
			<DialogFooter>
				<Button variant="outline" onclick={() => (open = false)}>Cancel</Button>
				<Button type="submit" disabled={busy || !name.trim()}>{submitLabel}</Button>
			</DialogFooter>
		</form>
	</DialogContent>
</Dialog>
