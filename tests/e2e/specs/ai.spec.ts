import { expect, test } from '@playwright/test';

import { cursorOnLine, editor, newProject, signIn, someone, source, watchConsole } from './helpers';

// AI quick actions against the real server and a fake OpenRouter: answers
// stream into a dialog, edits apply only when accepted, compile errors are
// explained and fixed, and credits go down.

test('AI rephrases a selection and explains and fixes a compile error', async ({ page }) => {
	test.setTimeout(120_000);
	const problems = watchConsole(page);
	await signIn(page, someone('ida'));
	await newProject(page, 'AI paper');

	// The menu shows the credits of the free plan.
	const menu = page.getByRole('button', { name: 'AI', exact: true });
	await menu.click();
	await expect(page.getByRole('menu')).toContainText('100 credits left');
	await page.keyboard.press('Escape');

	// Select a sentence and rephrase it.
	await cursorOnLine(page, '\\end{document}');
	await page.keyboard.type('The answer is 42.\n');
	await editor(page).locator('.cm-line', { hasText: 'The answer is 42.' }).click();
	await page.keyboard.press('Home');
	await page.keyboard.press('Shift+End');
	await menu.click();
	await page.getByRole('menuitem', { name: 'Rephrase selection' }).click();
	const dialog = page.getByTestId('ai-dialog');
	await expect(dialog.getByTestId('ai-result')).toHaveText('The result is \\textbf{forty-two}.');
	await expect(dialog.getByTestId('ai-credits')).toContainText('Used 0.3 credits');
	// Nothing changes before Accept.
	expect(await source(page)).toContain('The answer is 42.');
	await dialog.getByRole('button', { name: 'Accept' }).click();
	await expect(dialog).toBeHidden();
	await expect.poll(() => source(page)).toContain('The result is \\textbf{forty-two}.');
	expect(await source(page)).not.toContain('The answer is 42.');

	// A compile error: explain it, then fix it.
	await cursorOnLine(page, 'The result is');
	await page.keyboard.type('\\undefinedcommand\n');
	await page.getByRole('button', { name: 'Compile', exact: true }).click();
	const log = page.getByTestId('log-panel');
	await expect(log.getByRole('button', { name: /Undefined control sequence/ }).first()).toBeVisible(
		{
			timeout: 60_000
		}
	);
	await log.getByRole('button', { name: 'Explain' }).first().click();
	await expect(dialog.getByTestId('ai-result')).toContainText(
		'LaTeX does not know the command \\undefinedcommand'
	);
	await dialog.getByRole('button', { name: 'Done' }).click();

	await log.getByRole('button', { name: 'Fix with AI' }).first().click();
	await expect(dialog.getByTestId('ai-result')).not.toContainText('\\undefinedcommand');
	await expect(dialog.getByTestId('ai-result')).toContainText('The result is');
	await dialog.getByRole('button', { name: 'Accept' }).click();
	await expect.poll(() => source(page)).not.toContain('\\undefinedcommand');
	await page.getByRole('button', { name: 'Compile', exact: true }).click();
	await expect(page.getByTestId('compile-status')).toHaveText('Compiled', { timeout: 60_000 });

	// Three calls at 0.25 credits each.
	await menu.click();
	await expect(page.getByRole('menu')).toContainText('99.3 credits left');
	await page.keyboard.press('Escape');

	expect(problems).toEqual([]);
});
