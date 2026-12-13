import { expect, test } from '@playwright/test';

import { cursorOnLine, editor, newProject, signIn, someone, source, watchConsole } from './helpers';

// Spellcheck with Hunspell (WebAssembly) in a worker, under the strict CSP:
// prose is checked, LaTeX is not, suggestions replace a word, and the
// personal dictionary is kept on the server.

test('misspelled prose is underlined, fixed and learned', async ({ page }) => {
	const problems = watchConsole(page);
	await signIn(page, someone('lea'));
	await newProject(page, 'Spelled paper');

	await cursorOnLine(page, '\\end{document}');
	await page.keyboard.insertText(
		'This sentense has a typo. \\label{sec:mispeled} $x = wrogn$ Texinkly works.\n'
	);
	const errors = editor(page).locator('.cm-spell-error');
	await expect(errors).toHaveText(['sentense', 'Texinkly'], { timeout: 15_000 });

	// Right-click offers suggestions; picking one replaces the word.
	await errors.first().click({ button: 'right' });
	const menu = page.getByRole('menu', { name: 'Spelling of sentense' });
	await expect(menu).toBeVisible();
	await menu.getByRole('menuitem', { name: 'sentence', exact: true }).click();
	await expect.poll(() => source(page)).toContain('This sentence has a typo.');
	await expect(errors).toHaveText(['Texinkly']);

	// Adding a word to the personal dictionary keeps it after a reload.
	await errors.first().click({ button: 'right' });
	await page.getByRole('menuitem', { name: 'Add to dictionary' }).click();
	await expect(errors).toHaveCount(0);
	await page.reload();
	await expect(editor(page)).toContainText('Texinkly works');
	// The offline copy shows first; typing waits until the editor is live again.
	await expect(editor(page)).toHaveAttribute('aria-readonly', 'false');
	await cursorOnLine(page, '\\end{document}');
	await page.keyboard.insertText('Anothr Texinkly.\n');
	await expect(errors).toHaveText(['Anothr'], { timeout: 15_000 });

	expect(problems).toEqual([]);
});
