<script lang="ts">
	import MinusIcon from '@lucide/svelte/icons/minus';
	import PlusIcon from '@lucide/svelte/icons/plus';
	import DownloadIcon from '@lucide/svelte/icons/download';
	import type { Schema } from '@texink/api-client';
	import { Button } from '@texink/ui';
	import {
		getDocument,
		GlobalWorkerOptions,
		type PDFDocumentLoadingTask,
		type PDFPageProxy
	} from 'pdfjs-dist';
	import workerUrl from 'pdfjs-dist/build/pdf.worker.min.mjs?url';
	import { onDestroy, tick } from 'svelte';

	GlobalWorkerOptions.workerSrc = workerUrl;

	interface Props {
		url: string | null;
		/** Boxes to highlight (forward SyncTeX), in PDF points from the page's top-left. */
		highlight: Schema<'Rect'>[];
		/** Double-click: page (1-based) and PDF points from the top-left. */
		onjump?: (page: number, x: number, y: number) => void;
	}

	let { url, highlight, onjump }: Props = $props();

	interface PageView {
		number: number;
		width: number;
		height: number;
		page: PDFPageProxy;
	}

	let scroller: HTMLDivElement;
	let pdf: PDFDocumentLoadingTask | null = null;
	let pages = $state<PageView[]>([]);
	let zoom = $state<'fit' | number>('fit');
	let containerWidth = $state(600);
	let error = $state<string | null>(null);
	let loading = $state(false);
	let loadSeq = 0;
	// A render cache, not UI state.
	// eslint-disable-next-line svelte/prefer-svelte-reactivity
	const rendered = new Map<number, { scale: number; canvas: HTMLCanvasElement }>();

	const scale = $derived.by(() => {
		if (zoom !== 'fit') return zoom;
		if (pages.length === 0) return 1;
		const widest = Math.max(...pages.map((p) => p.width), 1);
		return Math.max(0.25, (containerWidth - 32) / widest);
	});

	async function load(src: string) {
		const seq = ++loadSeq;
		loading = true;
		error = null;
		try {
			// Keep the scroll position across rebuilds of the same document.
			const top = scroller?.scrollTop ?? 0;
			const task = getDocument({ url: src });
			const doc = await task.promise;
			if (seq !== loadSeq) {
				void task.destroy();
				return;
			}
			const list: PageView[] = [];
			for (let n = 1; n <= doc.numPages; n++) {
				const page = await doc.getPage(n);
				const vp = page.getViewport({ scale: 1 });
				list.push({ number: n, width: vp.width, height: vp.height, page });
			}
			const old = pdf;
			pdf = task;
			rendered.clear();
			pages = list;
			void old?.destroy();
			await tick();
			if (scroller) scroller.scrollTop = top;
			renderVisible();
		} catch (e) {
			if (seq === loadSeq) error = e instanceof Error ? e.message : String(e);
		} finally {
			if (seq === loadSeq) loading = false;
		}
	}

	$effect(() => {
		if (url) void load(url);
		else {
			pages = [];
			pdf = null;
		}
	});

	async function renderPage(view: PageView, holder: HTMLElement) {
		const s = scale;
		const done = rendered.get(view.number);
		if (done && done.scale === s) return;
		const ratio = window.devicePixelRatio || 1;
		const viewport = view.page.getViewport({ scale: s * ratio });
		const canvas = document.createElement('canvas');
		canvas.width = Math.floor(viewport.width);
		canvas.height = Math.floor(viewport.height);
		canvas.style.width = `${view.width * s}px`;
		canvas.style.height = `${view.height * s}px`;
		rendered.set(view.number, { scale: s, canvas });
		try {
			await view.page.render({ canvas, viewport }).promise;
		} catch {
			rendered.delete(view.number);
			return;
		}
		if (rendered.get(view.number)?.canvas !== canvas) return;
		holder.querySelector('canvas')?.remove();
		holder.prepend(canvas);
	}

	function renderVisible() {
		if (!scroller) return;
		const box = scroller.getBoundingClientRect();
		for (const holder of scroller.querySelectorAll<HTMLElement>('[data-page]')) {
			const r = holder.getBoundingClientRect();
			// Render pages on screen and one screen around it.
			if (r.bottom < box.top - box.height || r.top > box.bottom + box.height) continue;
			const view = pages[Number(holder.dataset.page) - 1];
			if (view) void renderPage(view, holder);
		}
	}

	$effect(() => {
		void scale;
		void pages.length;
		tick().then(renderVisible);
	});

	$effect(() => {
		const observer = new ResizeObserver(([entry]) => {
			if (entry) containerWidth = entry.contentRect.width;
		});
		observer.observe(scroller);
		return () => observer.disconnect();
	});

	// Scroll the first highlighted box into view.
	$effect(() => {
		const first = highlight[0];
		if (!first || !scroller) return;
		tick().then(() => {
			const holder = scroller.querySelector<HTMLElement>(`[data-page="${first.page}"]`);
			if (!holder) return;
			const top = holder.offsetTop + first.y * scale - scroller.clientHeight / 3;
			scroller.scrollTo({ top, behavior: 'smooth' });
		});
	});

	function onDoubleClick(event: MouseEvent, view: PageView) {
		const r = (event.currentTarget as HTMLElement).getBoundingClientRect();
		onjump?.(view.number, (event.clientX - r.left) / scale, (event.clientY - r.top) / scale);
	}

	function setZoom(next: number) {
		zoom = Math.min(4, Math.max(0.25, Math.round(next * 100) / 100));
	}

	onDestroy(() => {
		loadSeq++;
		void pdf?.destroy();
	});
</script>

<div class="flex h-full min-h-0 flex-col">
	<div class="flex h-11 shrink-0 items-center gap-0.5 border-b px-2 text-sm">
		<Button
			variant="ghost"
			size="icon-sm"
			aria-label="Zoom out"
			onclick={() => setZoom(scale - 0.1)}
		>
			<MinusIcon />
		</Button>
		<button
			disabled={pages.length === 0}
			class="hover:bg-accent h-8 min-w-14 rounded-md px-1.5 text-xs font-medium tabular-nums"
			title="Fit width"
			onclick={() => (zoom = 'fit')}
		>
			{Math.round(scale * 100)}%
		</button>
		<Button
			variant="ghost"
			size="icon-sm"
			aria-label="Zoom in"
			onclick={() => setZoom(scale + 0.1)}
		>
			<PlusIcon />
		</Button>
		<span class="text-muted-foreground ml-2 text-xs">
			{#if pages.length}{pages.length} page{pages.length === 1 ? '' : 's'}{/if}
		</span>
		{#if url}
			<Button
				variant="ghost"
				size="icon-sm"
				class="ml-auto"
				href={url}
				download="output.pdf"
				aria-label="Download PDF"
			>
				<DownloadIcon />
			</Button>
		{/if}
	</div>
	<div
		class="bg-muted/40 relative min-h-0 flex-1 overflow-auto"
		bind:this={scroller}
		onscroll={renderVisible}
		data-testid="pdf-viewer"
	>
		{#if error}
			<p class="text-destructive p-4 text-sm">The PDF could not be shown: {error}</p>
		{:else if !url}
			<p class="text-muted-foreground p-4 text-sm">Compile the project to see the PDF here.</p>
		{/if}
		<div class="flex flex-col items-center gap-4 p-4">
			{#each pages as view (view.number)}
				<!-- svelte-ignore a11y_no_static_element_interactions -->
				<div
					class="relative bg-white shadow"
					style:width="{view.width * scale}px"
					style:height="{view.height * scale}px"
					data-page={view.number}
					ondblclick={(e) => onDoubleClick(e, view)}
				>
					{#each highlight.filter((h) => h.page === view.number) as h, i (i)}
						<div
							class="pointer-events-none absolute rounded-sm bg-yellow-300/40 ring-1 ring-yellow-500"
							style:left="{h.x * scale}px"
							style:top="{h.y * scale}px"
							style:width="{Math.max(h.width, 2) * scale}px"
							style:height="{Math.max(h.height, 2) * scale}px"
							data-testid="pdf-highlight"
						></div>
					{/each}
				</div>
			{/each}
		</div>
		{#if loading && pages.length === 0}
			<p class="text-muted-foreground p-4 text-sm">Loading the PDF…</p>
		{/if}
	</div>
</div>
