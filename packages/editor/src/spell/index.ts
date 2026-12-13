import { type Extension, StateEffect, StateField } from '@codemirror/state';
import {
	Decoration,
	type DecorationSet,
	EditorView,
	showTooltip,
	type Tooltip,
	ViewPlugin,
	type ViewUpdate
} from '@codemirror/view';

import { extractWords, type Word } from './extract';

export { extractWords, type Word } from './extract';

/** A spellchecker for one language, usually running in a worker. */
export interface SpellChecker {
	/** The words of `words` that are misspelled. */
	check(words: string[]): Promise<string[]>;
	suggest(word: string): Promise<string[]>;
	/** Adds a word to the personal dictionary. */
	add(word: string): Promise<void>;
	/** Called when the dictionary changes (words added elsewhere). */
	onChange?(listener: () => void): () => void;
}

/** Above this size only the visible part of a document is checked. */
const WHOLE_DOC_LIMIT = 400_000;
const DELAY = 350;
/** Wait before trying again after the checker failed. */
const RETRY = 1000;

interface Menu {
	from: number;
	to: number;
	word: string;
	suggestions: string[];
}

const setErrors = StateEffect.define<DecorationSet>();
const setMenu = StateEffect.define<Menu | null>();

const mark = Decoration.mark({ class: 'cm-spell-error' });

const errors = StateField.define<DecorationSet>({
	create: () => Decoration.none,
	update(value, tr) {
		for (const e of tr.effects) if (e.is(setErrors)) return e.value;
		return tr.docChanged ? value.map(tr.changes) : value;
	},
	provide: (f) => EditorView.decorations.from(f)
});

/** The misspelled ranges currently shown, for tests and tools. */
export function spellErrors(view: EditorView): { from: number; to: number }[] {
	const out: { from: number; to: number }[] = [];
	view.state.field(errors, false)?.between(0, view.state.doc.length, (from, to) => {
		out.push({ from, to });
	});
	return out;
}

function menuTooltip(menu: Menu, checker: SpellChecker, ignore: (w: string) => void): Tooltip {
	return {
		pos: menu.from,
		above: false,
		create(view) {
			const dom = document.createElement('div');
			dom.className = 'cm-spell-menu';
			dom.setAttribute('role', 'menu');
			dom.setAttribute('aria-label', `Spelling of ${menu.word}`);
			const button = (label: string, run: () => void, cls = '') => {
				const b = document.createElement('button');
				b.type = 'button';
				b.textContent = label;
				b.setAttribute('role', 'menuitem');
				if (cls) b.className = cls;
				b.addEventListener('mousedown', (e) => e.preventDefault());
				b.addEventListener('click', () => {
					run();
					view.focus();
				});
				dom.append(b);
			};
			if (menu.suggestions.length === 0) {
				const none = document.createElement('div');
				none.className = 'cm-spell-none';
				none.textContent = 'No suggestions';
				dom.append(none);
			}
			for (const s of menu.suggestions.slice(0, 6)) {
				button(
					s,
					() =>
						view.dispatch({
							changes: { from: menu.from, to: menu.to, insert: s },
							effects: setMenu.of(null),
							userEvent: 'input.spell'
						}),
					'cm-spell-suggestion'
				);
			}
			button('Add to dictionary', () => {
				void checker.add(menu.word);
				ignore(menu.word);
				view.dispatch({ effects: setMenu.of(null) });
			});
			button('Ignore', () => {
				ignore(menu.word);
				view.dispatch({ effects: setMenu.of(null) });
			});
			return { dom };
		}
	};
}

/**
 * Underlines misspelled prose in LaTeX source. Right-click (or the context
 * menu key) on an underlined word lists suggestions, "Add to dictionary"
 * and "Ignore".
 */
export function spellcheck(checker: SpellChecker): Extension {
	/** Known words: true when correct. Shared by all views of this checker. */
	const known = new Map<string, boolean>();
	const ignored = new Set<string>();

	const menu = StateField.define<Menu | null>({
		create: () => null,
		update(value, tr) {
			for (const e of tr.effects) if (e.is(setMenu)) return e.value;
			return tr.docChanged || tr.selection ? null : value;
		},
		provide: (f) =>
			showTooltip.from(f, (m) =>
				m
					? menuTooltip(m, checker, (w) => {
							ignored.add(w);
							known.set(w, true);
						})
					: null
			)
	});

	const plugin = ViewPlugin.fromClass(
		class {
			timer: ReturnType<typeof setTimeout> | null = null;
			run = 0;
			off: (() => void) | undefined;

			constructor(readonly view: EditorView) {
				this.schedule(0);
				this.off = checker.onChange?.(() => {
					// Re-check everything flagged so far.
					for (const [w, ok] of known) if (!ok) known.delete(w);
					this.schedule(0);
				});
			}

			update(u: ViewUpdate) {
				if (u.docChanged || u.viewportChanged) this.schedule(DELAY);
			}

			schedule(delay: number) {
				if (this.timer) clearTimeout(this.timer);
				this.timer = setTimeout(() => void this.check(), delay);
			}

			words(): Word[] {
				const { state } = this.view;
				if (state.doc.length <= WHOLE_DOC_LIMIT) return extractWords(state.doc.toString());
				const out: Word[] = [];
				for (const { from, to } of this.view.visibleRanges) {
					const a = state.doc.lineAt(from).from;
					const b = state.doc.lineAt(to).to;
					out.push(...extractWords(state.sliceDoc(a, b), a));
				}
				return out;
			}

			async check() {
				this.timer = null;
				const run = ++this.run;
				const doc = this.view.state.doc;
				const words = this.words();
				const unknown = [...new Set(words.map((w) => w.text))].filter((w) => !known.has(w));
				if (unknown.length > 0) {
					let bad: string[];
					try {
						bad = await checker.check(unknown);
					} catch {
						// The checker may still be starting (dictionary download): try again.
						if (run === this.run) this.schedule(RETRY);
						return;
					}
					const set = new Set(bad);
					for (const w of unknown) known.set(w, !set.has(w) || ignored.has(w));
				}
				// The text changed while the checker worked: a newer run follows.
				if (run !== this.run) return;
				if (this.view.state.doc !== doc) {
					if (!this.timer) this.schedule(DELAY);
					return;
				}
				const ranges = words
					.filter((w) => known.get(w.text) === false)
					.map((w) => mark.range(w.from, w.to));
				this.view.dispatch({ effects: setErrors.of(Decoration.set(ranges)) });
			}

			destroy() {
				if (this.timer) clearTimeout(this.timer);
				this.off?.();
			}
		}
	);

	const openMenu = (view: EditorView, pos: number): boolean => {
		let hit: { from: number; to: number } | null = null;
		view.state.field(errors).between(pos, pos, (from, to) => {
			if (from <= pos && pos <= to) hit = { from, to };
		});
		if (!hit) return false;
		const { from, to } = hit;
		const word = view.state.sliceDoc(from, to);
		void checker
			.suggest(word)
			.catch(() => [])
			.then((suggestions) => {
				if (view.state.sliceDoc(from, to) !== word) return;
				view.dispatch({ effects: setMenu.of({ from, to, word, suggestions }) });
			});
		return true;
	};

	return [
		errors,
		menu,
		plugin,
		EditorView.domEventHandlers({
			contextmenu(event, view) {
				const pos = view.posAtCoords({ x: event.clientX, y: event.clientY });
				if (pos === null || !openMenu(view, pos)) return false;
				event.preventDefault();
				return true;
			},
			keydown(event, view) {
				if (event.key === 'Escape' && view.state.field(menu)) {
					view.dispatch({ effects: setMenu.of(null) });
					return true;
				}
				if (event.key === 'ContextMenu' || (event.shiftKey && event.key === 'F10')) {
					return openMenu(view, view.state.selection.main.head);
				}
				return false;
			}
		}),
		EditorView.baseTheme({
			'.cm-spell-error': {
				textDecoration: 'underline wavy #e5484d',
				textDecorationSkipInk: 'none',
				textUnderlineOffset: '3px'
			},
			'.cm-tooltip.cm-spell-menu, .cm-spell-menu': {
				display: 'flex',
				flexDirection: 'column',
				minWidth: '10rem',
				padding: '4px',
				fontFamily: 'system-ui, sans-serif',
				fontSize: '13px'
			},
			'.cm-spell-menu button': {
				textAlign: 'left',
				padding: '3px 8px',
				border: 'none',
				background: 'transparent',
				borderRadius: '4px',
				cursor: 'pointer',
				color: 'inherit'
			},
			'.cm-spell-menu button:hover': { background: 'rgba(127,127,127,0.18)' },
			'.cm-spell-menu .cm-spell-suggestion': { fontWeight: '600' },
			'.cm-spell-none': { padding: '3px 8px', opacity: '0.6' }
		})
	];
}
