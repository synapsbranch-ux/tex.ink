<script lang="ts">
	import CircleCheckIcon from '@lucide/svelte/icons/circle-check';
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
		Label,
		Textarea
	} from '@texink/ui';

	import { message, session } from '../session.svelte.ts';
	import { help, helpContext } from './help.svelte.ts';

	const KINDS = [
		{ value: 'question', label: 'Question' },
		{ value: 'bug', label: 'Something’s broken' },
		{ value: 'feature', label: 'Idea' },
		{ value: 'billing', label: 'Billing' }
	];

	let category = $state('question');
	let subject = $state('');
	let body = $state('');
	let busy = $state(false);
	let error = $state<string | null>(null);
	let sent = $state<{ id: string; number: number } | null>(null);
	const id = $props.id();

	$effect(() => {
		if (help.open) {
			error = null;
			sent = null;
		}
	});

	async function send(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		error = null;
		try {
			const { data } = await session.api.POST('/api/v1/support/tickets', {
				body: { subject, body, category, context: helpContext() }
			});
			if (data) sent = { id: data.id, number: data.number };
			subject = '';
			body = '';
			category = 'question';
		} catch (e) {
			error = message(e);
		} finally {
			busy = false;
		}
	}
</script>

<Dialog bind:open={help.open}>
	<DialogContent class="sm:max-w-lg">
		{#if sent}
			<DialogHeader>
				<DialogTitle class="flex items-center gap-2">
					<CircleCheckIcon class="text-success size-5" aria-hidden="true" />Your question is sent
				</DialogTitle>
				<DialogDescription>
					We answer by email at {session.me?.email}, usually within a day. The conversation (#{sent.number})
					is also in your account.
				</DialogDescription>
			</DialogHeader>
			<DialogFooter>
				<Button
					variant="outline"
					href="/account/support/{sent.id}"
					onclick={() => (help.open = false)}
				>
					See the conversation
				</Button>
				<Button onclick={() => (help.open = false)}>Done</Button>
			</DialogFooter>
		{:else}
			<form onsubmit={send} class="grid gap-4">
				<DialogHeader>
					<DialogTitle>Ask for help</DialogTitle>
					<DialogDescription>
						A person from TexInk answers by email at {session.me?.email}, usually within a day.
					</DialogDescription>
				</DialogHeader>
				<div
					class="bg-muted inline-flex w-fit flex-wrap rounded-md p-0.5"
					role="radiogroup"
					aria-label="What is it about?"
				>
					{#each KINDS as k (k.value)}
						<button
							type="button"
							role="radio"
							aria-checked={category === k.value}
							class="aria-checked:bg-background text-muted-foreground aria-checked:text-foreground hover:text-foreground rounded px-2.5 py-1 text-xs font-medium aria-checked:shadow-sm"
							onclick={() => (category = k.value)}
						>
							{k.label}
						</button>
					{/each}
				</div>
				<div class="grid gap-1.5">
					<Label for="{id}-subject">Subject</Label>
					<Input
						id="{id}-subject"
						bind:value={subject}
						required
						maxlength={200}
						placeholder="My PDF does not update"
					/>
				</div>
				<div class="grid gap-1.5">
					<Label for="{id}-body">What happened?</Label>
					<Textarea
						id="{id}-body"
						bind:value={body}
						required
						rows={6}
						maxlength={20000}
						placeholder="What you did, what you expected and what you saw instead."
					/>
					<p class="text-muted-foreground text-xs">
						We also see the page you are on and your browser, to help us help you.
					</p>
				</div>
				{#if error}
					<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>
				{/if}
				<DialogFooter>
					<Button type="button" variant="outline" onclick={() => (help.open = false)}>
						Cancel
					</Button>
					<Button type="submit" disabled={busy || !subject.trim() || !body.trim()}>Send</Button>
				</DialogFooter>
			</form>
		{/if}
	</DialogContent>
</Dialog>
