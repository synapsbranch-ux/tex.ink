<script lang="ts">
	import { getDocument, GlobalWorkerOptions } from 'pdfjs-dist';
	import workerUrl from 'pdfjs-dist/build/pdf.worker.min.mjs?url';

	GlobalWorkerOptions.workerSrc = workerUrl;

	// The first page of a PDF, drawn to fit its box (a figure preview).

	let { url, label }: { url: string; label: string } = $props();
	let canvas = $state<HTMLCanvasElement | null>(null);
	let box = $state<HTMLDivElement | null>(null);
	let failed = $state(false);

	$effect(() => {
		const target = canvas;
		const container = box;
		if (!target || !container) return;
		let cancelled = false;
		const task = getDocument({ url });
		failed = false;
		void (async () => {
			try {
				const doc = await task.promise;
				const page = await doc.getPage(1);
				if (cancelled) return;
				const base = page.getViewport({ scale: 1 });
				const fit = Math.min(
					(container.clientWidth - 16) / base.width,
					Math.max(1, 320 / base.height),
					3
				);
				const ratio = window.devicePixelRatio || 1;
				const viewport = page.getViewport({ scale: fit * ratio });
				target.width = Math.floor(viewport.width);
				target.height = Math.floor(viewport.height);
				target.style.width = `${Math.floor(viewport.width / ratio)}px`;
				target.style.height = `${Math.floor(viewport.height / ratio)}px`;
				await page.render({ canvas: target, viewport }).promise;
			} catch {
				if (!cancelled) failed = true;
			}
		})();
		return () => {
			cancelled = true;
			void task.destroy();
		};
	});
</script>

<div
	bind:this={box}
	class="flex max-h-96 min-h-32 items-center justify-center overflow-auto rounded-md border bg-white p-2"
>
	{#if failed}
		<p class="text-muted-foreground text-sm">The preview could not be shown.</p>
	{:else}
		<canvas bind:this={canvas} aria-label={label} data-testid="figure-preview"></canvas>
	{/if}
</div>
