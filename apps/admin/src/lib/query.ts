import { goto } from '$app/navigation';

/** Writes list filters to the address bar, so a search can be shared and
 * survives a reload, without adding history entries. */
export function setQuery(values: Record<string, string | number | boolean | null | undefined>) {
	const url = new URL(window.location.href);
	for (const [key, value] of Object.entries(values)) {
		if (
			value === null ||
			value === undefined ||
			value === '' ||
			value === false ||
			(value === 1 && key === 'page')
		)
			url.searchParams.delete(key);
		else url.searchParams.set(key, String(value));
	}
	void goto(url, { replace: true, shallow: true });
}
