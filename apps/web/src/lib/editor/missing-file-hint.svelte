<script lang="ts">
	import type { Schema } from '@texink/api-client';
	import { addPackage, listPackages, removePackage } from '@texink/editor';
	import { Button } from '@texink/ui';

	import { session } from '#lib/session.svelte.ts';

	import type { Workspace } from './workspace.svelte.ts';

	// A compile could not find a file such as `tikzcd.sty`: say which package has it,
	// or offer the closest package names when the name is misspelt.

	let { workspace, file }: { workspace: Workspace; file: string } = $props();

	type Package = Schema<'TexPackageInfo'>;
	let providers = $state<Package[] | null>(null);
	let similar = $state<Package[]>([]);
	let done = $state<string | null>(null);

	const stem = $derived(file.replace(/\.(sty|cls)$/, ''));
	const isPackage = $derived(file.endsWith('.sty'));

	$effect(() => {
		const f = file;
		const q = stem;
		providers = null;
		similar = [];
		void (async () => {
			try {
				const { data } = await session.api.GET('/api/v1/tex-packages/providing', {
					params: { query: { file: f } }
				});
				providers = data ?? [];
				if (providers.length === 0 && q.length >= 2) {
					// Candidates sharing the first letters, ranked by edit distance.
					const { data: near } = await session.api.GET('/api/v1/tex-packages', {
						params: { query: { q: q.slice(0, Math.min(4, q.length)), limit: 50 } }
					});
					similar = (near ?? [])
						.filter((p) => p.provides.some((x) => x.endsWith('.sty')))
						.map((p) => ({ p, d: distance(firstSty(p), q) }))
						.filter(({ d }) => d <= Math.max(2, Math.floor(q.length / 3)))
						.sort((a, b) => a.d - b.d)
						.slice(0, 3)
						.map(({ p }) => p);
				}
			} catch {
				providers = [];
			}
		})();
	});

	/** Swaps `\usepackage{stem}` for `\usepackage{name}` in the main document. */
	function replaceWith(name: string) {
		const mainId = workspace.project?.main_document_id;
		const provider = workspace.provider;
		if (!mainId || !provider) return;
		const text = provider.text(mainId);
		const apply = (change: { from: number; to: number; insert: string } | null) => {
			if (!change) return;
			provider.doc.transact(() => {
				if (change.to > change.from) text.delete(change.from, change.to - change.from);
				if (change.insert) text.insert(change.from, change.insert);
			});
		};
		if (listPackages(text.toString()).some((p) => p.name === stem)) {
			apply(removePackage(text.toString(), stem));
		}
		apply(addPackage(text.toString(), name));
		done = name;
	}

	/** Levenshtein distance. */
	function distance(a: string, b: string): number {
		let prev = Array.from({ length: b.length + 1 }, (_, i) => i);
		for (let i = 1; i <= a.length; i++) {
			const cur = [i];
			for (let j = 1; j <= b.length; j++) {
				const cost = a[i - 1] === b[j - 1] ? 0 : 1;
				cur[j] = Math.min((prev[j] ?? 0) + 1, (cur[j - 1] ?? 0) + 1, (prev[j - 1] ?? 0) + cost);
			}
			prev = cur;
		}
		return prev[b.length] ?? 0;
	}

	const firstSty = (p: Package) =>
		p.provides.find((f) => f === `${p.name}.sty`)?.slice(0, -4) ??
		p.provides.find((f) => f.endsWith('.sty'))?.slice(0, -4) ??
		p.name;
</script>

<span class="mt-1 block text-xs" data-testid="missing-file-hint">
	{#if done}
		Replaced with <code>{done}</code>. Compile again to check.
	{:else if providers === null}
		<span class="text-muted-foreground">Looking up {file}…</span>
	{:else if providers.length > 0}
		{file} comes with the TeX Live package
		<a
			class="underline"
			href={`https://ctan.org/pkg/${providers[0]?.name}`}
			target="_blank"
			rel="noreferrer"
		>
			{providers[0]?.name}
		</a>, which compiles have. Check that the name is spelt as in its documentation.
	{:else}
		<span class="text-muted-foreground">
			No TeX Live package provides {file}.{#if similar.length && isPackage}
				Did you mean:{/if}
		</span>
		{#if isPackage && workspace.canEdit}
			{#each similar as p (p.name)}
				<Button
					size="sm"
					variant="outline"
					class="mt-1 mr-1 h-6 px-2 text-xs"
					onclick={(e) => {
						e.stopPropagation();
						replaceWith(firstSty(p));
					}}
				>
					Use {firstSty(p)}
				</Button>
			{/each}
		{/if}
	{/if}
</span>
