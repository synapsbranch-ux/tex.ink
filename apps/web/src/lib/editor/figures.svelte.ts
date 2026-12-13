import type { EditorView } from '@codemirror/view';
import { ApiError, type Schema } from '@texink/api-client';

import { message, session } from '#lib/session.svelte.ts';

import type { Workspace } from './workspace.svelte.ts';

type FigureResult = Schema<'FigureResult'>;
type ImageResult = Schema<'ImageResult'>;
type AiStatus = Schema<'AiStatus'>;

/** Where the figure or image goes: the cursor when the dialog opened. */
export interface InsertTarget {
	fileId: string;
	at: number;
	/** Text just before `at`, to find the place again if the text moved. */
	anchor: string;
}

export const ASPECT_RATIOS = ['4:3', '3:2', '16:9', '1:1', '3:4', '2:3', '9:16'] as const;

const STAGES: Record<string, string> = {
	drawing: 'Drawing the figure…',
	compiling: 'Compiling a preview…',
	fixing: 'Fixing what did not compile…',
	generating: 'Generating the image…'
};

/** A LaTeX label from a description: `fig:growth-of-sales`. */
export function labelFor(text: string) {
	const words = text
		.toLowerCase()
		.split(/[^a-z0-9]+/)
		.filter(Boolean)
		.slice(0, 4);
	return `fig:${words.join('-') || 'generated'}`;
}

/** A caption from a description: its first sentence, at most 120 characters. */
export function captionFor(text: string) {
	const first = text.trim().split(/(?<=[.!?])\s/)[0] ?? '';
	const cut = first.length > 120 ? `${first.slice(0, 117)}…` : first;
	return cut.replace(/[\\{}%#&$_^~]/g, '').replace(/\.$/, '');
}

/** A figure environment around `inner`, indented. */
export function figureBlock(inner: string, caption: string, label: string) {
	const body = inner
		.split('\n')
		.map((l) => `  ${l}`)
		.join('\n');
	return `\\begin{figure}[htbp]\n  \\centering\n${body}\n  \\caption{${caption}}\n  \\label{${label}}\n\\end{figure}`;
}

/** The package a preamble line loads, if it is a `\usepackage`. */
function packagesOf(line: string): string[] {
	const m = /^\\usepackage(?:\[[^\]]*\])?\{([^}]*)\}/.exec(line.trim());
	return m ? m[1]!.split(',').map((p) => p.trim()) : [];
}

/**
 * Preamble lines missing from `doc`: a package already loaded (even with
 * options, or with others in one `\usepackage`) or a line already present
 * is skipped.
 */
export function missingPreamble(doc: string, lines: string[]): string[] {
	const head = doc.split('\\begin{document}')[0] ?? doc;
	const loaded = head
		.split('\n')
		.flatMap((l) => packagesOf(l))
		.filter(Boolean);
	const present = head.split('\n').map((l) => l.trim());
	return lines.filter((line) => {
		const packages = packagesOf(line);
		if (packages.length) return !packages.every((p) => loaded.includes(p));
		return !present.includes(line.trim());
	});
}

/**
 * AI figures (TikZ code checked by a compiled preview) and generated
 * images for one project. Nothing reaches the document until the user
 * inserts it.
 */
export class Figures {
	kind = $state<'figure' | 'image' | null>(null);
	description = $state('');
	/** The first description, for the caption; later ones ask for changes. */
	subject = $state('');
	aspect = $state<(typeof ASPECT_RATIOS)[number]>('4:3');
	running = $state(false);
	stage = $state<string | null>(null);
	error = $state<string | null>(null);
	figure = $state.raw<FigureResult | null>(null);
	image = $state.raw<ImageResult | null>(null);
	/** A preview URL of the stored image. */
	imageUrl = $state<string | null>(null);
	inserted = $state(false);
	target = $state.raw<InsertTarget | null>(null);

	private abort: AbortController | null = null;

	constructor(private readonly ws: Workspace) {}

	get open() {
		return this.kind !== null;
	}

	get stageText() {
		return this.stage ? (STAGES[this.stage] ?? 'Working…') : null;
	}

	/** Opens the dialog, remembering the cursor as the place to insert. */
	start(kind: 'figure' | 'image', view: EditorView | null) {
		this.stop();
		this.kind = kind;
		this.description = '';
		this.subject = '';
		this.error = null;
		this.figure = null;
		this.image = null;
		this.imageUrl = null;
		this.inserted = false;
		const fileId = this.ws.openId;
		if (view && fileId) {
			const at = view.state.selection.main.head;
			this.target = {
				fileId,
				at,
				anchor: view.state.doc.sliceString(Math.max(0, at - 80), at)
			};
		} else {
			this.target = null;
		}
	}

	close() {
		this.stop();
		this.kind = null;
	}

	stop() {
		this.abort?.abort();
		this.abort = null;
		this.running = false;
		this.stage = null;
	}

	/** Draws the figure, or changes the current one when `revise` is set. */
	generate(revise = false) {
		const description = this.description.trim();
		if (!description || this.running) return;
		const code = revise && this.figure ? this.figureCode() : null;
		if (!code) this.subject = description;
		this.run(this.kind === 'image' ? 'image' : 'figure', {
			...(this.kind === 'image'
				? { prompt: description, aspect_ratio: this.aspect }
				: { description, code })
		});
	}

	private figureCode() {
		const f = this.figure;
		return f ? `${f.preamble.join('\n')}\n${f.body}` : '';
	}

	private run(route: 'figure' | 'image', body: Record<string, unknown>) {
		this.stop();
		this.error = null;
		this.inserted = false;
		this.running = true;
		const abort = new AbortController();
		this.abort = abort;
		void session
			.stream(
				`/api/v1/projects/${this.ws.id}/ai/${route}`,
				body,
				(event) => {
					if (abort.signal.aborted) return;
					const data = JSON.parse(event.data) as Record<string, unknown>;
					if (event.event === 'status') {
						this.stage = String(data.stage ?? '');
					} else if (event.event === 'done') {
						if (route === 'figure') {
							this.figure = data as unknown as FigureResult;
							this.updateCredits(this.figure.credits);
							// The box now asks what should change: start it empty.
							this.description = '';
						} else {
							this.image = data as unknown as ImageResult;
							this.updateCredits(this.image.credits);
							void this.loadImage(this.image.file_id);
						}
					} else if (event.event === 'error') {
						this.error = String(data.message ?? 'the AI stopped');
					}
				},
				abort.signal
			)
			.catch((error: unknown) => {
				if (abort.signal.aborted) return;
				this.error = message(error);
				if (error instanceof ApiError && error.status !== 0) void this.ws.ai.refresh();
			})
			.finally(() => {
				if (this.abort === abort) {
					this.running = false;
					this.stage = null;
					this.abort = null;
				}
			});
	}

	private updateCredits(credits: AiStatus['credits']) {
		const status = this.ws.ai.status;
		if (status) this.ws.ai.status = { ...status, credits };
	}

	private async loadImage(fileId: string) {
		try {
			const { data } = await session.api.GET('/api/v1/projects/{id}/files/{entry}/content', {
				params: { path: { id: this.ws.id, entry: fileId } }
			});
			const url = (data as { url?: string } | undefined)?.url;
			this.imageUrl = url ?? null;
		} catch {
			this.imageUrl = null;
		}
	}

	/** The block to insert for the current result. */
	block(): { text: string; preamble: string[] } | null {
		const about = this.subject || this.description;
		const caption = captionFor(about) || 'Figure';
		const label = labelFor(about);
		if (this.kind === 'figure' && this.figure) {
			return {
				text: figureBlock(this.figure.body, caption, label),
				preamble: this.figure.preamble
			};
		}
		if (this.kind === 'image' && this.image) {
			return {
				text: figureBlock(
					`\\includegraphics[width=0.8\\linewidth]{${this.image.path}}`,
					caption,
					label
				),
				preamble: ['\\usepackage{graphicx}']
			};
		}
		return null;
	}

	/**
	 * Inserts the figure at the remembered place and the packages it needs
	 * before `\begin{document}` of the main document. As a suggestion when
	 * the editor is suggesting. Returns an error message, or null.
	 */
	insert(): string | null {
		const block = this.block();
		const provider = this.ws.provider;
		const target =
			this.target ?? (this.ws.openId ? { fileId: this.ws.openId, at: -1, anchor: '' } : null);
		if (!block || !provider || !target) return 'nothing to insert';
		const suggest = this.ws.suggesting;
		if (!suggest && !this.ws.canEdit) return 'you cannot edit this project';
		const ytext = provider.text(target.fileId);
		const doc = ytext.toString();
		let at = target.at < 0 ? doc.length : Math.min(target.at, doc.length);
		if (target.anchor && doc.slice(at - target.anchor.length, at) !== target.anchor) {
			const found = doc.lastIndexOf(target.anchor, at);
			const near = found >= 0 ? found : doc.indexOf(target.anchor);
			if (near >= 0) at = near + target.anchor.length;
		}
		// The figure goes on lines of its own.
		let text = block.text;
		if (at > 0 && doc[at - 1] !== '\n') text = `\n${text}`;
		text = `${text}\n`;
		if (at < doc.length && doc[at] === '\n') text = text.replace(/\n$/, '');

		const mainId = this.ws.project?.main_document_id ?? target.fileId;
		const mainText = provider.text(mainId);
		const main = mainText.toString();
		const missing = missingPreamble(main, block.preamble);
		const begin = main.indexOf('\\begin{document}');
		const preambleAt = begin >= 0 ? begin : -1;

		if (suggest) {
			const store = this.ws.suggestions;
			if (!store) return 'you cannot suggest changes here';
			if (missing.length && preambleAt >= 0) {
				store.create(mainId, preambleAt, preambleAt, `${missing.join('\n')}\n`, 'ai');
			}
			store.create(target.fileId, at, at, text, 'ai');
		} else {
			provider.doc.transact(() => {
				// The insert in the main document first, so `at` stays right
				// when the figure goes into the main document too.
				if (mainId === target.fileId && missing.length && preambleAt >= 0 && preambleAt < at) {
					ytext.insert(at, text);
					mainText.insert(preambleAt, `${missing.join('\n')}\n`);
				} else {
					if (missing.length && preambleAt >= 0) {
						mainText.insert(preambleAt, `${missing.join('\n')}\n`);
					}
					ytext.insert(at, text);
				}
			});
		}
		this.inserted = true;
		return null;
	}
}
