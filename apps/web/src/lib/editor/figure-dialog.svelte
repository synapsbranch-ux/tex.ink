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
		Label,
		Spinner,
		Textarea
	} from '@texink/ui';

	import Select from '#lib/ui/select.svelte';

	import { credits } from './ai.svelte.ts';
	import { ASPECT_RATIOS } from './figures.svelte.ts';
	import PdfThumb from './pdf-thumb.svelte';
	import type { Workspace } from './workspace.svelte.ts';

	// Draw a figure (TikZ code checked by a compiled preview) or generate an
	// image, look at it, then insert it at the cursor.

	let { workspace }: { workspace: Workspace } = $props();
	const f = $derived(workspace.figures);
	const isFigure = $derived(f.kind === 'figure');
	const hasResult = $derived(isFigure ? !!f.figure : !!f.image);
	const spent = $derived(isFigure ? f.figure?.millicredits : f.image?.millicredits);
	const balance = $derived(workspace.ai.status?.credits.remaining_millicredits ?? null);
	let insertError = $state<string | null>(null);

	function insert() {
		insertError = f.insert();
		if (!insertError) f.close();
	}

	$effect(() => {
		if (f.open) insertError = null;
	});
</script>

<Dialog bind:open={() => f.open, (v) => !v && f.close()}>
	<DialogContent class="max-h-[92dvh] overflow-y-auto sm:max-w-2xl" data-testid="figure-dialog">
		<DialogHeader>
			<DialogTitle>{isFigure ? 'Draw a figure' : 'Generate an image'}</DialogTitle>
			<DialogDescription>
				{#if isFigure}
					Describe a diagram or a plot. The AI writes TikZ code and compiles a preview; you insert
					it once it looks right.
				{:else}
					Describe the picture. It is saved in the project's images folder, then you insert it.
				{/if}
			</DialogDescription>
		</DialogHeader>

		<form
			class="grid gap-3"
			onsubmit={(e) => {
				e.preventDefault();
				f.generate(isFigure && hasResult);
			}}
		>
			<div class="grid gap-1.5">
				<Label for="figure-description">
					{#if isFigure && hasResult}What should change?{:else if isFigure}Describe the figure{:else}Describe
						the image{/if}
				</Label>
				<Textarea
					id="figure-description"
					rows={3}
					bind:value={f.description}
					placeholder={isFigure
						? 'A bar chart of accuracy for three methods: 71, 84 and 91 percent'
						: 'A watercolor of a lighthouse at dawn, calm sea'}
					onkeydown={(e: KeyboardEvent) => {
						if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) {
							e.preventDefault();
							f.generate(isFigure && hasResult);
						}
					}}
				/>
			</div>
			<div class="flex flex-wrap items-end justify-between gap-2">
				{#if !isFigure}
					<div class="grid gap-1.5">
						<Label for="image-aspect">Shape</Label>
						<Select id="image-aspect" bind:value={f.aspect}>
							{#each ASPECT_RATIOS as ratio (ratio)}
								<option value={ratio}>{ratio}</option>
							{/each}
						</Select>
					</div>
				{:else}
					<span></span>
				{/if}
				<div class="flex gap-2">
					{#if f.running}
						<Button type="button" variant="outline" onclick={() => f.stop()}>Stop</Button>
					{/if}
					<Button
						type="submit"
						variant={hasResult ? 'outline' : 'default'}
						disabled={f.running || !f.description.trim()}
					>
						{#if isFigure && hasResult}Change it{:else if hasResult}Generate another{:else if isFigure}Draw{:else}Generate{/if}
					</Button>
				</div>
			</div>
		</form>

		{#if f.running}
			<div class="text-muted-foreground flex items-center gap-2 text-sm" aria-live="polite">
				<Spinner class="size-4" />
				{f.stageText ?? 'Working…'}
			</div>
		{/if}

		{#if isFigure && f.figure}
			{#if f.figure.pdf_url}
				<PdfThumb url={f.figure.pdf_url} label="Preview of the figure" />
			{/if}
			{#if !f.figure.ok}
				<Alert variant="destructive">
					<AlertDescription>
						The preview still has errors. You can insert the code and fix it, or ask for a change.
						<ul class="mt-1 list-disc pl-4 font-mono text-xs">
							{#each f.figure.errors as e, i (i)}<li>{e}</li>{/each}
						</ul>
					</AlertDescription>
				</Alert>
			{/if}
			<details class="text-sm">
				<summary class="text-muted-foreground cursor-pointer">Code</summary>
				<pre
					class="bg-muted mt-1 max-h-48 overflow-auto rounded p-2 font-mono text-xs"
					data-testid="figure-code">{f.figure.preamble.join('\n')}

{f.figure.body}</pre>
			</details>
		{:else if !isFigure && f.image}
			<div class="flex justify-center rounded-md border bg-white p-2">
				{#if f.imageUrl}
					<img
						src={f.imageUrl}
						alt={f.description}
						class="max-h-80 object-contain"
						data-testid="image-preview"
					/>
				{:else}
					<Spinner class="size-4" />
				{/if}
			</div>
			<p class="text-muted-foreground text-xs">
				Saved as <code>{f.image.path}</code>.
				{#if f.image.images_left != null}
					{f.image.images_left} image{f.image.images_left === 1 ? '' : 's'} left this month.
				{/if}
			</p>
		{/if}

		{#if f.error}
			<Alert variant="destructive"><AlertDescription>{f.error}</AlertDescription></Alert>
		{/if}
		{#if insertError}
			<Alert variant="destructive"><AlertDescription>{insertError}</AlertDescription></Alert>
		{/if}

		<DialogFooter class="items-center gap-2 sm:justify-between">
			<span class="text-muted-foreground text-xs" data-testid="figure-credits">
				{#if workspace.ai.status?.own_key}Paid with your OpenRouter key.
				{:else}
					{#if spent != null}Used {credits(spent)} credits.{/if}
					{#if balance != null}{credits(Math.max(0, balance))} left this month.{/if}
				{/if}
			</span>
			<div class="flex gap-2">
				<Button variant="outline" onclick={() => f.close()}>Cancel</Button>
				<Button disabled={!hasResult || f.running || !workspace.canType} onclick={insert}>
					{workspace.suggesting ? 'Suggest inserting' : 'Insert'}
				</Button>
			</div>
		</DialogFooter>
	</DialogContent>
</Dialog>
