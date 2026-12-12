// Maps the account's editor preferences onto CodeMirror extensions. Each concern sits in
// its own compartment so a preference change reconfigures the open editor in place.
import { HighlightStyle, syntaxHighlighting } from '@codemirror/language';
import { Compartment, type Extension, StateEffect } from '@codemirror/state';
import { EditorView } from '@codemirror/view';
import { tags as t } from '@lezer/highlight';
import { emacs } from '@replit/codemirror-emacs';
import { vim } from '@replit/codemirror-vim';

export type FontFamily =
	'monospace' | 'jetbrains-mono' | 'fira-code' | 'source-code-pro' | 'ibm-plex-mono';
export type SyntaxTheme = 'default' | 'solarized' | 'one' | 'github' | 'dracula';
export type Keymap = 'default' | 'vim' | 'emacs';

/** The subset of the account preferences (`GET /me/preferences`) the editor applies. */
export interface EditorSettings {
	font_family: FontFamily;
	font_size: number;
	line_height: number;
	syntax_theme: SyntaxTheme;
	keymap: Keymap;
	line_wrapping: boolean;
	/** Resolved appearance: the app turns `system` into light or dark. */
	dark: boolean;
}

export const DEFAULT_SETTINGS: EditorSettings = {
	font_family: 'monospace',
	font_size: 14,
	line_height: 1.5,
	syntax_theme: 'default',
	keymap: 'default',
	line_wrapping: true,
	dark: false
};

const FONT_STACKS: Record<FontFamily, string> = {
	monospace: 'ui-monospace, SFMono-Regular, Menlo, Consolas, monospace',
	'jetbrains-mono': '"JetBrains Mono", ui-monospace, monospace',
	'fira-code': '"Fira Code", ui-monospace, monospace',
	'source-code-pro': '"Source Code Pro", ui-monospace, monospace',
	'ibm-plex-mono': '"IBM Plex Mono", ui-monospace, monospace'
};

export function fontStack(family: FontFamily): string {
	return FONT_STACKS[family] ?? FONT_STACKS.monospace;
}

interface Palette {
	bg: string;
	fg: string;
	gutter: string;
	selection: string;
	cursor: string;
	command: string;
	keyword: string;
	env: string;
	comment: string;
	math: string;
	delimiter: string;
	bracket: string;
}

// Our own palettes in the spirit of each named scheme, light then dark.
const PALETTES: Record<SyntaxTheme, [Palette, Palette]> = {
	default: [
		{
			bg: '#ffffff',
			fg: '#1f2328',
			gutter: '#8c959f',
			selection: '#cfe3ff',
			cursor: '#1f2328',
			command: '#0550ae',
			keyword: '#8250df',
			env: '#953800',
			comment: '#6e7781',
			math: '#116329',
			delimiter: '#cf222e',
			bracket: '#57606a'
		},
		{
			bg: '#16181d',
			fg: '#e6e6e6',
			gutter: '#6b7280',
			selection: '#2c3e5c',
			cursor: '#e6e6e6',
			command: '#7cc4ff',
			keyword: '#c9a5ff',
			env: '#ffb86b',
			comment: '#7d8590',
			math: '#8fd694',
			delimiter: '#ff8a8a',
			bracket: '#9aa3ad'
		}
	],
	solarized: [
		{
			bg: '#fdf6e3',
			fg: '#586e75',
			gutter: '#93a1a1',
			selection: '#eee8d5',
			cursor: '#586e75',
			command: '#268bd2',
			keyword: '#859900',
			env: '#b58900',
			comment: '#93a1a1',
			math: '#2aa198',
			delimiter: '#dc322f',
			bracket: '#657b83'
		},
		{
			bg: '#002b36',
			fg: '#93a1a1',
			gutter: '#586e75',
			selection: '#073642',
			cursor: '#93a1a1',
			command: '#268bd2',
			keyword: '#859900',
			env: '#b58900',
			comment: '#586e75',
			math: '#2aa198',
			delimiter: '#dc322f',
			bracket: '#839496'
		}
	],
	one: [
		{
			bg: '#fafafa',
			fg: '#383a42',
			gutter: '#9d9d9f',
			selection: '#e5e5e6',
			cursor: '#526fff',
			command: '#4078f2',
			keyword: '#a626a4',
			env: '#c18401',
			comment: '#a0a1a7',
			math: '#50a14f',
			delimiter: '#e45649',
			bracket: '#696c77'
		},
		{
			bg: '#282c34',
			fg: '#abb2bf',
			gutter: '#636d83',
			selection: '#3e4451',
			cursor: '#528bff',
			command: '#61afef',
			keyword: '#c678dd',
			env: '#e5c07b',
			comment: '#7f848e',
			math: '#98c379',
			delimiter: '#e06c75',
			bracket: '#abb2bf'
		}
	],
	github: [
		{
			bg: '#ffffff',
			fg: '#24292f',
			gutter: '#8c959f',
			selection: '#ddf4ff',
			cursor: '#24292f',
			command: '#0550ae',
			keyword: '#cf222e',
			env: '#953800',
			comment: '#6e7781',
			math: '#0a3069',
			delimiter: '#8250df',
			bracket: '#57606a'
		},
		{
			bg: '#0d1117',
			fg: '#c9d1d9',
			gutter: '#6e7681',
			selection: '#264f78',
			cursor: '#c9d1d9',
			command: '#79c0ff',
			keyword: '#ff7b72',
			env: '#ffa657',
			comment: '#8b949e',
			math: '#a5d6ff',
			delimiter: '#d2a8ff',
			bracket: '#8b949e'
		}
	],
	dracula: [
		{
			bg: '#f8f8f2',
			fg: '#282a36',
			gutter: '#6272a4',
			selection: '#e0e0f0',
			cursor: '#282a36',
			command: '#7c4dbd',
			keyword: '#c2187a',
			env: '#a35f00',
			comment: '#6272a4',
			math: '#1f8a3b',
			delimiter: '#d0342c',
			bracket: '#44475a'
		},
		{
			bg: '#282a36',
			fg: '#f8f8f2',
			gutter: '#6272a4',
			selection: '#44475a',
			cursor: '#f8f8f2',
			command: '#8be9fd',
			keyword: '#ff79c6',
			env: '#ffb86c',
			comment: '#6272a4',
			math: '#50fa7b',
			delimiter: '#ff5555',
			bracket: '#bd93f9'
		}
	]
};

export function palette(theme: SyntaxTheme, dark: boolean): Palette {
	const pair = PALETTES[theme] ?? PALETTES.default;
	return pair[dark ? 1 : 0];
}

function themeExtension(s: EditorSettings): Extension {
	const p = palette(s.syntax_theme, s.dark);
	const view = EditorView.theme(
		{
			'&': {
				color: p.fg,
				backgroundColor: p.bg,
				fontSize: `${s.font_size}px`,
				height: '100%'
			},
			'.cm-scroller': { fontFamily: fontStack(s.font_family), lineHeight: String(s.line_height) },
			'.cm-content': { caretColor: p.cursor },
			'.cm-cursor, .cm-dropCursor': { borderLeftColor: p.cursor },
			'&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground, .cm-selectionBackground':
				{ backgroundColor: p.selection },
			'.cm-gutters': { backgroundColor: p.bg, color: p.gutter, border: 'none' },
			'.cm-activeLine, .cm-activeLineGutter': { backgroundColor: `${p.selection}55` }
		},
		{ dark: s.dark }
	);
	const highlight = HighlightStyle.define([
		{ tag: t.function(t.variableName), color: p.command },
		{ tag: t.keyword, color: p.keyword, fontWeight: '600' },
		{ tag: t.className, color: p.env },
		{ tag: t.lineComment, color: p.comment, fontStyle: 'italic' },
		{ tag: t.special(t.string), color: p.math },
		{ tag: t.processingInstruction, color: p.delimiter },
		{ tag: [t.brace, t.squareBracket], color: p.bracket }
	]);
	return [view, syntaxHighlighting(highlight)];
}

function keymapExtension(k: Keymap): Extension {
	if (k === 'vim') return vim();
	if (k === 'emacs') return emacs();
	return [];
}

/**
 * Holds the compartments of one editor. `extension(settings)` goes into the initial
 * state; `update(view, settings)` reconfigures only what changed.
 */
export class EditorSettingsController {
	private readonly theme = new Compartment();
	private readonly keys = new Compartment();
	private readonly wrap = new Compartment();
	private current: EditorSettings = DEFAULT_SETTINGS;

	extension(settings: EditorSettings): Extension {
		this.current = settings;
		return [
			// Keymaps such as vim must come before the default bindings to take precedence.
			this.keys.of(keymapExtension(settings.keymap)),
			this.theme.of(themeExtension(settings)),
			this.wrap.of(settings.line_wrapping ? EditorView.lineWrapping : [])
		];
	}

	update(view: EditorView, settings: EditorSettings): void {
		const prev = this.current;
		this.current = settings;
		const effects: StateEffect<unknown>[] = [];
		if (prev.keymap !== settings.keymap) {
			effects.push(this.keys.reconfigure(keymapExtension(settings.keymap)));
		}
		if (prev.line_wrapping !== settings.line_wrapping) {
			effects.push(this.wrap.reconfigure(settings.line_wrapping ? EditorView.lineWrapping : []));
		}
		if (
			prev.font_family !== settings.font_family ||
			prev.font_size !== settings.font_size ||
			prev.line_height !== settings.line_height ||
			prev.syntax_theme !== settings.syntax_theme ||
			prev.dark !== settings.dark
		) {
			effects.push(this.theme.reconfigure(themeExtension(settings)));
		}
		if (effects.length > 0) view.dispatch({ effects });
	}
}
