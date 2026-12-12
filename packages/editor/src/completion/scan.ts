/** What a project's files define, for completion and checks. */
export interface ProjectIndex {
	/** `\label{…}` keys in every document of the project. */
	labels: string[];
	/** Bibliography entries from the project's .bib files. */
	citations: { key: string; title?: string; author?: string; year?: string }[];
	/** Paths of every file of the project, relative to its root. */
	files: string[];
	/** Commands defined with \newcommand and friends, without backslash. */
	commands: { name: string; args: number }[];
	/** Environments defined with \newenvironment. */
	environments: string[];
}

export const EMPTY_INDEX: ProjectIndex = {
	labels: [],
	citations: [],
	files: [],
	commands: [],
	environments: []
};

/** Strips comments, keeping escaped percent signs. */
function uncomment(text: string): string {
	return text.replace(/(^|[^\\])%.*$/gm, '$1');
}

/** Labels, commands and environments defined in a LaTeX document. */
export function scanLatex(
	text: string
): Pick<ProjectIndex, 'labels' | 'commands' | 'environments'> {
	const source = uncomment(text);
	const labels = [...source.matchAll(/\\label\{([^{}]+)\}/g)].map((m) => m[1] ?? '');
	const commands = [
		...source.matchAll(
			/\\(?:re)?newcommand\*?\s*\{?\\([a-zA-Z@]+)\}?\s*(?:\[(\d)\])?|\\DeclareMathOperator\*?\s*\{\\([a-zA-Z@]+)\}|\\def\\([a-zA-Z@]+)/g
		)
	].map((m) => ({ name: m[1] ?? m[3] ?? m[4] ?? '', args: Number(m[2] ?? 0) }));
	const environments = [...source.matchAll(/\\(?:re)?newenvironment\*?\{([^{}]+)\}/g)].map(
		(m) => m[1] ?? ''
	);
	return { labels, commands, environments };
}

/** Entries of a BibTeX or BibLaTeX file. */
export function scanBib(text: string): ProjectIndex['citations'] {
	const out: ProjectIndex['citations'] = [];
	const entry = /@([a-zA-Z]+)\s*[({]\s*([^,\s]+)\s*,/g;
	let match: RegExpExecArray | null;
	while ((match = entry.exec(text))) {
		const kind = match[1]?.toLowerCase();
		if (kind === 'comment' || kind === 'string' || kind === 'preamble') continue;
		const start = entry.lastIndex;
		const next = text.slice(start).search(/\n\s*@/);
		const body = next < 0 ? text.slice(start) : text.slice(start, start + next);
		const field = (name: string) =>
			new RegExp(`\\b${name}\\s*=\\s*[{"]([^]*?)[}"]\\s*,?\\s*\\n`, 'i')
				.exec(body)?.[1]
				?.replace(/[{}]/g, '')
				.replace(/\s+/g, ' ')
				.trim();
		out.push({
			key: match[2] ?? '',
			title: field('title'),
			author: field('author'),
			year: field('year') ?? field('date')?.slice(0, 4)
		});
	}
	return out;
}
