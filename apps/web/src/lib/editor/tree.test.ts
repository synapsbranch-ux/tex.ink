import { describe, expect, it } from 'vitest';

import {
	buildTree,
	type FileEntry,
	isInside,
	pathIndex,
	pathOf,
	targetFolder,
	visibleNodes
} from './tree.ts';

const at = '2026-12-12T00:00:00Z';
const f = (id: string, name: string, kind: FileEntry['kind'], parent_id: string | null = null) =>
	({ id, name, kind, parent_id, size: 0, updated_at: at }) as FileEntry;

const FILES = [
	f('m', 'main.tex', 'doc'),
	f('c', 'chapters', 'folder'),
	f('i', 'intro.tex', 'doc', 'c'),
	f('s', 'sub', 'folder', 'c'),
	f('x', 'x.png', 'file', 's'),
	f('a', 'appendix.tex', 'doc'),
	f('o', 'orphan.tex', 'doc', 'gone')
];

describe('file tree', () => {
	it('sorts folders first and builds paths', () => {
		const tree = buildTree(FILES);
		expect(tree.map((n) => n.path)).toEqual(['chapters', 'appendix.tex', 'main.tex', 'orphan.tex']);
		expect(tree[0]?.children.map((n) => n.path)).toEqual(['chapters/sub', 'chapters/intro.tex']);
		expect(pathIndex(FILES).get('chapters/sub/x.png')?.id).toBe('x');
		expect(pathOf(FILES, 'x')).toBe('chapters/sub/x.png');
	});

	it('hides collapsed folders', () => {
		const tree = buildTree(FILES);
		expect(visibleNodes(tree, new Set()).length).toBe(4);
		expect(visibleNodes(tree, new Set(['c'])).map((n) => n.entry.id)).toEqual([
			'c',
			's',
			'i',
			'a',
			'm',
			'o'
		]);
	});

	it('refuses moving a folder into itself', () => {
		expect(isInside(FILES, 's', 'c')).toBe(true);
		expect(isInside(FILES, 'c', 'c')).toBe(true);
		expect(isInside(FILES, null, 'c')).toBe(false);
		expect(targetFolder(FILES, 'i')).toBe('c');
		expect(targetFolder(FILES, 's')).toBe('s');
		expect(targetFolder(FILES, null)).toBeNull();
	});
});
