<script lang="ts">
	import CheckIcon from '@lucide/svelte/icons/check';
	import LibraryIcon from '@lucide/svelte/icons/library';
	import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
	import SearchIcon from '@lucide/svelte/icons/search';
	import XIcon from '@lucide/svelte/icons/x';
	import type { EditorView } from '@codemirror/view';
	import { scanBib } from '@texink/editor';
	import {
		Button,
		Dialog,
		DialogContent,
		DialogDescription,
		DialogFooter,
		DialogHeader,
		DialogTitle,
		Input,
		Label
	} from '@texink/ui';

	import ZoteroMark from '#lib/icons/zotero-mark.svelte';
	import { formatRelative } from '#lib/format.ts';
	import Select from '#lib/ui/select.svelte';

	import type { Workspace } from './workspace.svelte.ts';
	import type { ZoteroItem } from './zotero.svelte.ts';

	interface Props {
		open: boolean;
		view: EditorView | null;
		workspace: Workspace;
	}

	let { open = $bindable(), view, workspace }: Props = $props();
	const zotero = $derived(workspace.zotero);

	interface Picked {
		/** Citation key, once known. */
		citekey: string | null;
		/** Zotero item key for entries that still need adding. */
		item: string | null;
		label: string;
	}

	let query = $state('');
	let picked = $state<Picked[]>([]);
	let input = $state<HTMLInputElement | null>(null);
	let timer: ReturnType<typeof setTimeout> | undefined;

	// Link form.
	let library = $state('');
	let collection = $state('');
	let path = $state('zotero.bib');

	$effect(() => {
		if (!open) return;
		query = '';
		picked = [];
		zotero.notice = null;
		void zotero.load();
		setTimeout(() => input?.focus(), 50);
	});

	// Document text is not reactive: count the shared document's updates
	// while the dialog is open, so synced .bib entries show up at once.
	let docVersion = $state(0);
	$effect(() => {
		const doc = workspace.provider?.doc;
		if (!open || !doc) return;
		const bump = () => docVersion++;
		doc.on('update', bump);
		return () => doc.off('update', bump);
	});

	/** Entries of the project's .bib files. */
	const local = $derived.by(() => {
		void open;
		void docVersion;
		const provider = workspace.provider;
		if (!provider) return [];
		return workspace.files
			.filter((f) => f.kind === 'doc' && f.name.endsWith('.bib'))
			.flatMap((f) => scanBib(provider.text(f.id).toString()));
	});

	const localMatches = $derived.by(() => {
		const q = query.trim().toLowerCase();
		const list = q
			? local.filter((c) =>
					[c.key, c.title, c.author, c.year].some((v) => v?.toLowerCase().includes(q))
				)
			: local;
		return list.slice(0, 30);
	});

	const bibFiles = $derived(
		[...workspace.paths.keys()].filter((p) => p.endsWith('.bib')).map((p) => p.slice(0, -4))
	);

	/** The main document has no \bibliography or \addbibresource yet. */
	const missingBibliography = $derived.by(() => {
		void open;
		void docVersion;
		const mainId = workspace.project?.main_document_id;
		const provider = workspace.provider;
		if (!mainId || !provider || !bibFiles.length) return false;
		const text = provider.text(mainId).toString();
		return !/\\(bibliography|addbibresource)\s*[[{]/.test(text);
	});

	function onQuery() {
		clearTimeout(timer);
		timer = setTimeout(() => void zotero.search(query), 250);
	}

	function isPicked(key: string | null, item: string | null) {
		return picked.some((p) => (item ? p.item === item : p.citekey === key));
	}

	function toggle(entry: Picked) {
		if (isPicked(entry.citekey, entry.item)) {
			picked = picked.filter((p) =>
				entry.item ? p.item !== entry.item : p.citekey !== entry.citekey
			);
		} else {
			picked = [...picked, entry];
		}
	}

	function zoteroEntry(item: ZoteroItem): Picked {
		return {
			citekey: item.citekey ?? null,
			item: item.citekey ? null : item.key,
			label: item.citekey ?? `${item.creators || 'Untitled'} ${item.year ?? ''}`.trim()
		};
	}

	// The cursor survives the trip to zotero.org and back.
	const cursorKey = $derived(`texink-cite-cursor-${workspace.id}`);
	function connect() {
		if (view) sessionStorage.setItem(cursorKey, String(view.state.selection.main.head));
		void zotero.connect();
	}
	// Read once when the dialog opens after coming back.
	let savedCursor: number | null = null;
	$effect(() => {
		if (!open) return;
		const saved = sessionStorage.getItem(cursorKey);
		if (saved === null) return;
		sessionStorage.removeItem(cursorKey);
		savedCursor = Number(saved) || 0;
	});

	async function insert() {
		if (!view || !picked.length) return;
		const missing = picked.filter((p) => !p.citekey && p.item).map((p) => p.item as string);
		let added: string[] = [];
		if (missing.length) {
			const keys = await zotero.cite(missing);
			if (!keys) return;
			added = keys;
		}
		const keys = [...picked.filter((p) => p.citekey).map((p) => p.citekey as string), ...added];
		let range: { from: number; to: number } = view.state.selection.main;
		if (savedCursor !== null && savedCursor <= view.state.doc.length) {
			range = { from: savedCursor, to: savedCursor };
		}
		savedCursor = null;
		const text = `\\cite{${keys.join(',')}}`;
		view.dispatch({
			changes: { from: range.from, to: range.to, insert: text },
			selection: { anchor: range.from + text.length },
			scrollIntoView: true
		});
		open = false;
		view.focus();
	}

	function addBibliography() {
		const mainId = workspace.project?.main_document_id;
		const provider = workspace.provider;
		if (!mainId || !provider) return;
		const ytext = provider.text(mainId);
		const text = ytext.toString();
		const end = text.lastIndexOf('\\end{document}');
		const block = `\\bibliographystyle{plain}\n\\bibliography{${bibFiles.join(',')}}\n\n`;
		const at = end >= 0 ? end : text.length;
		if (savedCursor !== null && savedCursor >= at) savedCursor += block.length;
		provider.doc.transact(() => ytext.insert(at, block));
	}

	const libraryParts = $derived.by(() => {
		const [kind, id] = library.split(':');
		return kind && id ? { kind, id: Number(id) } : null;
	});

	$effect(() => {
		const lib = libraryParts;
		collection = '';
		if (lib) void zotero.loadCollections(lib.kind, lib.id);
	});

	$effect(() => {
		const first = zotero.libraries?.[0];
		if (first && !library) library = `${first.kind}:${first.id}`;
	});

	function link() {
		const lib = libraryParts;
		if (!lib) return;
		void zotero.link(lib.kind, lib.id, collection || null, path.trim());
	}

	const statusLine = $derived.by(() => {
		const l = zotero.linked;
		if (!l) return '';
		const source = l.collection_name ? `${l.library_name} / ${l.collection_name}` : l.library_name;
		const synced = l.synced_at ? `, synced ${formatRelative(l.synced_at)}` : '';
		return `· ${source} · ${l.item_count} in ${l.path}${synced}`;
	});
</script>

<Dialog bind:open>
	<DialogContent
		class="flex max-h-[min(90dvh,44rem)] flex-col gap-3 sm:max-w-xl"
		data-testid="cite-dialog"
	>
		<DialogHeader>
			<DialogTitle>Cite</DialogTitle>
			<DialogDescription>
				Pick references from the project's bibliography{zotero.info?.available ? ' or Zotero' : ''},
				then insert one <code class="font-mono text-xs">\cite</code> for all of them.
			</DialogDescription>
		</DialogHeader>

		<div class="relative">
			<SearchIcon
				class="text-muted-foreground pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2"
			/>
			<Input
				bind:ref={input}
				bind:value={query}
				oninput={onQuery}
				class="pl-8"
				placeholder="Search by author, title, year or key"
				aria-label="Search references"
				onkeydown={(e) => {
					if (e.key === 'Enter' && picked.length) {
						e.preventDefault();
						void insert();
					}
				}}
			/>
		</div>

		{#if picked.length}
			<div class="flex flex-wrap gap-1.5" data-testid="cite-picked">
				{#each picked as p (p.item ?? p.citekey)}
					<span
						class="bg-primary/10 text-primary inline-flex h-6 items-center gap-1 rounded-full pr-1 pl-2.5 font-mono text-xs"
					>
						{p.label}
						<button
							class="hover:bg-primary/15 grid size-4 place-items-center rounded-full"
							aria-label={`Remove ${p.label}`}
							onclick={() => toggle(p)}
						>
							<XIcon class="size-3" />
						</button>
					</span>
				{/each}
			</div>
		{/if}

		<div class="-mx-1 min-h-0 flex-1 overflow-y-auto px-1">
			<section aria-labelledby="cite-local">
				<h3
					id="cite-local"
					class="text-muted-foreground mb-1 flex items-center gap-1.5 text-xs font-medium tracking-wide uppercase"
				>
					<LibraryIcon class="size-3.5" /> In this project
				</h3>
				<ul class="divide-y text-sm" data-testid="cite-local">
					{#each localMatches as c (c.key)}
						{@const on = isPicked(c.key, null)}
						<li>
							<button
								class="hover:bg-muted flex w-full items-start gap-2 rounded px-1.5 py-1.5 text-left"
								aria-pressed={on}
								onclick={() => toggle({ citekey: c.key, item: null, label: c.key })}
							>
								<span
									class={[
										'mt-0.5 grid size-4 shrink-0 place-items-center rounded border',
										on && 'bg-primary border-primary text-primary-foreground'
									]}
								>
									{#if on}<CheckIcon class="size-3" />{/if}
								</span>
								<span class="min-w-0">
									<span class="block truncate">{c.title || c.key}</span>
									<span class="text-muted-foreground block truncate text-xs">
										<span class="font-mono">{c.key}</span>{[c.author, c.year]
											.filter(Boolean)
											.map((v) => ` · ${v}`)
											.join('')}
									</span>
								</span>
							</button>
						</li>
					{:else}
						<li class="text-muted-foreground px-1.5 py-2 text-xs">
							{local.length ? 'No match in the project.' : 'No .bib file in this project yet.'}
						</li>
					{/each}
				</ul>
			</section>

			{#if zotero.info?.available}
				<section aria-labelledby="cite-zotero" class="mt-4" data-testid="cite-zotero">
					<div class="mb-1 flex items-center gap-1.5">
						<h3
							id="cite-zotero"
							class="text-muted-foreground flex items-center gap-1.5 text-xs font-medium tracking-wide uppercase"
						>
							<ZoteroMark class="size-3.5" /> Zotero
						</h3>
						{#if zotero.linked && zotero.linked.state === 'ok'}
							<span class="text-muted-foreground truncate text-xs" data-testid="zotero-status">
								{statusLine}
							</span>
							{#if zotero.info.can_edit}
								<Button
									variant="ghost"
									size="icon"
									class="ml-auto size-7"
									aria-label="Refresh from Zotero"
									title="Refresh from Zotero"
									disabled={zotero.busy !== null}
									onclick={() => zotero.sync()}
								>
									<RefreshCwIcon class={['size-3.5', zotero.busy === 'sync' && 'animate-spin']} />
								</Button>
								<Button
									variant="ghost"
									size="sm"
									class="h-7 px-2 text-xs"
									disabled={zotero.busy !== null}
									onclick={() => zotero.unlink()}
								>
									Unlink
								</Button>
							{/if}
						{/if}
					</div>

					{#if zotero.error}
						<p class="text-destructive mb-2 text-xs" role="alert">{zotero.error}</p>
					{/if}
					{#if zotero.notice}
						<p class="text-muted-foreground mb-2 text-xs" role="status">{zotero.notice}</p>
					{/if}

					{#if !zotero.info.in_plan}
						<p class="text-muted-foreground text-xs">Zotero is not part of this project's plan.</p>
					{:else if zotero.linked && zotero.linked.state === 'ok'}
						{#if !zotero.info.can_edit}
							<p class="text-muted-foreground text-xs">Only editors can search Zotero.</p>
						{:else if !query.trim()}
							<p class="text-muted-foreground px-1.5 py-2 text-xs">
								Type to search the whole Zotero library. Picked items are added to {zotero.linked
									.path}.
							</p>
						{:else}
							<ul class="divide-y text-sm" data-testid="cite-zotero-results">
								{#each zotero.results as item (item.key)}
									{@const on = isPicked(item.citekey ?? null, item.citekey ? null : item.key)}
									<li>
										<button
											class="hover:bg-muted flex w-full items-start gap-2 rounded px-1.5 py-1.5 text-left"
											aria-pressed={on}
											onclick={() => toggle(zoteroEntry(item))}
										>
											<span
												class={[
													'mt-0.5 grid size-4 shrink-0 place-items-center rounded border',
													on && 'bg-primary border-primary text-primary-foreground'
												]}
											>
												{#if on}<CheckIcon class="size-3" />{/if}
											</span>
											<span class="min-w-0 flex-1">
												<span class="block truncate">{item.title || 'Untitled'}</span>
												<span class="text-muted-foreground block truncate text-xs">
													{[item.creators, item.year].filter(Boolean).join(' · ')}
												</span>
											</span>
											{#if item.citekey}
												<span
													class="text-muted-foreground shrink-0 rounded border px-1.5 font-mono text-[11px]"
												>
													{item.citekey}
												</span>
											{:else}
												<span class="text-muted-foreground shrink-0 text-[11px]">new</span>
											{/if}
										</button>
									</li>
								{:else}
									<li class="text-muted-foreground px-1.5 py-2 text-xs">
										{zotero.searching ? 'Searching Zotero…' : 'No match in Zotero.'}
									</li>
								{/each}
							</ul>
						{/if}
					{:else if !zotero.info.can_edit}
						<p class="text-muted-foreground text-xs">An editor can link a Zotero library here.</p>
					{:else if !zotero.info.connected || zotero.reconnect}
						<div class="bg-muted/50 flex flex-wrap items-center gap-3 rounded-md border p-3">
							<p class="min-w-0 flex-1 text-xs">
								{zotero.linked
									? (zotero.linked.last_error ?? 'Zotero needs to be connected again.')
									: 'Connect Zotero to keep a library or collection in sync as a .bib file and cite from it.'}
							</p>
							<Button size="sm" disabled={zotero.busy !== null} onclick={connect}>
								<ZoteroMark /> Connect Zotero
							</Button>
						</div>
					{:else}
						<form
							class="bg-muted/50 grid gap-2 rounded-md border p-3 sm:grid-cols-2"
							data-testid="zotero-link-form"
							onsubmit={(e) => (e.preventDefault(), link())}
						>
							{#if zotero.linked}
								<p class="text-destructive text-xs sm:col-span-2">
									{zotero.linked.last_error ?? 'Zotero stopped syncing.'} Link it again.
								</p>
							{/if}
							<div class="grid gap-1">
								<Label for="zotero-library" class="text-xs">Library</Label>
								<Select id="zotero-library" size="sm" bind:value={library}>
									{#each zotero.libraries ?? [] as l (l.kind + l.id)}
										<option value={`${l.kind}:${l.id}`}>{l.name}</option>
									{/each}
								</Select>
							</div>
							<div class="grid gap-1">
								<Label for="zotero-collection" class="text-xs">Collection</Label>
								<Select id="zotero-collection" size="sm" bind:value={collection}>
									<option value="">Whole library</option>
									{#each zotero.collections as c (c.key)}
										<option value={c.key}>{c.name}</option>
									{/each}
								</Select>
							</div>
							<div class="grid gap-1">
								<Label for="zotero-path" class="text-xs">File</Label>
								<Input id="zotero-path" class="h-7 text-xs" bind:value={path} />
							</div>
							<div class="flex items-end">
								<Button
									type="submit"
									size="sm"
									class="w-full"
									disabled={!libraryParts || zotero.busy !== null}
								>
									{zotero.busy === 'link' ? 'Linking…' : 'Link and sync'}
								</Button>
							</div>
						</form>
					{/if}
				</section>
			{/if}
		</div>

		{#if missingBibliography}
			<div
				class="flex items-center gap-2 rounded-md border border-amber-500/40 bg-amber-500/10 p-2 text-xs"
				data-testid="cite-bib-hint"
			>
				<span class="min-w-0 flex-1">The main document does not print a bibliography yet.</span>
				<Button size="sm" variant="outline" class="h-7 text-xs" onclick={addBibliography}>
					Add \bibliography
				</Button>
			</div>
		{/if}

		<DialogFooter>
			<Button variant="ghost" onclick={() => (open = false)}>Cancel</Button>
			<Button
				disabled={!picked.length || zotero.busy === 'cite'}
				onclick={insert}
				data-testid="cite-insert"
			>
				{zotero.busy === 'cite'
					? 'Adding…'
					: picked.length > 1
						? `Cite ${picked.length} references`
						: 'Cite'}
			</Button>
		</DialogFooter>
	</DialogContent>
</Dialog>
