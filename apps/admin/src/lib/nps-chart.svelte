<script lang="ts">
	import { Button } from '@texink/ui';

	import { npsOf } from './crm.ts';

	interface Month {
		month: string;
		responses: number;
		promoters: number;
		detractors: number;
	}

	let { months }: { months: Month[] } = $props();

	const W = 640;
	const H = 200;
	const PAD = { top: 12, right: 8, bottom: 24, left: 40 };
	const plotW = W - PAD.left - PAD.right;
	const plotH = H - PAD.top - PAD.bottom;
	const id = $props.id();

	let hover = $state<number | null>(null);
	let showTable = $state(false);

	const points = $derived(months.map((m) => ({ ...m, nps: npsOf(m) })));
	const slot = $derived(plotW / Math.max(points.length, 1));
	const barW = $derived(Math.max(2, Math.min(24, slot - 2)));
	// NPS runs from -100 to 100; zero sits in the middle.
	const y = (v: number) => PAD.top + plotH / 2 - (v / 100) * (plotH / 2);
	const x = (i: number) => PAD.left + slot * i + slot / 2;

	/** A bar from zero with a 4px rounded data end, square on the zero line. */
	function bar(i: number, v: number): string {
		const zero = y(0);
		const end = y(v);
		const h = Math.abs(zero - end);
		if (h < 0.5) return '';
		const r = Math.min(4, h, barW / 2);
		const l = x(i) - barW / 2;
		const rt = l + barW;
		if (v > 0)
			return `M${l},${zero}V${end + r}Q${l},${end} ${l + r},${end}H${rt - r}Q${rt},${end} ${rt},${end + r}V${zero}Z`;
		return `M${l},${zero}V${end - r}Q${l},${end} ${l + r},${end}H${rt - r}Q${rt},${end} ${rt},${end - r}V${zero}Z`;
	}

	const label = (month: string) =>
		new Date(`${month.slice(0, 7)}-01T00:00:00Z`).toLocaleDateString('en-GB', {
			month: 'short',
			year: '2-digit',
			timeZone: 'UTC'
		});
	const signed = (v: number) => (v > 0 ? `+${v}` : String(v));

	function pick(event: PointerEvent) {
		const svg = event.currentTarget as SVGSVGElement;
		const box = svg.getBoundingClientRect();
		const px = ((event.clientX - box.left) / box.width) * W;
		const i = Math.floor((px - PAD.left) / slot);
		hover = i >= 0 && i < points.length ? i : null;
	}
</script>

<!-- Monthly NPS: above zero in the series blue, below in the diverging orange. -->
<section class="bg-card rounded-lg border p-4" aria-labelledby="{id}-title">
	<div class="flex items-start justify-between gap-2">
		<div>
			<h2 id="{id}-title" class="text-sm font-medium">NPS by month</h2>
			<p class="text-muted-foreground text-xs">Promoters minus detractors, from −100 to +100</p>
		</div>
		<Button
			variant="ghost"
			size="sm"
			class="text-muted-foreground h-7 text-xs"
			aria-pressed={showTable}
			onclick={() => (showTable = !showTable)}
		>
			{showTable ? 'Chart' : 'Table'}
		</Button>
	</div>
	{#if showTable}
		<table class="mt-3 w-full text-xs">
			<thead>
				<tr class="text-muted-foreground">
					<th class="py-1 text-left font-medium">Month</th>
					<th class="py-1 text-right font-medium">NPS</th>
					<th class="py-1 text-right font-medium">Answers</th>
				</tr>
			</thead>
			<tbody>
				{#each points.toReversed() as p (p.month)}
					<tr class="border-t">
						<td class="py-1">{label(p.month)}</td>
						<td class="py-1 text-right tabular-nums">{p.nps === null ? '–' : signed(p.nps)}</td>
						<td class="py-1 text-right tabular-nums">{p.responses}</td>
					</tr>
				{/each}
			</tbody>
		</table>
	{:else}
		<div class="relative mt-2">
			<svg
				viewBox="0 0 {W} {H}"
				class="block h-auto w-full touch-pan-y select-none"
				role="img"
				aria-label="NPS by month, {points.length} months"
				onpointermove={pick}
				onpointerdown={pick}
				onpointerleave={() => (hover = null)}
			>
				{#each [100, 0, -100] as t (t)}
					<line
						x1={PAD.left}
						x2={W - PAD.right}
						y1={y(t)}
						y2={y(t)}
						class={t === 0 ? 'stroke-muted-foreground/50' : 'stroke-border'}
						stroke-width="1"
					/>
					<text
						x={PAD.left - 6}
						y={y(t)}
						dy="0.32em"
						text-anchor="end"
						class="fill-muted-foreground text-[11px] tabular-nums"
					>
						{signed(t)}
					</text>
				{/each}
				{#each points as p, i (p.month)}
					{#if i % 2 === (points.length - 1) % 2}
						<text x={x(i)} y={H - 6} text-anchor="middle" class="fill-muted-foreground text-[11px]">
							{label(p.month)}
						</text>
					{/if}
					{#if p.nps !== null}
						<path
							d={bar(i, p.nps)}
							fill={p.nps >= 0 ? 'var(--chart-1)' : 'var(--chart-2)'}
							opacity={hover === null || hover === i ? 1 : 0.55}
						/>
					{/if}
				{/each}
			</svg>
			{#if hover !== null && points[hover]}
				{@const p = points[hover]!}
				<div
					class="bg-popover text-popover-foreground pointer-events-none absolute top-0 z-10 rounded-md border px-2 py-1 text-xs shadow-sm"
					style="left: {Math.min(
						80,
						Math.max(4, (x(hover) / W) * 100)
					)}%; transform: translateX(-50%);"
					role="status"
				>
					<div class="font-semibold tabular-nums">
						{p.nps === null ? 'No answers' : `NPS ${signed(p.nps)}`}
					</div>
					<div class="text-muted-foreground">
						{label(p.month)} · {p.responses} answers, {p.promoters} promoters, {p.detractors} detractors
					</div>
				</div>
			{/if}
		</div>
	{/if}
</section>
