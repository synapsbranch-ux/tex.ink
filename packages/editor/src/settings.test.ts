import { EditorState } from '@codemirror/state';
import { EditorView } from '@codemirror/view';
import { getCM } from '@replit/codemirror-vim';
import { describe, expect, it } from 'vitest';

import { DEFAULT_SETTINGS, EditorSettingsController, fontStack, palette } from './settings';

describe('editor settings', () => {
	it('applies font, size and line height', () => {
		const c = new EditorSettingsController();
		const view = new EditorView({
			state: EditorState.create({
				doc: 'x',
				extensions: c.extension({ ...DEFAULT_SETTINGS, font_family: 'fira-code', font_size: 18 })
			})
		});
		document.body.append(view.dom);
		const style = getComputedStyle(view.dom);
		expect(style.fontSize).toBe('18px');
		expect(getComputedStyle(view.scrollDOM).fontFamily).toContain('Fira Code');
		expect(view.dom.querySelector('.cm-lineWrapping')).not.toBeNull();
		view.destroy();
	});

	it('reconfigures keymap, wrapping and theme in place', () => {
		const c = new EditorSettingsController();
		const view = new EditorView({
			state: EditorState.create({ doc: 'x', extensions: c.extension(DEFAULT_SETTINGS) })
		});
		expect(getCM(view)).toBeNull();
		c.update(view, { ...DEFAULT_SETTINGS, keymap: 'vim', line_wrapping: false, dark: true });
		expect(getCM(view)).not.toBeNull();
		expect(view.contentDOM.classList.contains('cm-lineWrapping')).toBe(false);
		expect(view.state.facet(EditorView.darkTheme)).toBe(true);
		c.update(view, { ...DEFAULT_SETTINGS });
		expect(getCM(view)).toBeNull();
		expect(view.state.facet(EditorView.darkTheme)).toBe(false);
		view.destroy();
	});

	it('has a light and dark palette for every theme', () => {
		for (const theme of ['default', 'solarized', 'one', 'github', 'dracula'] as const) {
			expect(palette(theme, false).bg).not.toBe(palette(theme, true).bg);
		}
		expect(fontStack('monospace')).toContain('monospace');
	});
});
