<script lang="ts">
	import { Button } from '@texink/ui';

	import { formatCompact } from './format.ts';

	interface Point {
		/** `YYYY-MM-DD`. */
		day: string;
		value: number | null;
	}

	interface Props {
		title: string;
		/** What one value is, for the tooltip and the table: `sign-ups`. */
		unit: string;
		points: Point[];
		/** Formats a value for the tooltip, the table and the axis. */
		format?: (value: number) => string;
		/** Draws a line instead of columns (levels such as stored bytes). */
		line?: boolean;
		/** Points are months (`day` is then `YYYY-MM`). */
		monthly?: boolean;
	}

	let {
		title,
		unit,
		points,
		format = formatCompact,
		line = false,
		monthly = false
	}: Props = $props();

	const W = 640;
	const H = 200;
	const PAD = { top: 12, right: 8, bottom: 24, left: 48 };
	const plotW = W - PAD.left - PAD.right;
	const plotH = H - PAD.top - PAD.bottom;

	let hover = $state<number | null>(null);
	let showTable = $state(false);
	const id = $props.id();

	const values = $derived(points.map((p) => p.value ?? 0));
	/** A clean top for the axis: 1, 2 or 5 times a power of ten. */
	const top = $derived.by(() => {
		const max = Math.max(...values, 0);
		if (max <= 0) return 1;
		const power = 10 ** Math.floor(Math.log10(max));
		for (const step of [1, 2, 5, 10]) if (step * power >= max) return step * power;
		return 10 * power;
	});
	const ticks = $derived([0, top / 2, top]);
	const slot = $derived(plotW / Math.max(points.length, 1));
	const barW = $derived(Math.max(2, Math.min(24, slot - 2)));
	const y = (v: number) => PAD.top + plotH - (v / top) * plotH;
	const x = (i: number) => PAD.left + slot * i + slot / 2;

	/** A column with a 4px rounded data end, square on the baseline. */
	function column(i: number, v: number): string {
		const h = (v / top) * plotH;
		if (h <= 0) return '';
		const r = Math.min(4, h, barW / 2);
		const left = x(i) - barW / 2;
		const right = left + barW;
		const base = PAD.top + plotH;
		const t = base - h;
		return `M${left},${base}V${t + r}Q${left},${t} ${left + r},${t}H${right - r}Q${right},${t} ${right},${t + r}V${base}Z`;
	}

	const path = $derived(
		points
			.map((p, i) => (p.value === null ? null : `${x(i)},${y(p.value)}`))
			.filter((p): p is string => p !== null)
			.map((p, i) => `${i === 0 ? 'M' : 'L'}${p}`)
			.join('')
	);

	/** Axis labels: about six, always including the last day. */
	const every = $derived(Math.max(1, Math.ceil(points.length / 6)));
	function shortDay(day: string): string {
		if (monthly)
			return new Date(`${day}-01T00:00:00Z`).toLocaleDateString('en-GB', {
				month: 'short',
				year: '2-digit',
				timeZone: 'UTC'
			});
		return new Date(`${day}T00:00:00Z`).toLocaleDateString('en-GB', {
			day: 'numeric',
			month: 'short',
			timeZone: 'UTC'
		});
	}
	const total = $derived(values.reduce((a, b) => a + b, 0));
	const latest = $derived(points.at(-1)?.value ?? null);

	function pick(event: PointerEvent) {
		const svg = event.currentTarget as SVGSVGElement;
		const box = svg.getBoundingClientRect();
		const px = ((event.clientX - box.left) / box.width) * W;
		const i = Math.floor((px - PAD.left) / slot);
		hover = i >= 0 && i < points.length ? i : null;
	}
</script>

<section class="bg-card rounded-lg border p-4" aria-labelledby="{id}-title">
	<div class="flex items-start justify-between gap-2">
		<div>
			<h2 id="{id}-title" class="text-sm font-medium">{title}</h2>
			<p class="text-muted-foreground text-xs tabular-nums">
				{#if line}
					Latest {latest === null ? '–' : format(latest)}
				{:else}
					{format(total)} over {points.length} {monthly ? 'months' : 'days'}
				{/if}
			</p>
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
		<div class="mt-3 max-h-56 overflow-y-auto">
			<table class="w-full text-xs">
				<thead>
					<tr>
						<th class="text-muted-foreground py-1 text-left font-medium">
							{monthly ? 'Month' : 'Day'}
						</th><th class="text-muted-foreground py-1 text-right font-medium">
							{unit}
						</th>
					</tr>
				</thead>
				<tbody>
					{#each points.toReversed() as p (p.day)}
						<tr class="border-t">
							<td class="py-1">{monthly ? shortDay(p.day) : p.day}</td><td
								class="py-1 text-right tabular-nums"
							>
								{p.value === null ? '–' : format(p.value)}
							</td>
						</tr>
					{/each}
				</tbody>
			</table>
		</div>
	{:else}
		<div class="relative mt-2">
			<svg
				viewBox="0 0 {W} {H}"
				class="block h-auto w-full touch-pan-y select-none"
				role="img"
				aria-label="{title}, {points.length} {monthly ? 'months' : 'days'}"
				onpointermove={pick}
				onpointerdown={pick}
				onpointerleave={() => (hover = null)}
			>
				{#each ticks as t (t)}
					<line
						x1={PAD.left}
						x2={W - PAD.right}
						y1={y(t)}
						y2={y(t)}
						class="stroke-border"
						stroke-width="1"
					/>
					<text
						x={PAD.left - 6}
						y={y(t)}
						dy="0.32em"
						text-anchor="end"
						class="fill-muted-foreground text-[11px] tabular-nums"
					>
						{format(t)}
					</text>
				{/each}
				{#each points as p, i (p.day)}
					{#if i % every === (points.length - 1) % every}
						<text x={x(i)} y={H - 6} text-anchor="middle" class="fill-muted-foreground text-[11px]">
							{shortDay(p.day)}
						</text>
					{/if}
				{/each}
				{#if hover !== null}
					<line
						x1={x(hover)}
						x2={x(hover)}
						y1={PAD.top}
						y2={PAD.top + plotH}
						class="stroke-muted-foreground/40"
						stroke-width="1"
					/>
				{/if}
				{#if line}
					<path
						d={path}
						fill="none"
						stroke="var(--chart-1)"
						stroke-width="2"
						stroke-linejoin="round"
						stroke-linecap="round"
					/>
					{#if hover !== null && points[hover]?.value !== null}
						<circle
							cx={x(hover)}
							cy={y(points[hover]?.value ?? 0)}
							r="4"
							fill="var(--chart-1)"
							class="stroke-card"
							stroke-width="2"
						/>
					{/if}
				{:else}
					{#each points as p, i (p.day)}
						<path
							d={column(i, p.value ?? 0)}
							fill="var(--chart-1)"
							opacity={hover === null || hover === i ? 1 : 0.55}
						/>
					{/each}
				{/if}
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
					<div class="font-semibold tabular-nums">{p.value === null ? '–' : format(p.value)}</div>
					<div class="text-muted-foreground">{unit}, {shortDay(p.day)}</div>
				</div>
			{/if}
		</div>
	{/if}
</section>
