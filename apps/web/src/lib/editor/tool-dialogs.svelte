<script lang="ts">
	import type { EditorView } from '@codemirror/view';
	import {
		addPackage,
		applyFormula,
		type Borders,
		emptyTable,
		type FormulaField,
		formulaAt,
		listPackages,
		markdownToLatex,
		mountFormulaField,
		removePackage,
		tableFromDelimited,
		tablePackages,
		tableToLatex,
		type TextChange,
		validPackageName
	} from '@texink/editor';
	import {
		Button,
		Dialog,
		DialogContent,
		DialogDescription,
		DialogFooter,
		DialogHeader,
		DialogTitle,
		Input,
		Label,
		Switch,
		Textarea
	} from '@texink/ui';
	import 'mathlive/fonts.css';

	import type { Schema } from '@texink/api-client';

	import { session } from '#lib/session.svelte.ts';
	import Select from '#lib/ui/select.svelte';

	import type { Workspace } from './workspace.svelte.ts';

	type Tool = 'table' | 'formula' | 'markdown' | 'packages';

	interface Props {
		tool: Tool | null;
		view: EditorView | null;
		workspace: Workspace;
	}

	let { tool = $bindable(), view, workspace }: Props = $props();

	const close = () => (tool = null);

	/** Edits the main document's preamble through the live document. */
	function changeMain(change: (text: string) => TextChange | null): boolean {
		const mainId = workspace.project?.main_document_id;
		const provider = workspace.provider;
		if (!mainId || !provider) return false;
		const ytext = provider.text(mainId);
		const c = change(ytext.toString());
		if (!c) return false;
		provider.doc.transact(() => {
			if (c.to > c.from) ytext.delete(c.from, c.to - c.from);
			if (c.insert) ytext.insert(c.from, c.insert);
		});
		return true;
	}

	/** Inserts a block (table, converted Markdown) on lines of its own. */
	function insert(text: string, packages: string[] = []) {
		if (!view) return;
		const { state } = view;
		const range = state.selection.main;
		const before = state.doc.lineAt(range.from);
		const after = state.doc.lineAt(range.to);
		const lead = state.sliceDoc(before.from, range.from).trim() ? '\n' : '';
		const trail = state.sliceDoc(range.to, after.to).trim() ? '\n' : '';
		const insert = `${lead}${text}${trail}`;
		view.dispatch({
			changes: { from: range.from, to: range.to, insert },
			selection: { anchor: range.from + insert.length - trail.length },
			scrollIntoView: true,
			userEvent: 'input'
		});
		for (const p of packages) changeMain((t) => addPackage(t, p));
		view.focus();
		close();
	}

	// --- table ---
	let rows = $state(3);
	let cols = $state(3);
	let borders = $state<Borders>('booktabs');
	let header = $state(true);
	let float = $state(true);
	let caption = $state('');
	let pasted = $state('');

	function insertTable() {
		const base = pasted.trim() ? tableFromDelimited(pasted) : emptyTable(rows, cols);
		const model = { ...base, borders, header, float, caption, label: float ? 'tab:' : '' };
		insert(tableToLatex(model), tablePackages(model));
	}

	// --- formula ---
	let fieldHost = $state<HTMLDivElement | null>(null);
	let field: FormulaField | null = null;
	let display = $state(false);
	let formulaError = $state<string | null>(null);

	$effect(() => {
		if (tool !== 'formula' || !fieldHost || !view) return;
		const target = formulaAt(view.state);
		display = target?.display ?? false;
		let cancelled = false;
		mountFormulaField(fieldHost, {
			latex:
				target?.latex ??
				view.state.sliceDoc(view.state.selection.main.from, view.state.selection.main.to),
			onSubmit: () => applyFormulaNow(),
			onCancel: close
		})
			.then((f) => {
				if (cancelled) return f.destroy();
				field = f;
				f.focus();
			})
			.catch((e) => (formulaError = e instanceof Error ? e.message : String(e)));
		return () => {
			cancelled = true;
			field?.destroy();
			field = null;
		};
	});

	function applyFormulaNow() {
		if (!view || !field) return;
		applyFormula(view, formulaAt(view.state), field.value(), display);
		view.focus();
		close();
	}

	// --- markdown ---
	let markdown = $state('');
	const converted = $derived(markdownToLatex(markdown));

	// --- packages ---
	let newPackage = $state('');
	let packageError = $state<string | null>(null);
	let packagesVersion = $state(0);
	const packages = $derived.by(() => {
		void packagesVersion;
		void tool;
		const mainId = workspace.project?.main_document_id;
		if (!mainId || !workspace.provider) return [];
		return listPackages(workspace.provider.text(mainId).toString());
	});

	function addNamed(name: string) {
		packageError = null;
		if (!validPackageName(name)) {
			packageError = 'Use letters, digits, dots, dashes or underscores.';
			return;
		}
		if (!changeMain((t) => addPackage(t, name))) packageError = `${name} is already loaded.`;
		packagesVersion++;
	}

	function addNew() {
		const name = newPackage.trim();
		// An exact catalog hit, or a name typed by hand.
		addNamed(name);
		newPackage = '';
	}

	/** TeX Live catalog search, debounced. */
	let found = $state<Schema<'TexPackageInfo'>[]>([]);
	let searching = $state(false);
	$effect(() => {
		const q = newPackage.trim();
		if (tool !== 'packages' || q.length < 2) {
			found = [];
			return;
		}
		const timer = setTimeout(async () => {
			searching = true;
			try {
				const { data } = await session.api.GET('/api/v1/tex-packages', {
					params: { query: { q, limit: 12 } }
				});
				if (newPackage.trim() === q) found = data ?? [];
			} catch {
				found = [];
			} finally {
				searching = false;
			}
		}, 250);
		return () => clearTimeout(timer);
	});

	const loaded = $derived(new Set(packages.map((p) => p.name)));

	/** The `\usepackage` names a catalog entry offers, its own name first. */
	function styNames(p: Schema<'TexPackageInfo'>): string[] {
		const names = p.provides.filter((f) => f.endsWith('.sty')).map((f) => f.slice(0, -4));
		const own = names.includes(p.name) ? [p.name] : [];
		return [...own, ...names.filter((n) => n !== p.name)].slice(0, 4);
	}

	const canEdit = $derived(workspace.canEdit);
</script>

<Dialog bind:open={() => tool === 'table', (v) => !v && close()}>
	<DialogContent class="sm:max-w-lg">
		<DialogHeader>
			<DialogTitle>Insert a table</DialogTitle>
			<DialogDescription>
				Choose a size, or paste cells copied from a spreadsheet.
			</DialogDescription>
		</DialogHeader>
		<div class="grid gap-3">
			<div class="grid grid-cols-2 gap-3">
				<div class="grid gap-1.5">
					<Label for="t-rows">Rows</Label>
					<Input id="t-rows" type="number" min="1" max="50" bind:value={rows} />
				</div>
				<div class="grid gap-1.5">
					<Label for="t-cols">Columns</Label>
					<Input id="t-cols" type="number" min="1" max="20" bind:value={cols} />
				</div>
			</div>
			<div class="grid gap-1.5">
				<Label for="t-borders">Lines</Label>
				<Select id="t-borders" bind:value={borders}>
					<option value="booktabs">Professional (booktabs)</option>
					<option value="all">All borders</option>
					<option value="none">None</option>
				</Select>
			</div>
			<Label class="flex items-center gap-2 font-normal">
				<Switch bind:checked={header} /> First row is a header
			</Label>
			<Label class="flex items-center gap-2 font-normal">
				<Switch bind:checked={float} /> Numbered table with a caption
			</Label>
			{#if float}
				<Input placeholder="Caption" bind:value={caption} aria-label="Caption" />
			{/if}
			<Textarea
				rows={3}
				placeholder="Or paste cells here"
				bind:value={pasted}
				aria-label="Pasted cells"
			/>
		</div>
		<DialogFooter>
			<Button variant="outline" onclick={close}>Cancel</Button>
			<Button onclick={insertTable} disabled={!canEdit}>Insert</Button>
		</DialogFooter>
	</DialogContent>
</Dialog>

<Dialog bind:open={() => tool === 'formula', (v) => !v && close()}>
	<DialogContent class="sm:max-w-xl">
		<DialogHeader>
			<DialogTitle>Formula</DialogTitle>
			<DialogDescription>Type math naturally; Enter inserts it as LaTeX.</DialogDescription>
		</DialogHeader>
		<div
			class="rounded-md border p-2 text-lg"
			bind:this={fieldHost}
			data-testid="formula-field"
		></div>
		{#if formulaError}<p class="text-destructive text-sm">{formulaError}</p>{/if}
		<Label class="flex items-center gap-2 font-normal">
			<Switch bind:checked={display} /> On its own line
		</Label>
		<DialogFooter>
			<Button variant="outline" onclick={close}>Cancel</Button>
			<Button onclick={applyFormulaNow} disabled={!canEdit}>Insert</Button>
		</DialogFooter>
	</DialogContent>
</Dialog>

<Dialog bind:open={() => tool === 'markdown', (v) => !v && close()}>
	<DialogContent class="sm:max-w-3xl">
		<DialogHeader>
			<DialogTitle>Paste Markdown as LaTeX</DialogTitle>
			<DialogDescription>
				Headings, lists, links, tables, code and math are converted.
			</DialogDescription>
		</DialogHeader>
		<div class="grid gap-3 md:grid-cols-2">
			<Textarea
				rows={12}
				placeholder="# Title"
				bind:value={markdown}
				aria-label="Markdown"
				class="font-mono text-xs"
			/>
			<pre
				class="bg-muted max-h-72 overflow-auto rounded-md p-2 font-mono text-xs whitespace-pre-wrap"
				data-testid="markdown-preview">{converted.latex}</pre>
		</div>
		{#if converted.packages.length}
			<p class="text-muted-foreground text-xs">Adds packages: {converted.packages.join(', ')}</p>
		{/if}
		<DialogFooter>
			<Button variant="outline" onclick={close}>Cancel</Button>
			<Button
				onclick={() => insert(converted.latex, converted.packages)}
				disabled={!canEdit || !markdown}
			>
				Insert
			</Button>
		</DialogFooter>
	</DialogContent>
</Dialog>

<Dialog bind:open={() => tool === 'packages', (v) => !v && close()}>
	<DialogContent class="sm:max-w-lg">
		<DialogHeader>
			<DialogTitle>Packages</DialogTitle>
			<DialogDescription>
				Packages loaded by the main document. Every TeX Live package is available to compiles.
			</DialogDescription>
		</DialogHeader>
		{#if !workspace.project?.main_document_id}
			<p class="text-muted-foreground text-sm">
				Choose a main document in the project settings first.
			</p>
		{:else}
			<ul class="max-h-72 divide-y overflow-auto text-sm" data-testid="package-list">
				{#each packages as p (p.name + p.from)}
					<li class="flex items-center gap-2 py-1.5">
						<span class="font-mono">{p.name}</span>
						{#if p.options}<span class="text-muted-foreground text-xs">[{p.options}]</span>{/if}
						{#if canEdit}
							<Button
								size="sm"
								variant="ghost"
								class="ml-auto"
								onclick={() => {
									changeMain((t) => removePackage(t, p.name));
									packagesVersion++;
								}}
							>
								Remove
							</Button>
						{/if}
					</li>
				{:else}
					<li class="text-muted-foreground py-2">No packages yet.</li>
				{/each}
			</ul>
			{#if canEdit}
				<form class="flex gap-2" onsubmit={(e) => (e.preventDefault(), addNew())}>
					<Input
						placeholder="Search TeX Live, or type a package name"
						bind:value={newPackage}
						aria-label="Package name"
					/>
					<Button type="submit">Add</Button>
				</form>
				{#if packageError}<p class="text-destructive text-sm">{packageError}</p>{/if}
				{#if found.length}
					<ul class="max-h-72 divide-y overflow-auto text-sm" data-testid="package-search">
						{#each found as p (p.name)}
							<li class="py-2">
								<div class="flex items-baseline gap-2">
									<a
										class="font-mono font-medium hover:underline"
										href={`https://ctan.org/pkg/${p.name}`}
										target="_blank"
										rel="noreferrer"
									>
										{p.name}
									</a>
									<span class="text-muted-foreground truncate">{p.title}</span>
								</div>
								<p class="text-muted-foreground line-clamp-2 text-xs">{p.description}</p>
								<div class="mt-1 flex flex-wrap gap-1">
									{#each styNames(p) as sty (sty)}
										<Button
											size="sm"
											variant="outline"
											disabled={loaded.has(sty)}
											onclick={() => addNamed(sty)}
										>
											{loaded.has(sty) ? `${sty} loaded` : `Add ${sty}`}
										</Button>
									{/each}
								</div>
							</li>
						{/each}
					</ul>
				{:else if searching}
					<p class="text-muted-foreground text-xs">Searching…</p>
				{/if}
			{/if}
		{/if}
	</DialogContent>
</Dialog>
