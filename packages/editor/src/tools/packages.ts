// Package manager: lists, adds and removes `\usepackage` lines in a preamble.
// Works on plain text and returns CodeMirror change specs, so it applies to a
// collaborative document as ordinary edits.

export interface UsedPackage {
	name: string;
	options: string | null;
	/** Range of the whole `\usepackage...{...}` command. */
	from: number;
	to: number;
	/** Other packages loaded by the same command (`\usepackage{a,b}`). */
	siblings: string[];
}

export interface TextChange {
	from: number;
	to: number;
	insert: string;
}

const USEPACKAGE = /\\(?:usepackage|RequirePackage)\s*(?:\[([^\]]*)\])?\s*\{([^}]*)\}/g;
const BEGIN_DOCUMENT = /\\begin\s*\{document\}/;

/** End of the preamble: `\begin{document}`, or the whole text when there is none. */
function preambleEnd(text: string): number {
	const m = BEGIN_DOCUMENT.exec(text);
	return m ? m.index : text.length;
}

/** Comment-aware: a `%` not preceded by a backslash hides the rest of the line. */
function commentedOut(text: string, at: number): boolean {
	const lineStart = text.lastIndexOf('\n', at - 1) + 1;
	const line = text.slice(lineStart, at);
	return /(^|[^\\])%/.test(line);
}

export function listPackages(text: string): UsedPackage[] {
	const end = preambleEnd(text);
	const out: UsedPackage[] = [];
	for (const m of text.slice(0, end).matchAll(USEPACKAGE)) {
		if (commentedOut(text, m.index)) continue;
		const names = (m[2] ?? '')
			.split(',')
			.map((n) => n.trim())
			.filter(Boolean);
		for (const name of names) {
			out.push({
				name,
				options: m[1]?.trim() || null,
				from: m.index,
				to: m.index + m[0].length,
				siblings: names.filter((n) => n !== name)
			});
		}
	}
	return out;
}

const NAME = /^[A-Za-z0-9][A-Za-z0-9._-]*$/;

/** A valid package name: letters, digits, `.`, `_` and `-`. */
export function validPackageName(name: string): boolean {
	return NAME.test(name);
}

/**
 * Adds `\usepackage[options]{name}` after the last package line, or after
 * `\documentclass`, or at the top. Returns null when it is already loaded.
 */
export function addPackage(text: string, name: string, options?: string): TextChange | null {
	if (!validPackageName(name)) throw new Error(`invalid package name: ${name}`);
	const used = listPackages(text);
	if (used.some((p) => p.name === name)) return null;
	const line = `\\usepackage${options ? `[${options}]` : ''}{${name}}`;
	const last = used.at(-1);
	let at: number;
	if (last) {
		at = lineEnd(text, last.to);
	} else {
		const cls = /\\documentclass\s*(?:\[[^\]]*\])?\s*\{[^}]*\}/.exec(text);
		if (!cls) return { from: 0, to: 0, insert: `${line}\n` };
		at = lineEnd(text, cls.index + cls[0].length);
	}
	return { from: at, to: at, insert: `\n${line}` };
}

function lineEnd(text: string, pos: number): number {
	const nl = text.indexOf('\n', pos);
	return nl < 0 ? text.length : nl;
}

/** Removes `name`; keeps the other packages of a shared `\usepackage{a,b}`. */
export function removePackage(text: string, name: string): TextChange | null {
	const pkg = listPackages(text).find((p) => p.name === name);
	if (!pkg) return null;
	if (pkg.siblings.length > 0) {
		const opts = pkg.options ? `[${pkg.options}]` : '';
		return { from: pkg.from, to: pkg.to, insert: `\\usepackage${opts}{${pkg.siblings.join(',')}}` };
	}
	// Remove the whole line when the command is alone on it.
	const lineStart = text.lastIndexOf('\n', pkg.from - 1) + 1;
	const end = lineEnd(text, pkg.to);
	const before = text.slice(lineStart, pkg.from);
	const after = text.slice(pkg.to, end);
	if (before.trim() === '' && (after.trim() === '' || after.trim().startsWith('%'))) {
		const to = end < text.length ? end + 1 : end;
		return { from: lineStart, to, insert: '' };
	}
	return { from: pkg.from, to: pkg.to, insert: '' };
}

/** Applies one change to a string (for tests and non-editor callers). */
export function applyChange(text: string, change: TextChange | null): string {
	if (!change) return text;
	return text.slice(0, change.from) + change.insert + text.slice(change.to);
}
