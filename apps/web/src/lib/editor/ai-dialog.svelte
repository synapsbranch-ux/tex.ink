<script lang="ts">
	import NibIcon from '#lib/icons/nib-icon.svelte';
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
		Spinner
	} from '@texink/ui';

	import { credits } from './ai.svelte.ts';
	import type { Workspace } from './workspace.svelte.ts';

	// The result of an AI quick action: streamed text, then Accept or Discard
	// for edits. Nothing reaches the document until the user accepts it.

	let { workspace }: { workspace: Workspace } = $props();
	const ai = $derived(workspace.ai);
	let applyError = $state<string | null>(null);

	const balance = $derived(ai.status?.credits.remaining_millicredits ?? null);

	function accept(suggest: boolean) {
		applyError = ai.apply(suggest);
		if (!applyError) ai.close();
	}

	$effect(() => {
		if (ai.open) applyError = null;
	});
</script>

<Dialog bind:open={() => ai.open, (v) => !v && ai.close()}>
	<DialogContent class="sm:max-w-2xl" data-testid="ai-dialog">
		<DialogHeader>
			<DialogTitle class="flex items-center gap-2">
				<NibIcon class="size-4" />
				{ai.title}
			</DialogTitle>
			<DialogDescription>
				{#if ai.edits}
					The AI suggests a change. Read it, then accept or discard it.
				{:else}
					The AI reads only what this action needs from your project.
				{/if}
			</DialogDescription>
		</DialogHeader>

		{#if ai.edits && ai.target?.original}
			<details class="text-sm">
				<summary class="text-muted-foreground cursor-pointer">Original text</summary>
				<pre
					class="bg-muted mt-1 max-h-40 overflow-auto rounded p-2 font-mono text-xs whitespace-pre-wrap">{ai
						.target.original}</pre>
			</details>
		{/if}

		<div
			class={[
				'max-h-[50vh] min-h-24 overflow-auto rounded border p-3 text-sm whitespace-pre-wrap',
				ai.edits && 'font-mono text-xs'
			]}
			data-testid="ai-result"
			aria-live="polite"
			aria-busy={ai.running}
		>
			{ai.text}{#if ai.running}<span class="inline-flex align-middle">
					<Spinner class="ml-1 size-3" />
				</span>{/if}{#if !ai.running && !ai.text && !ai.error}<span class="text-muted-foreground">
					No answer.
				</span>{/if}
		</div>

		{#if ai.error}
			<Alert variant="destructive">
				<AlertDescription>
					{ai.error}
					{#if ai.outOfCredits}
						<a class="underline" href="/account/plan">See plans for more credits</a>
					{/if}
				</AlertDescription>
			</Alert>
		{/if}
		{#if applyError}
			<Alert variant="destructive"><AlertDescription>{applyError}</AlertDescription></Alert>
		{/if}

		<DialogFooter class="items-center gap-2 sm:justify-between">
			<span class="text-muted-foreground text-xs" data-testid="ai-credits">
				{#if ai.status?.own_key}Paid with your OpenRouter key.
				{:else}{#if ai.spent != null}Used {credits(ai.spent)} credits.{/if}{/if}
				{#if balance != null && !ai.status?.own_key}
					{credits(Math.max(0, balance))} credits left this month{ai.status?.team_pool
						? ' (team pool)'
						: ''}.
				{/if}
			</span>
			<div class="flex gap-2">
				{#if ai.running}
					<Button variant="outline" onclick={() => ai.stop()}>Stop</Button>
				{:else if ai.error}
					<Button variant="outline" onclick={() => ai.retry()}>Try again</Button>
				{/if}
				{#if ai.edits}
					<Button variant="outline" onclick={() => ai.close()}>Discard</Button>
					{#if workspace.canEdit && !workspace.suggesting}
						<Button
							variant="outline"
							disabled={ai.running || !ai.text || !!ai.error}
							onclick={() => accept(true)}
						>
							Add as suggestion
						</Button>
					{/if}
					<Button
						disabled={ai.running || !ai.text || !!ai.error || !workspace.canType}
						onclick={() => accept(workspace.suggesting)}
					>
						{workspace.suggesting ? 'Suggest' : 'Accept'}
					</Button>
				{:else}
					<Button onclick={() => ai.close()}>Done</Button>
				{/if}
			</div>
		</DialogFooter>
	</DialogContent>
</Dialog>

<!-- Asks for the one detail some actions need before they run. -->
<Dialog bind:open={() => ai.pending !== null, (v) => !v && (ai.pending = null)}>
	<DialogContent class="sm:max-w-md">
		<DialogHeader>
			<DialogTitle>{ai.pending?.title}</DialogTitle>
		</DialogHeader>
		<form
			class="grid gap-3"
			onsubmit={(e) => {
				e.preventDefault();
				ai.confirmPending();
			}}
		>
			<Label for="ai-input">{ai.pending?.label}</Label>
			{#if ai.pending}
				<Input
					id="ai-input"
					bind:value={ai.pending.value}
					placeholder={ai.pending.placeholder}
					autocomplete="off"
				/>
			{/if}
			<DialogFooter>
				<Button type="submit" disabled={!ai.pending?.value.trim()}>Run</Button>
			</DialogFooter>
		</form>
	</DialogContent>
</Dialog>
