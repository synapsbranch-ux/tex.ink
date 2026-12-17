<script lang="ts">
	import type { Schema } from '@texink/api-client';
	import { Button } from '@texink/ui';

	import { formatMoney, formatMonth, formatSignedMoney } from './money.ts';

	interface Props {
		months: Schema<'MrrMonth'>[];
		currency: string;
	}

	let { months, currency }: Props = $props();

	const W = 640;
	const H = 220;
	const PAD = { top: 12, right: 8, bottom: 24, left: 56 };
	const plotW = W - PAD.left - PAD.right;
	const plotH = H - PAD.top - PAD.bottom;
	const id = $props.id();

	let hover = $state<number | null>(null);
	let showTable = $state(false);

	const gained = (m: Schema<'MrrMonth'>) => m.new + m.expansion + m.reactivation;
	const lost = (m: Schema<'MrrMonth'>) => -(m.contraction + m.churn);

	/** One scale for both sides, a clean 1/2/5 step. */
	const top = $derived.by(() => {
		const max = Math.max(...months.map((m) => Math.max(gained(m), lost(m))), 0);
		if (max <= 0) return 100;
		const power = 10 ** Math.floor(Math.log10(max));
		for (const step of [1, 2, 5, 10]) if (step * power >= max) return step * power;
		return 10 * power;
	});
	const zero = PAD.top + plotH / 2;
	const scale = (v: number) => (v / top) * (plotH / 2);
	const slot = $derived(plotW / Math.max(months.length, 1));
	const barW = $derived(Math.max(4, Math.min(28, slot - 6)));
	const x = (i: number) => PAD.left + slot * i + slot / 2;

	/** A column from the zero line, rounded at its data end only. */
	function column(i: number, v: number, up: boolean): string {
		const h = scale(v);
		if (h <= 0.5) return '';
		const r = Math.min(4, h, barW / 2);
		const left = x(i) - barW / 2;
		const right = left + barW;
		// 1px from the zero line on each side: a 2px gap between gains and losses.
		const base = up ? zero - 1 : zero + 1;
		if (up) {
			const t = base - h;
			return `M${left},${base}V${t + r}Q${left},${t} ${left + r},${t}H${right - r}Q${right},${t} ${right},${t + r}V${base}Z`;
		}
		const b = base + h;
		return `M${left},${base}V${b - r}Q${left},${b} ${left + r},${b}H${right - r}Q${right},${b} ${right},${b - r}V${base}Z`;
	}

	const every = $derived(Math.max(1, Math.ceil(months.length / 6)));

	function pick(event: PointerEvent) {
		const svg = event.currentTarget as SVGSVGElement;
		const box = svg.getBoundingClientRect();
		const px = ((event.clientX - box.left) / box.width) * W;
		const i = Math.floor((px - PAD.left) / slot);
		hover = i >= 0 && i < months.length ? i : null;
	}

	const short = (v: number) => formatMoney(v, currency, true);
</script>

<section class="bg-card rounded-lg border p-4" aria-labelledby="{id}-title">
	<div class="flex items-start justify-between gap-2">
		<div>
			<h2 id="{id}-title" class="text-sm font-medium">MRR movements</h2>
			<div class="text-muted-foreground mt-1 flex flex-wrap gap-x-4 gap-y-1 text-xs">
				<span class="inline-flex items-center gap-1.5">
					<span class="size-2.5 rounded-sm" style="background: var(--chart-1)"></span>Gained (new,
					upgrades, returns)
				</span>
				<span class="inline-flex items-center gap-1.5">
					<span class="size-2.5 rounded-sm" style="background: var(--chart-2)"></span>Lost
					(downgrades, churn)
				</span>
			</div>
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
		<div class="mt-3 max-h-64 overflow-auto">
			<table class="w-full min-w-[32rem] text-xs">
				<thead>
					<tr class="text-muted-foreground">
						<th class="py-1 text-left font-medium">Month</th>
						<th class="py-1 text-right font-medium">New</th>
						<th class="py-1 text-right font-medium">Upgrades</th>
						<th class="py-1 text-right font-medium">Returns</th>
						<th class="py-1 text-right font-medium">Downgrades</th>
						<th class="py-1 text-right font-medium">Churn</th>
						<th class="py-1 text-right font-medium">Net</th>
					</tr>
				</thead>
				<tbody>
					{#each months.toReversed() as m (m.month)}
						<tr class="border-t tabular-nums">
							<td class="py-1">{formatMonth(m.month)}</td>
							<td class="py-1 text-right">{formatMoney(m.new, currency)}</td>
							<td class="py-1 text-right">{formatMoney(m.expansion, currency)}</td>
							<td class="py-1 text-right">{formatMoney(m.reactivation, currency)}</td>
							<td class="py-1 text-right">{formatMoney(m.contraction, currency)}</td>
							<td class="py-1 text-right">{formatMoney(m.churn, currency)}</td>
							<td class="py-1 text-right font-medium">
								{formatSignedMoney(gained(m) - lost(m), currency)}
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
				aria-label="MRR gained and lost per month, {months.length} months"
				onpointermove={pick}
				onpointerdown={pick}
				onpointerleave={() => (hover = null)}
			>
				{#each [top, 0, -top] as t (t)}
					<line
						x1={PAD.left}
						x2={W - PAD.right}
						y1={zero - scale(t)}
						y2={zero - scale(t)}
						class={t === 0 ? 'stroke-muted-foreground/50' : 'stroke-border'}
						stroke-width="1"
					/>
					<text
						x={PAD.left - 6}
						y={zero - scale(t)}
						dy="0.32em"
						text-anchor="end"
						class="fill-muted-foreground text-[11px] tabular-nums"
					>
						{t === 0 ? '0' : t > 0 ? `+${short(t)}` : `−${short(-t)}`}
					</text>
				{/each}
				{#each months as m, i (m.month)}
					{#if i % every === (months.length - 1) % every}
						<text x={x(i)} y={H - 6} text-anchor="middle" class="fill-muted-foreground text-[11px]">
							{formatMonth(m.month, true)}
						</text>
					{/if}
					<path
						d={column(i, gained(m), true)}
						fill="var(--chart-1)"
						opacity={hover === null || hover === i ? 1 : 0.55}
					/>
					<path
						d={column(i, lost(m), false)}
						fill="var(--chart-2)"
						opacity={hover === null || hover === i ? 1 : 0.55}
					/>
				{/each}
			</svg>
			{#if hover !== null && months[hover]}
				{@const m = months[hover]!}
				<div
					class="bg-popover text-popover-foreground pointer-events-none absolute top-0 z-10 min-w-44 rounded-md border px-2.5 py-1.5 text-xs shadow-sm"
					style="left: {Math.min(
						78,
						Math.max(14, (x(hover) / W) * 100)
					)}%; transform: translateX(-50%);"
					role="status"
				>
					<div class="mb-1 font-semibold">{formatMonth(m.month)}</div>
					<dl class="grid grid-cols-[1fr_auto] gap-x-3 tabular-nums">
						<dt class="text-muted-foreground">New</dt>
						<dd class="text-right">{formatMoney(m.new, currency)}</dd>
						<dt class="text-muted-foreground">Upgrades</dt>
						<dd class="text-right">{formatMoney(m.expansion, currency)}</dd>
						<dt class="text-muted-foreground">Returns</dt>
						<dd class="text-right">{formatMoney(m.reactivation, currency)}</dd>
						<dt class="text-muted-foreground">Downgrades</dt>
						<dd class="text-right">{formatMoney(m.contraction, currency)}</dd>
						<dt class="text-muted-foreground">Churn</dt>
						<dd class="text-right">{formatMoney(m.churn, currency)}</dd>
						<dt class="font-medium">Net</dt>
						<dd class="text-right font-medium">
							{formatSignedMoney(gained(m) - lost(m), currency)}
						</dd>
					</dl>
				</div>
			{/if}
		</div>
	{/if}
</section>
