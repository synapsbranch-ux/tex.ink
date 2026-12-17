<script lang="ts">
	interface Day {
		day: string;
		uptime?: number | null;
		incident?: string | null;
	}

	interface Props {
		name: string;
		/** `operational`, `degraded`, `outage` or `maintenance`. */
		status: string;
		statusLabel: string;
		uptime?: number | null;
		days: Day[];
	}

	let { name, status, statusLabel, uptime, days }: Props = $props();

	/** A day's state: the worst of its incidents and its checks. */
	function dayState(d: Day): 'none' | 'ok' | 'minor' | 'major' | 'maintenance' {
		if (d.incident === 'major') return 'major';
		if (d.incident === 'minor') return 'minor';
		if (d.uptime != null && d.uptime < 0.95) return 'major';
		if (d.uptime != null && d.uptime < 0.99) return 'minor';
		if (d.incident === 'maintenance') return 'maintenance';
		return d.uptime == null ? 'none' : 'ok';
	}

	const COLOR = {
		none: 'var(--muted)',
		ok: 'var(--success)',
		minor: 'var(--warning)',
		major: 'var(--destructive)',
		maintenance: 'var(--primary)'
	} as const;

	const WORDS = {
		none: 'no data',
		ok: 'no problem',
		minor: 'partial disruption',
		major: 'outage',
		maintenance: 'maintenance'
	} as const;

	const TONE: Record<string, string> = {
		operational: 'text-success',
		degraded: 'text-warning',
		outage: 'text-destructive',
		maintenance: 'text-primary'
	};

	const pct = (v: number) => `${(v * 100).toFixed(v >= 0.9995 ? 0 : 2)}%`;
	let hover = $state<number | null>(null);
	const shown = $derived(hover === null ? null : days[hover]);
</script>

<div class="grid gap-2">
	<div class="flex items-baseline justify-between gap-3 text-sm">
		<span class="font-medium">{name}</span>
		<span class="{TONE[status] ?? ''} text-xs font-medium">{statusLabel}</span>
	</div>
	<!-- One bar a day, oldest first; 2px gaps keep neighbours apart. -->
	<div
		class="flex h-8 items-stretch gap-[2px]"
		role="img"
		aria-label="{name}: {uptime != null ? pct(uptime) : 'no'} uptime over {days.length} days"
	>
		{#each days as d, i (d.day)}
			{@const s = dayState(d)}
			<span
				class="min-w-[2px] flex-1 rounded-[2px] {hover === i ? 'opacity-70' : ''}"
				style="background: {COLOR[s]}"
				title="{d.day}: {WORDS[s]}{d.uptime != null ? ` · ${pct(d.uptime)} of checks passed` : ''}"
				onmouseenter={() => (hover = i)}
				onmouseleave={() => (hover = null)}
				role="presentation"
			></span>
		{/each}
	</div>
	<div class="text-muted-foreground flex justify-between gap-2 text-xs">
		<span>{days.length} days ago</span>
		<span>
			{#if shown}{shown.day} · {WORDS[dayState(shown)]}{shown.uptime != null
					? ` · ${pct(shown.uptime)}`
					: ''}{:else}{uptime != null ? `${pct(uptime)} uptime` : 'No checks yet'}{/if}
		</span>
		<span>Today</span>
	</div>
</div>
