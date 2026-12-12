import {
	type Completion,
	type CompletionContext,
	type CompletionResult,
	snippetCompletion
} from '@codemirror/autocomplete';
import { Facet } from '@codemirror/state';

import { COMMANDS, ENVIRONMENTS, PACKAGES } from './data';
import { EMPTY_INDEX, type ProjectIndex, scanLatex } from './scan';

export { EMPTY_INDEX, type ProjectIndex, scanBib, scanLatex } from './scan';

/**
 * Supplies what the whole project defines. The editor screen keeps it up
 * to date from the project's files; the open document is scanned live.
 */
export const projectIndex = Facet.define<() => ProjectIndex, () => ProjectIndex>({
	combine: (values) => values[values.length - 1] ?? (() => EMPTY_INDEX)
});

/** A package the TeX Live catalog offers after `\\usepackage{`. */
export interface CatalogPackage {
	/** The name to load: a `.sty` file without its extension. */
	name: string;
	/** Short description, shown beside the name. */
	detail?: string;
	/** Longer description, shown in the info panel. */
	info?: string;
}

/**
 * Searches the TeX Live catalog for packages whose name starts with the typed
 * text. Without one, only the built-in list of common packages is offered.
 */
export const packageCatalog = Facet.define<
	(prefix: string) => Promise<CatalogPackage[]>,
	((prefix: string) => Promise<CatalogPackage[]>) | null
>({
	combine: (values) => values[values.length - 1] ?? null
});

const REF_COMMANDS = /\\(?:ref|eqref|pageref|autoref|nameref|[cC]ref|vref|labelcref)\{([^{}]*)$/;
const CITE_COMMANDS =
	/\\(?:cite[a-zA-Z]*|[pP]arencite|[tT]extcite|[aA]utocite|footcite|nocite|citep|citet)\*?(?:\[[^\]]*\]){0,2}\{(?:[^{}]*,)?\s*([^{},]*)$/;
const FILE_COMMANDS =
	/\\(input|include|includegraphics(?:\[[^\]]*\])?|addbibresource|bibliography)\{([^{}]*)$/;
const PACKAGE_COMMAND = /\\(?:usepackage|RequirePackage)(?:\[[^\]]*\])?\{(?:[^{}]*,)?\s*([^{},]*)$/;
const BEGIN = /\\(begin|end)\{([^{}]*)$/;

const GRAPHICS = /\.(png|jpe?g|pdf|eps|svg)$/i;
const TEX = /\.tex$/i;
const BIB = /\.bib$/i;

/** Completions for LaTeX: commands, environments, labels, citations, files, packages. */
export function latexCompletions(
	context: CompletionContext
): CompletionResult | null | Promise<CompletionResult | null> {
	const line = context.state.doc.lineAt(context.pos);
	const before = line.text.slice(0, context.pos - line.from);
	const index = context.state.facet(projectIndex)();
	const local = scanLatex(context.state.doc.toString());

	const ref = REF_COMMANDS.exec(before);
	if (ref) {
		const labels = new Set([...local.labels, ...index.labels]);
		return {
			from: context.pos - (ref[1]?.length ?? 0),
			options: [...labels].map((label) => ({ label, type: 'variable' })),
			validFor: /^[^{},]*$/
		};
	}

	const cite = CITE_COMMANDS.exec(before);
	if (cite) {
		return {
			from: context.pos - (cite[1]?.length ?? 0),
			options: index.citations.map((entry) => ({
				label: entry.key,
				type: 'text',
				detail: [entry.author?.split(/\s+and\s+/)[0], entry.year].filter(Boolean).join(', '),
				info: entry.title
			})),
			validFor: /^[^{},\s]*$/
		};
	}

	const file = FILE_COMMANDS.exec(before);
	if (file) {
		const command = file[1] ?? '';
		const typed = file[2] ?? '';
		const matches = command.startsWith('includegraphics')
			? (f: string) => GRAPHICS.test(f)
			: command === 'addbibresource' || command === 'bibliography'
				? (f: string) => BIB.test(f)
				: (f: string) => TEX.test(f);
		// \input and \include take paths without .tex; \bibliography without .bib.
		const shown = (f: string) =>
			command === 'input' || command === 'include'
				? f.replace(TEX, '')
				: command === 'bibliography'
					? f.replace(BIB, '')
					: f;
		return {
			from: context.pos - typed.length,
			options: index.files.filter(matches).map((f) => ({ label: shown(f), type: 'constant' })),
			validFor: /^[^{}]*$/
		};
	}

	const pkg = PACKAGE_COMMAND.exec(before);
	if (pkg) {
		const typed = pkg[1] ?? '';
		const from = context.pos - typed.length;
		const common: Completion[] = PACKAGES.map(([label, detail]) => ({
			label,
			detail,
			type: 'namespace'
		}));
		const listed = { from, options: common, validFor: /^[a-zA-Z0-9-]*$/ };
		const catalog = context.state.facet(packageCatalog);
		if (!catalog || typed.length < 2) return listed;
		// The catalog answers for this prefix only, so ask again as typing goes on.
		return catalog(typed).then(
			(found) => {
				const known = new Set(common.map((o) => o.label));
				const more = found
					.filter((p) => !known.has(p.name))
					.map((p) => ({
						label: p.name,
						detail: p.detail,
						info: p.info,
						type: 'namespace',
						boost: -1
					}));
				return { from, options: [...common, ...more] };
			},
			() => listed
		);
	}

	const env = BEGIN.exec(before);
	if (env) {
		const typed = env[2] ?? '';
		const from = context.pos - typed.length;
		const names = [
			...ENVIRONMENTS.map((e) => e.name),
			...local.environments,
			...index.environments
		];
		if (env[1] === 'end') {
			return {
				from,
				options: [...new Set(names)].map((label) => ({ label, type: 'type' })),
				validFor: /^[a-zA-Z*]*$/
			};
		}
		// After \begin{, complete the name and add the matching \end.
		const known = new Map(ENVIRONMENTS.map((e) => [e.name, e]));
		const options: Completion[] = [...new Set(names)].map((name) => {
			const info = known.get(name);
			const body = info?.body ?? '${}';
			const indented = body.replace(/\n/g, '\n\t');
			return snippetCompletion(`${name}}${info?.args ?? ''}\n\t${indented}\n\\end{${name}}`, {
				label: name,
				type: 'type',
				detail: info?.detail
			});
		});
		// The closing brace may already be there when completing in place.
		return { from, to: closingBrace(context, context.pos), options, validFor: /^[a-zA-Z*]*$/ };
	}

	const command = context.matchBefore(/\\[a-zA-Z@]*/);
	if (!command || (command.from === command.to && !context.explicit)) return null;
	const defined = [...local.commands, ...index.commands];
	const options: Completion[] = [
		...COMMANDS.map((info) =>
			info.snippet
				? snippetCompletion(`\\${info.snippet}`, {
						label: `\\${info.name}`,
						type: 'function',
						detail: info.detail,
						section: info.section
					})
				: { label: `\\${info.name}`, type: 'keyword', detail: info.detail, section: info.section }
		),
		...defined.map(({ name, args }) =>
			args > 0
				? snippetCompletion(`\\${name}${'{${}}'.repeat(args)}`, {
						label: `\\${name}`,
						type: 'function',
						detail: 'defined here',
						section: 'Project'
					})
				: { label: `\\${name}`, type: 'function', detail: 'defined here', section: 'Project' }
		)
	];
	// \begin from the command list would duplicate; keep one per label.
	const seen = new Set<string>();
	return {
		from: command.from,
		options: options.filter((o) => !seen.has(o.label) && seen.add(o.label)),
		validFor: /^\\[a-zA-Z@]*$/
	};
}

/** Skips an existing `}` right after the cursor so it is replaced, not doubled. */
function closingBrace(context: CompletionContext, pos: number): number {
	const after = context.state.doc.sliceString(pos, pos + 1);
	return after === '}' ? pos + 1 : pos;
}
