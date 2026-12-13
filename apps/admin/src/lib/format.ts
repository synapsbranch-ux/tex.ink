const UNITS = ['B', 'KB', 'MB', 'GB', 'TB'] as const;

/** `1536` → `1.5 KB`. Uses powers of 1024, like the plan limits. */
export function formatBytes(bytes: number): string {
	let value = bytes;
	let unit = 0;
	while (value >= 1024 && unit < UNITS.length - 1) {
		value /= 1024;
		unit += 1;
	}
	const digits = unit === 0 || value >= 10 ? 0 : 1;
	return `${value.toFixed(digits)} ${UNITS[unit]}`;
}

const RELATIVE = new Intl.RelativeTimeFormat('en', { numeric: 'auto' });
const STEPS: [Intl.RelativeTimeFormatUnit, number][] = [
	['second', 60],
	['minute', 60],
	['hour', 24],
	['day', 7],
	['week', 4.35],
	['month', 12],
	['year', Number.POSITIVE_INFINITY]
];

/** `2 hours ago`, `yesterday`, `in 3 days`. */
export function formatRelative(iso: string, now: number = Date.now()): string {
	let value = (new Date(iso).getTime() - now) / 1000;
	for (const [unit, size] of STEPS) {
		if (Math.abs(value) < size) return RELATIVE.format(Math.round(value), unit);
		value /= size;
	}
	return RELATIVE.format(Math.round(value), 'year');
}

/** `12 Dec 2026`. */
export function formatDate(iso: string): string {
	return new Date(iso).toLocaleDateString('en-GB', {
		day: 'numeric',
		month: 'short',
		year: 'numeric'
	});
}

/** `limit` with `null` meaning unlimited. */
export function formatLimit(
	limit: number | null | undefined,
	format: (value: number) => string = String
): string {
	return limit === null || limit === undefined ? 'Unlimited' : format(limit);
}

/** `1284` → `1,284`. */
export function formatNumber(value: number): string {
	return value.toLocaleString('en-US');
}

/** Compact counts for tiles and axes: `12.9K`, `4.2M`; in full under 10,000. */
export function formatCompact(value: number): string {
	if (Math.abs(value) < 10_000) return formatNumber(Math.round(value));
	return new Intl.NumberFormat('en-US', { notation: 'compact', maximumFractionDigits: 1 }).format(
		value
	);
}

/** Millionths of a dollar → `$12.34` (or `$0.0042` for tiny amounts). */
export function formatUsd(microUsd: number): string {
	const usd = microUsd / 1_000_000;
	const digits = usd !== 0 && Math.abs(usd) < 1 ? 4 : 2;
	return usd.toLocaleString('en-US', {
		style: 'currency',
		currency: 'USD',
		minimumFractionDigits: 2,
		maximumFractionDigits: digits
	});
}

/** Milliseconds → `850 ms`, `4.2 s`, `3 min`. */
export function formatDuration(ms: number | null | undefined): string {
	if (ms === null || ms === undefined) return '–';
	if (ms < 1000) return `${Math.round(ms)} ms`;
	if (ms < 60_000) return `${(ms / 1000).toFixed(ms < 10_000 ? 1 : 0)} s`;
	return `${Math.round(ms / 60_000)} min`;
}

/** `12 Dec 2026, 14:05`. */
export function formatDateTime(iso: string): string {
	return new Date(iso).toLocaleString('en-GB', {
		day: 'numeric',
		month: 'short',
		year: 'numeric',
		hour: '2-digit',
		minute: '2-digit'
	});
}

/** Credits from millicredits, with at most one decimal. */
export function formatCredits(millicredits: number): string {
	const credits = millicredits / 1000;
	return credits.toLocaleString('en-US', { maximumFractionDigits: 1 });
}
