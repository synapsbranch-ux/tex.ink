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
	import type { Snippet } from 'svelte';

	import { message } from './session.svelte.ts';

	interface Props {
		open: boolean;
		title: string;
		description: string;
		confirmLabel: string;
		destructive?: boolean;
		/** Extra fields above the reason. */
		fields?: Snippet;
		/** Runs the action with the reason; a thrown error shows in the dialog. */
		onConfirm: (reason: string) => Promise<void>;
	}

	let {
		open = $bindable(),
		title,
		description,
		confirmLabel,
		destructive = false,
		fields,
		onConfirm
	}: Props = $props();

	let reason = $state('');
	let busy = $state(false);
	let error = $state<string | null>(null);
	const id = $props.id();

	$effect(() => {
		if (open) {
			reason = '';
			error = null;
		}
	});

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		error = null;
		try {
			await onConfirm(reason);
			open = false;
		} catch (e) {
			error = message(e);
		} finally {
			busy = false;
		}
	}
</script>

<!-- An operator action that needs a reason for the audit log. -->
<Dialog bind:open>
	<DialogContent>
		<form onsubmit={submit} class="grid gap-4">
			<DialogHeader>
				<DialogTitle>{title}</DialogTitle>
				<DialogDescription>{description}</DialogDescription>
			</DialogHeader>
			{@render fields?.()}
			<div class="grid gap-1.5">
				<Label for="{id}-reason">Reason, for the audit log</Label>
				<Input id="{id}-reason" required maxlength={300} bind:value={reason} />
			</div>
			{#if error}<Alert variant="destructive">
					<AlertDescription>{error}</AlertDescription>
				</Alert>{/if}
			<DialogFooter>
				<Button type="button" variant="outline" onclick={() => (open = false)}>Cancel</Button>
				<Button type="submit" variant={destructive ? 'destructive' : 'default'} disabled={busy}>
					{confirmLabel}
				</Button>
			</DialogFooter>
		</form>
	</DialogContent>
</Dialog>
