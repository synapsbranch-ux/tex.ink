<script lang="ts">
	import BookIcon from '@lucide/svelte/icons/book';
	import BookOpenIcon from '@lucide/svelte/icons/book-open';
	import CheckIcon from '@lucide/svelte/icons/check';
	import ImageUpIcon from '@lucide/svelte/icons/image-up';
	import XIcon from '@lucide/svelte/icons/x';
	import LockIcon from '@lucide/svelte/icons/lock';
	import MinusIcon from '@lucide/svelte/icons/minus';
	import NotebookIcon from '@lucide/svelte/icons/notebook';
	import PlusIcon from '@lucide/svelte/icons/plus';
	import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
	import StickyNoteIcon from '@lucide/svelte/icons/sticky-note';
	import TriangleAlertIcon from '@lucide/svelte/icons/triangle-alert';
	import {
		Alert,
		AlertDescription,
		Button,
		cn,
		Dialog,
		DialogContent,
		DialogDescription,
		DialogHeader,
		DialogTitle,
		Input,
		Label,
		Skeleton,
		Spinner,
		Textarea
	} from '@texink/ui';
	import type { Component } from 'svelte';

	import PdfThumb from '#lib/editor/pdf-thumb.svelte';
	import NibIcon from '#lib/icons/nib-icon.svelte';
	import Select from '#lib/ui/select.svelte';

	import PictureThumb from './picture-thumb.svelte';
	import { MAX_REFERENCES, money, type PrintOrderDraft, type PrintStep } from './print.svelte.ts';

	// Ordering printed copies: format, cover, delivery, then Stripe.

	let { draft, pages }: { draft: PrintOrderDraft; pages: number | null } = $props();

	const c = $derived(draft.catalog);
	const o = $derived(draft.options);
	const q = $derived(draft.quote);
	const pageCount = $derived(q?.pages ?? pages);
	const currency = $derived(q?.currency ?? c?.currency ?? 'usd');

	const BINDING_ICONS: Record<string, Component> = {
		paperback: BookOpenIcon,
		hardcover: BookIcon,
		coil: NotebookIcon,
		saddle: StickyNoteIcon
	};

	const STEPS: { id: PrintStep; label: string }[] = [
		{ id: 'book', label: 'Book' },
		{ id: 'cover', label: 'Cover' },
		{ id: 'delivery', label: 'Delivery' }
	];
	const stepIndex = $derived(STEPS.findIndex((s) => s.id === draft.step));
	const nextStep = $derived(STEPS[stepIndex + 1] ?? null);
	const prevStep = $derived(STEPS[stepIndex - 1] ?? null);

	const trimLabel = $derived(c?.trims.find((t) => t.id === o.trim)?.label ?? o.trim);
	const pdfTrimLabel = $derived(
		q?.pdf_trim ? (c?.trims.find((t) => t.id === q.pdf_trim)?.label ?? q.pdf_trim) : null
	);
	const sizeMismatch = $derived(!!q && q.pdf_trim !== o.trim);
	const inchesOf = (pt: number) => (pt / 72).toFixed(2).replace(/\.?0+$/, '');

	function fits(b: { min_pages: number; max_pages: number }) {
		return pageCount == null || (pageCount >= b.min_pages && pageCount <= b.max_pages);
	}

	function choose(field: 'binding' | 'trim' | 'ink' | 'paper' | 'finish' | 'shipping', v: string) {
		draft.options[field] = v;
		if (field === 'ink' && v === 'premium') draft.options.paper = 'coated';
		if (field === 'paper' && v === 'uncoated' && draft.options.ink === 'premium')
			draft.options.ink = 'color';
		if (field !== 'shipping') draft.cover = null;
		draft.requote();
	}

	function setQuantity(n: number) {
		draft.options.quantity = Math.max(1, Math.min(c?.max_quantity ?? 50, Math.round(n) || 1));
		draft.requote();
	}

	function go(step: PrintStep) {
		draft.step = step;
		if (step === 'cover' && !draft.cover && !draft.drawing) void draft.drawCover();
	}

	// The cover is drawn for the size and page count, so redraw on demand
	// after a change of text or theme.
	let coverDirty = $state(false);
	function coverChanged() {
		coverDirty = !!draft.cover;
	}
	let picker = $state<HTMLInputElement | null>(null);
	let referencePicker = $state<HTMLInputElement | null>(null);
	let generating = $state(false);
	let picturePrompt = $state('');
	const LAYOUTS = [
		{ id: 'full', label: 'Full cover' },
		{ id: 'framed', label: 'Above the title' }
	];
	const dpi = $derived(draft.cover?.image_dpi ?? null);
	const pictureName = $derived(o.cover.image?.split('/').pop() ?? null);

	function redraw() {
		coverDirty = false;
		void draft.drawCover();
	}
</script>

{#snippet choiceGrid(
	field: 'ink' | 'paper' | 'finish' | 'shipping',
	list: { id: string; label: string; note: string }[],
	label: string
)}
	<fieldset class="grid gap-1.5">
		<legend class="mb-1.5 text-sm font-medium">{label}</legend>
		<div class="grid grid-cols-1 gap-2 sm:grid-cols-2" role="radiogroup" aria-label={label}>
			{#each list as item (item.id)}
				{@const on = o[field] === item.id}
				<button
					type="button"
					role="radio"
					aria-checked={on}
					class={cn(
						'hover:bg-accent/60 flex items-start gap-2 rounded-md border px-3 py-2 text-left transition-colors',
						on && 'border-primary bg-accent/40 ring-primary/30 ring-1'
					)}
					onclick={() => choose(field, item.id)}
				>
					<span
						class={cn(
							'mt-0.5 flex size-4 shrink-0 items-center justify-center rounded-full border',
							on && 'border-primary bg-primary text-primary-foreground'
						)}
						aria-hidden="true"
					>
						{#if on}<CheckIcon class="size-3" />{/if}
					</span>
					<span class="min-w-0">
						<span class="block text-sm leading-tight font-medium">{item.label}</span>
						<span class="text-muted-foreground block text-xs">{item.note}</span>
					</span>
				</button>
			{/each}
		</div>
	</fieldset>
{/snippet}

{#snippet pictureSection()}
	<fieldset class="grid gap-2" data-testid="cover-picture">
		<legend class="mb-1.5 text-sm font-medium">Picture</legend>
		<input
			bind:this={picker}
			type="file"
			accept="image/png,image/jpeg"
			class="hidden"
			aria-label="Picture file"
			onchange={(e) => {
				const file = e.currentTarget.files?.[0];
				if (file) void draft.uploadPicture(file);
				e.currentTarget.value = '';
			}}
		/>
		{#if o.cover.image}
			<div class="flex items-start gap-3">
				<PictureThumb {draft} path={o.cover.image} class="h-24 w-16 sm:h-28 sm:w-20" />
				<div class="grid min-w-0 gap-2">
					<span
						class="inline-flex max-w-full min-w-0 items-center gap-1.5 text-sm"
						data-testid="cover-picture-name"
					>
						<span class="truncate font-medium">{pictureName}</span>
						<button
							type="button"
							class="hover:text-foreground hover:bg-accent text-muted-foreground rounded p-0.5"
							aria-label="Remove the picture"
							onclick={() => draft.usePicture(null)}
						>
							<XIcon class="size-3.5" />
						</button>
					</span>
					<div
						class="bg-muted inline-flex rounded-md p-0.5"
						role="radiogroup"
						aria-label="Picture layout"
					>
						{#each LAYOUTS as l (l.id)}
							{@const on = (o.cover.layout ?? 'full') === l.id}
							<button
								type="button"
								role="radio"
								aria-checked={on}
								class={cn(
									'rounded px-2 py-1 text-xs font-medium',
									on ? 'bg-background shadow-sm' : 'text-muted-foreground hover:text-foreground'
								)}
								onclick={() => {
									draft.options.cover.layout = l.id;
									void draft.drawCover();
								}}
							>
								{l.label}
							</button>
						{/each}
					</div>
				</div>
			</div>
			{#if dpi != null && dpi < 150}
				<p class="text-xs text-amber-700 dark:text-amber-400" data-testid="cover-picture-dpi">
					This picture prints at {dpi} dpi and may look soft. Use one at least
					{Math.ceil((300 / dpi) * 100) / 100}× larger for a sharp print.
				</p>
			{/if}
		{:else}
			<div class="flex flex-wrap gap-2">
				<Button
					variant="outline"
					size="sm"
					disabled={draft.picturing != null}
					onclick={() => picker?.click()}
				>
					{#if draft.picturing === 'upload'}<Spinner class="size-4" />{:else}<ImageUpIcon />{/if}
					Upload a picture
				</Button>
				<Button
					variant={generating ? 'secondary' : 'outline'}
					size="sm"
					aria-pressed={generating}
					disabled={draft.picturing != null}
					onclick={() => (generating = !generating)}
				>
					<NibIcon /> Generate with AI
				</Button>
				{#if draft.pictures.length > 0}
					<Select
						size="sm"
						aria-label="Use a picture from this project"
						value=""
						onchange={(e) => {
							const v = e.currentTarget.value;
							if (v) draft.usePicture(v);
						}}
					>
						<option value="">From this project…</option>
						{#each draft.pictures as path (path)}
							<option value={path}>{path}</option>
						{/each}
					</Select>
				{/if}
			</div>
			{#if generating}
				<form
					class="grid gap-2 rounded-md border p-3"
					onsubmit={(e) => {
						e.preventDefault();
						void draft.generatePicture(picturePrompt);
					}}
				>
					<Label for="cover-prompt">Describe the picture</Label>
					<Textarea
						id="cover-prompt"
						rows={2}
						bind:value={picturePrompt}
						placeholder="A misty alpine valley at dawn, soft watercolour"
					/>
					<div class="grid gap-1.5" data-testid="cover-references">
						<span class="text-muted-foreground text-xs">
							Reference pictures (optional): a style, a subject or a layout to follow.
						</span>
						<input
							bind:this={referencePicker}
							type="file"
							accept="image/png,image/jpeg,image/webp"
							class="hidden"
							aria-label="Reference picture file"
							onchange={(e) => {
								const file = e.currentTarget.files?.[0];
								if (file) void draft.uploadReference(file);
								e.currentTarget.value = '';
							}}
						/>
						<div class="flex flex-wrap items-center gap-2">
							{#each draft.references as path (path)}
								<span class="relative" data-testid="cover-reference">
									<PictureThumb {draft} {path} class="size-14" />
									<button
										type="button"
										class="bg-background hover:bg-accent absolute -top-1.5 -right-1.5 grid size-5 place-items-center rounded-full border shadow-sm"
										aria-label="Remove the reference {path}"
										onclick={() => draft.removeReference(path)}
									>
										<XIcon class="size-3" />
									</button>
								</span>
							{/each}
							{#if draft.picturing === 'reference'}
								<span class="bg-muted grid size-14 place-items-center rounded-md border">
									<Spinner class="size-4" />
								</span>
							{/if}
							{#if draft.references.length < MAX_REFERENCES}
								<Button
									type="button"
									variant="outline"
									size="sm"
									disabled={draft.picturing != null}
									onclick={() => referencePicker?.click()}
								>
									<ImageUpIcon /> Add a reference
								</Button>
								{#if draft.referencePictures.length > 0}
									<Select
										size="sm"
										aria-label="Add a reference from this project"
										value=""
										onchange={(e) => {
											const v = e.currentTarget.value;
											if (v) draft.addReference(v);
											e.currentTarget.value = '';
										}}
									>
										<option value="">From this project…</option>
										{#each draft.referencePictures as path (path)}
											<option value={path}>{path}</option>
										{/each}
									</Select>
								{/if}
							{/if}
						</div>
					</div>
					{#if draft.picturing === 'generate'}
						<div
							class="bg-muted/60 flex h-28 items-center justify-center gap-2 rounded-md border border-dashed text-sm"
							data-testid="cover-generating"
						>
							<Spinner class="size-4" /> Painting your picture…
						</div>
					{/if}
					<div class="flex items-center justify-between gap-2">
						<span class="text-muted-foreground text-xs">
							Saved in the project's images folder. Uses AI credits.
						</span>
						<Button
							type="submit"
							size="sm"
							disabled={draft.picturing != null || !picturePrompt.trim()}
						>
							{#if draft.picturing === 'generate'}<Spinner class="size-4" /> Generating…{:else}Generate{/if}
						</Button>
					</div>
				</form>
			{:else}
				<p class="text-muted-foreground text-xs">
					Optional. A PNG or JPEG of about 1800 × 2700 pixels prints sharp on the front.
				</p>
			{/if}
		{/if}
		{#if draft.pictureError}
			<p class="text-destructive text-xs" role="alert">{draft.pictureError}</p>
		{/if}
	</fieldset>
{/snippet}

<Dialog bind:open={draft.open}>
	<DialogContent
		class="flex max-h-[94dvh] flex-col gap-0 overflow-hidden p-0 sm:max-w-4xl"
		data-testid="print-dialog"
	>
		<DialogHeader class="border-b px-5 pt-5 pb-3">
			<DialogTitle>Order printed copies</DialogTitle>
			<DialogDescription>
				We print the latest PDF of this project and deliver it to your door.
			</DialogDescription>
			<nav class="mt-2 flex items-center gap-1" aria-label="Order steps">
				{#each STEPS as s, i (s.id)}
					{#if i > 0}<span class="bg-border h-px w-4 sm:w-8" aria-hidden="true"></span>{/if}
					<button
						type="button"
						class={cn(
							'flex items-center gap-1.5 rounded-full px-2 py-1 text-xs font-medium',
							draft.step === s.id
								? 'bg-primary text-primary-foreground'
								: 'text-muted-foreground hover:bg-accent'
						)}
						aria-current={draft.step === s.id ? 'step' : undefined}
						onclick={() => go(s.id)}
					>
						<span
							class={cn(
								'flex size-4 items-center justify-center rounded-full border text-[10px]',
								draft.step === s.id ? 'border-primary-foreground/50' : 'border-current/40'
							)}
						>
							{i + 1}
						</span>
						{s.label}
					</button>
				{/each}
			</nav>
		</DialogHeader>

		{#if !c}
			<div class="grid gap-3 p-5">
				{#if draft.error}
					<Alert variant="destructive"><AlertDescription>{draft.error}</AlertDescription></Alert>
				{:else}
					<Skeleton class="h-24" /><Skeleton class="h-24" />
				{/if}
			</div>
		{:else if !c.available}
			<div class="p-5">
				<Alert>
					<AlertDescription>
						Printing is not set up on this server yet. Ask the administrator to connect a print
						partner and payments.
					</AlertDescription>
				</Alert>
			</div>
		{:else}
			<div class="grid min-h-0 flex-1 overflow-y-auto md:grid-cols-[1fr_17rem] md:overflow-hidden">
				<div class="grid content-start gap-5 p-5 md:overflow-y-auto">
					{#if draft.step === 'book'}
						<fieldset class="grid gap-1.5">
							<legend class="mb-1.5 text-sm font-medium">Binding</legend>
							<div
								class="grid grid-cols-2 gap-2 lg:grid-cols-4"
								role="radiogroup"
								aria-label="Binding"
							>
								{#each c.bindings as b (b.id)}
									{@const Icon = BINDING_ICONS[b.id] ?? BookIcon}
									{@const on = o.binding === b.id}
									{@const ok = fits(b)}
									<button
										type="button"
										role="radio"
										aria-checked={on}
										class={cn(
											'hover:bg-accent/60 flex flex-col items-start gap-1 rounded-md border p-3 text-left transition-colors',
											on && 'border-primary bg-accent/40 ring-primary/30 ring-1',
											!ok && 'opacity-60'
										)}
										onclick={() => choose('binding', b.id)}
									>
										<Icon class={cn('size-5', on ? 'text-primary' : 'text-muted-foreground')} />
										<span class="text-sm leading-tight font-medium">{b.label}</span>
										<span class="text-muted-foreground text-xs leading-snug">{b.note}</span>
										<span
											class={cn('text-[11px]', ok ? 'text-muted-foreground' : 'text-destructive')}
										>
											{b.min_pages}–{b.max_pages} pages
										</span>
									</button>
								{/each}
							</div>
						</fieldset>

						<div class="grid gap-4 sm:grid-cols-2">
							<div class="grid gap-1.5">
								<Label for="print-trim">Page size</Label>
								<Select
									id="print-trim"
									value={o.trim}
									onchange={(e) => choose('trim', e.currentTarget.value)}
								>
									{#each c.trims as t (t.id)}
										<option value={t.id}>{t.label}</option>
									{/each}
								</Select>
							</div>
							<div class="grid gap-1.5">
								<Label for="print-quantity">Copies</Label>
								<div class="flex items-center gap-1">
									<Button
										variant="outline"
										size="icon"
										aria-label="One copy fewer"
										disabled={o.quantity <= 1}
										onclick={() => setQuantity(o.quantity - 1)}
									>
										<MinusIcon />
									</Button>
									<Input
										id="print-quantity"
										type="number"
										inputmode="numeric"
										min={1}
										max={c.max_quantity}
										class="w-16 text-center"
										value={o.quantity}
										onchange={(e: Event) =>
											setQuantity(Number((e.currentTarget as HTMLInputElement).value))}
									/>
									<Button
										variant="outline"
										size="icon"
										aria-label="One copy more"
										disabled={o.quantity >= c.max_quantity}
										onclick={() => setQuantity(o.quantity + 1)}
									>
										<PlusIcon />
									</Button>
								</div>
							</div>
						</div>
						{#if sizeMismatch && q}
							<Alert data-testid="print-size-warning">
								<TriangleAlertIcon />
								<AlertDescription>
									{#if pdfTrimLabel}
										Your PDF pages are {pdfTrimLabel}, not {trimLabel}. Pick {pdfTrimLabel} to print them
										as they are, or the printer scales them to fit.
									{:else}
										Your PDF pages are {inchesOf(q.page_width)} × {inchesOf(q.page_height)} in, which
										is not one of these sizes. The printer scales them to fit {trimLabel}; set the
										page size in your preamble (geometry) for an exact fit.
									{/if}
								</AlertDescription>
							</Alert>
						{/if}

						{@render choiceGrid('ink', c.inks, 'Ink')}
						{@render choiceGrid('paper', c.papers, 'Paper')}
						{@render choiceGrid('finish', c.finishes, 'Cover finish')}
					{:else if draft.step === 'cover'}
						<fieldset class="grid gap-1.5">
							<legend class="mb-1.5 text-sm font-medium">Style</legend>
							<div class="flex flex-wrap gap-2" role="radiogroup" aria-label="Cover style">
								{#each c.themes as t (t.id)}
									{@const on = o.cover.theme === t.id}
									<button
										type="button"
										role="radio"
										aria-checked={on}
										aria-label={t.label}
										title={t.label}
										class={cn(
											'flex w-20 flex-col items-center gap-1 rounded-md border p-1.5 text-xs',
											on ? 'border-primary ring-primary/30 ring-2' : 'hover:bg-accent/60'
										)}
										onclick={() => {
											draft.options.cover.theme = t.id;
											coverChanged();
										}}
									>
										<span
											class="flex h-14 w-11 flex-col justify-end rounded-sm p-1 shadow-sm"
											style="background:{t.background}"
											aria-hidden="true"
										>
											<span class="mb-1 h-1 w-7 rounded-full" style="background:{t.text}"></span>
											<span class="h-0.5 w-5 rounded-full" style="background:{t.accent}"></span>
										</span>
										{t.label}
									</button>
								{/each}
							</div>
						</fieldset>
						{@render pictureSection()}
						<div class="grid gap-3 sm:grid-cols-2">
							<div class="grid gap-1.5 sm:col-span-2">
								<Label for="print-title">Title</Label>
								<Input
									id="print-title"
									maxlength={120}
									bind:value={draft.options.cover.title}
									oninput={coverChanged}
								/>
							</div>
							<div class="grid gap-1.5">
								<Label for="print-subtitle">Subtitle</Label>
								<Input
									id="print-subtitle"
									maxlength={160}
									placeholder="Optional"
									bind:value={draft.options.cover.subtitle}
									oninput={coverChanged}
								/>
							</div>
							<div class="grid gap-1.5">
								<Label for="print-author">Author</Label>
								<Input
									id="print-author"
									maxlength={120}
									bind:value={draft.options.cover.author}
									oninput={coverChanged}
								/>
							</div>
						</div>
						<div class="grid gap-2">
							<div class="flex items-center justify-between gap-2">
								<span class="text-sm font-medium">Preview</span>
								<Button
									variant="outline"
									size="sm"
									disabled={draft.drawing || !o.cover.title.trim()}
									onclick={redraw}
								>
									<RefreshCwIcon class={cn(draft.drawing && 'animate-spin')} />
									{coverDirty ? 'Update preview' : 'Redraw'}
								</Button>
							</div>
							<p class="text-muted-foreground text-xs">
								Back, spine and front on one sheet, sized for {pageCount ?? '…'} pages. The edges are
								trimmed after printing.
							</p>
							{#if draft.drawing && !draft.cover}
								<div
									class="text-muted-foreground flex h-48 items-center justify-center gap-2 rounded-md border text-sm"
								>
									<Spinner class="size-4" /> Drawing the cover…
								</div>
							{:else if draft.coverError}
								<Alert variant="destructive">
									<AlertDescription>{draft.coverError}</AlertDescription>
								</Alert>
							{:else if draft.cover}
								<div
									class={cn(
										'relative transition-opacity',
										(draft.drawing || coverDirty) && 'opacity-60'
									)}
								>
									<PdfThumb url={draft.cover.pdf_url} label="Preview of the cover" />
								</div>
							{/if}
						</div>
					{:else}
						<div class="grid gap-3 sm:grid-cols-2">
							<div class="grid gap-1.5 sm:col-span-2">
								<Label for="ship-name">Full name</Label>
								<Input
									id="ship-name"
									autocomplete="name"
									bind:value={draft.address.name}
									onchange={() => draft.requote()}
								/>
							</div>
							<div class="grid gap-1.5 sm:col-span-2">
								<Label for="ship-street1">Address</Label>
								<Input
									id="ship-street1"
									autocomplete="address-line1"
									bind:value={draft.address.street1}
									onchange={() => draft.requote()}
								/>
								<Input
									id="ship-street2"
									aria-label="Address, second line"
									autocomplete="address-line2"
									placeholder="Apartment, suite (optional)"
									bind:value={draft.address.street2}
								/>
							</div>
							<div class="grid gap-1.5">
								<Label for="ship-city">City</Label>
								<Input
									id="ship-city"
									autocomplete="address-level2"
									bind:value={draft.address.city}
									onchange={() => draft.requote()}
								/>
							</div>
							<div class="grid gap-1.5">
								<Label for="ship-postcode">Postcode</Label>
								<Input
									id="ship-postcode"
									autocomplete="postal-code"
									bind:value={draft.address.postcode}
									onchange={() => draft.requote()}
								/>
							</div>
							<div class="grid gap-1.5">
								<Label for="ship-country">Country code</Label>
								<Input
									id="ship-country"
									autocomplete="country"
									maxlength={2}
									placeholder="FR, US, GB…"
									class="uppercase"
									bind:value={draft.address.country_code}
									onchange={() => draft.requote()}
								/>
							</div>
							<div class="grid gap-1.5">
								<Label for="ship-state">State or region</Label>
								<Input
									id="ship-state"
									autocomplete="address-level1"
									placeholder="Needed in the US, Canada…"
									bind:value={draft.address.state_code}
									onchange={() => draft.requote()}
								/>
							</div>
							<div class="grid gap-1.5">
								<Label for="ship-phone">Phone</Label>
								<Input
									id="ship-phone"
									type="tel"
									autocomplete="tel"
									bind:value={draft.address.phone_number}
									onchange={() => draft.requote()}
								/>
							</div>
							<div class="grid gap-1.5">
								<Label for="ship-email">Email</Label>
								<Input
									id="ship-email"
									type="email"
									autocomplete="email"
									bind:value={draft.address.email}
									onchange={() => draft.requote()}
								/>
							</div>
						</div>
						{@render choiceGrid('shipping', c.shipping, 'Shipping')}
					{/if}
				</div>

				<aside
					class="bg-muted/30 grid content-start gap-3 border-t p-5 md:overflow-y-auto md:border-t-0 md:border-l"
					aria-label="Order summary"
				>
					<h3 class="text-sm font-semibold">Summary</h3>
					<dl class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-xs">
						<dt class="text-muted-foreground">Format</dt>
						<dd class="text-right">{draft.binding?.label ?? o.binding}</dd>
						<dt class="text-muted-foreground">Size</dt>
						<dd class="text-right">{trimLabel}</dd>
						<dt class="text-muted-foreground">Pages</dt>
						<dd class="text-right" data-testid="print-pages">{pageCount ?? '…'}</dd>
						<dt class="text-muted-foreground">Copies</dt>
						<dd class="text-right">{o.quantity}</dd>
					</dl>
					<div class="border-t pt-3" aria-live="polite">
						{#if q}
							<dl class="grid grid-cols-[1fr_auto] gap-y-1 text-xs">
								<dt class="text-muted-foreground">Printing</dt>
								<dd class="text-right tabular-nums">{money(q.printing, currency)}</dd>
								<dt class="text-muted-foreground">Shipping</dt>
								<dd class="text-right tabular-nums">{money(q.shipping, currency)}</dd>
								{#if q.tax > 0}
									<dt class="text-muted-foreground">Tax</dt>
									<dd class="text-right tabular-nums">{money(q.tax, currency)}</dd>
								{/if}
								<dt class="text-muted-foreground">Service</dt>
								<dd class="text-right tabular-nums">{money(q.service, currency)}</dd>
							</dl>
							<div class="mt-2 flex items-baseline justify-between border-t pt-2">
								<span class="text-sm font-medium">Total</span>
								<span
									class={cn('text-lg font-semibold tabular-nums', draft.quoting && 'opacity-50')}
									data-testid="print-total"
								>
									{money(q.total, currency)}
								</span>
							</div>
						{:else if draft.quoting}
							<div class="text-muted-foreground flex items-center gap-2 text-xs">
								<Spinner class="size-3.5" /> Pricing…
							</div>
						{:else if draft.quoteError}
							<p class="text-destructive text-xs" data-testid="print-quote-error">
								{draft.quoteError}
							</p>
						{:else}
							<p class="text-muted-foreground text-xs">
								The price, with shipping, shows once the delivery address is filled in.
							</p>
						{/if}
					</div>
					{#if sizeMismatch && q && draft.step !== 'book'}
						<p class="text-xs text-amber-700 dark:text-amber-400" data-testid="print-size-note">
							Your PDF pages are {pdfTrimLabel ??
								`${inchesOf(q.page_width)} × ${inchesOf(q.page_height)} in`}, not
							{trimLabel}.
							{#if q.pdf_trim}
								{@const fit = q.pdf_trim}
								<button
									type="button"
									class="font-medium underline underline-offset-2"
									onclick={() => choose('trim', fit)}
								>
									Print at {pdfTrimLabel}
								</button>
							{:else}
								They are scaled to fit.
							{/if}
						</p>
					{/if}
					{#if draft.error}
						<Alert variant="destructive"><AlertDescription>{draft.error}</AlertDescription></Alert>
					{/if}
					<div class="mt-1 grid gap-2">
						{#if nextStep}
							<Button onclick={() => go(nextStep.id)}>
								Continue to {nextStep.label.toLowerCase()}
							</Button>
						{:else}
							<Button
								disabled={!q || draft.quoting || draft.ordering || !o.cover.title.trim()}
								onclick={() => draft.pay()}
							>
								{#if draft.ordering}<Spinner class="size-4" />{:else}<LockIcon />{/if}
								Pay {q ? money(q.total, currency) : ''}
							</Button>
							<p class="text-muted-foreground text-center text-[11px]">
								Secure payment by Stripe. You can cancel for a full refund until printing starts.
							</p>
						{/if}
						{#if prevStep}
							<Button variant="ghost" size="sm" onclick={() => go(prevStep.id)}>Back</Button>
						{/if}
					</div>
				</aside>
			</div>
		{/if}
	</DialogContent>
</Dialog>
