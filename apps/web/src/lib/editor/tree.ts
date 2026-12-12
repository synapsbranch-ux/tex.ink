import type { Schema } from '@texink/api-client';

export type FileEntry = Schema<'FileEntry'>;

export interface TreeNode {
	entry: FileEntry;
	path: string;
	depth: number;
	children: TreeNode[];
}

/** Folders first, then by name, case-insensitive. */
function compare(a: FileEntry, b: FileEntry): number {
	if ((a.kind === 'folder') !== (b.kind === 'folder')) return a.kind === 'folder' ? -1 : 1;
	return a.name.localeCompare(b.name, undefined, { sensitivity: 'base', numeric: true });
}

/** Builds the folder tree from the flat file list. Orphans go to the root. */
export function buildTree(files: readonly FileEntry[]): TreeNode[] {
	const ids = new Set(files.map((f) => f.id));
	const byParent = new Map<string | null, FileEntry[]>();
	for (const f of files) {
		const parent = f.parent_id && ids.has(f.parent_id) ? f.parent_id : null;
		const list = byParent.get(parent) ?? [];
		list.push(f);
		byParent.set(parent, list);
	}
	const build = (parent: string | null, prefix: string, depth: number): TreeNode[] =>
		(byParent.get(parent) ?? []).sort(compare).map((entry) => {
			const path = prefix ? `${prefix}/${entry.name}` : entry.name;
			return {
				entry,
				path,
				depth,
				children: entry.kind === 'folder' ? build(entry.id, path, depth + 1) : []
			};
		});
	return build(null, '', 0);
}

/** The tree flattened in display order, skipping the inside of collapsed folders. */
export function visibleNodes(tree: TreeNode[], expanded: ReadonlySet<string>): TreeNode[] {
	const out: TreeNode[] = [];
	const walk = (nodes: TreeNode[]) => {
		for (const n of nodes) {
			out.push(n);
			if (n.entry.kind === 'folder' && expanded.has(n.entry.id)) walk(n.children);
		}
	};
	walk(tree);
	return out;
}

/** Project path → entry, for log entries and SyncTeX results that name files by path. */
export function pathIndex(files: readonly FileEntry[]): Map<string, FileEntry> {
	const map = new Map<string, FileEntry>();
	const walk = (nodes: TreeNode[]) => {
		for (const n of nodes) {
			map.set(n.path, n.entry);
			walk(n.children);
		}
	};
	walk(buildTree(files));
	return map;
}

/** Path of one entry. */
export function pathOf(files: readonly FileEntry[], id: string): string | null {
	const byId = new Map(files.map((f) => [f.id, f]));
	const parts: string[] = [];
	let cur = byId.get(id);
	const seen = new Set<string>();
	while (cur && !seen.has(cur.id)) {
		seen.add(cur.id);
		parts.unshift(cur.name);
		cur = cur.parent_id ? byId.get(cur.parent_id) : undefined;
	}
	return parts.length ? parts.join('/') : null;
}

/** Whether `target` is `folder` itself or inside it (a folder cannot move into itself). */
export function isInside(
	files: readonly FileEntry[],
	target: string | null,
	folder: string
): boolean {
	const byId = new Map(files.map((f) => [f.id, f]));
	let cur: string | null | undefined = target;
	const seen = new Set<string>();
	while (cur && !seen.has(cur)) {
		if (cur === folder) return true;
		seen.add(cur);
		cur = byId.get(cur)?.parent_id;
	}
	return false;
}

/** The folder a new entry goes into when `selected` is selected. */
export function targetFolder(files: readonly FileEntry[], selected: string | null): string | null {
	if (!selected) return null;
	const entry = files.find((f) => f.id === selected);
	if (!entry) return null;
	return entry.kind === 'folder' ? entry.id : (entry.parent_id ?? null);
}

const TEXT_EXTENSIONS = /\.(tex|bib|sty|cls|bst|bbx|cbx|txt|md|ltx|dtx|ins|cfg|def|clo|tikz)$/i;

/** Whether an uploaded file should become an editable document rather than a binary file. */
export function isTextName(name: string): boolean {
	return TEXT_EXTENSIONS.test(name);
}
