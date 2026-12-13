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
		DialogTitle
	} from '@texink/ui';

	import { message } from '../session.svelte.ts';

	interface Props {
		open: boolean;
		title: string;
		description: string;
		confirmLabel: string;
		destructive?: boolean;
		onConfirm: () => Promise<void>;
	}

	let {
		open = $bindable(),
		title,
		description,
		confirmLabel,
		destructive = false,
		onConfirm
	}: Props = $props();

	let busy = $state(false);
	let error = $state<string | null>(null);

	$effect(() => {
		if (open) error = null;
	});

	async function confirm() {
		busy = true;
		error = null;
		try {
			await onConfirm();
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
		<DialogHeader>
			<DialogTitle>{title}</DialogTitle>
			<DialogDescription>{description}</DialogDescription>
		</DialogHeader>
		{#if error}
			<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
		{/if}
		<DialogFooter>
			<Button variant="outline" onclick={() => (open = false)}>Cancel</Button>
			<Button variant={destructive ? 'destructive' : 'default'} disabled={busy} onclick={confirm}>
				{confirmLabel}
			</Button>
		</DialogFooter>
	</DialogContent>
</Dialog>
