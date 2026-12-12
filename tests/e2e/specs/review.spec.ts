import { expect, test } from '@playwright/test';

import { cursorOnLine, editor, newProject, signIn, someone, source, watchConsole } from './helpers';

// Track changes: in Suggesting mode typing becomes suggestions that leave the
// text alone until accepted; AI edits can arrive as suggestions too.

test('suggestions are recorded, accepted and rejected', async ({ page }) => {
	test.setTimeout(90_000);
	const problems = watchConsole(page);
	await signIn(page, someone('rosa'));
	await newProject(page, 'Reviewed paper');

	// A sentence typed directly, then a suggested addition.
	await cursorOnLine(page, '\\end{document}');
	await page.keyboard.type('Plain text.\n');
	await page.getByRole('button', { name: 'Suggesting' }).click();
	await expect(page.getByRole('button', { name: 'Suggesting' })).toHaveAttribute(
		'aria-pressed',
		'true'
	);
	await cursorOnLine(page, 'Plain text.');
	await page.keyboard.press('End');
	await page.keyboard.type(' Extra words.');
	const inserted = editor(page).locator('.cm-suggestion-insert');
	await expect(inserted).toHaveText(' Extra words.');
	await expect(page.getByTestId('review-count')).toHaveText('1');

	// A suggested deletion of "Plain ".
	await cursorOnLine(page, 'Plain text.');
	for (let i = 0; i < 6; i++) await page.keyboard.press('Delete');
	await expect(editor(page).locator('.cm-suggestion-delete')).toHaveText('Plain ');
	await expect(page.getByTestId('review-count')).toHaveText('2');

	// The review panel lists both; accept the addition, reject the deletion.
	await page.getByRole('tab', { name: /Review/ }).click();
	const panel = page.getByTestId('review-panel');
	const items = panel.getByTestId('suggestion');
	await expect(items).toHaveCount(2);
	await items.filter({ hasText: 'Extra words.' }).getByRole('button', { name: 'Accept' }).click();
	await expect(inserted).toHaveCount(0);
	await items.filter({ hasText: 'Plain' }).getByRole('button', { name: 'Reject' }).click();
	await expect(items).toHaveCount(0);
	await expect(editor(page).locator('.cm-suggestion-delete')).toHaveCount(0);
	expect(await source(page)).toContain('Plain text. Extra words.');

	// Back to editing: typing changes the text directly again.
	await page.getByRole('button', { name: 'Editing' }).click();
	await cursorOnLine(page, 'Plain text.');
	await page.keyboard.type('Now ');
	await expect.poll(() => source(page)).toContain('Now Plain text. Extra words.');
	await expect(page.getByTestId('review-count')).toHaveCount(0);

	// An AI rephrase added as a suggestion, then accepted with Accept all.
	await cursorOnLine(page, '\\end{document}');
	await page.keyboard.type('The answer is 42.\n');
	await editor(page).locator('.cm-line', { hasText: 'The answer is 42.' }).click();
	await page.keyboard.press('Home');
	await page.keyboard.press('Shift+End');
	await page.getByRole('button', { name: 'AI', exact: true }).click();
	await page.getByRole('menuitem', { name: 'Rephrase selection' }).click();
	const dialog = page.getByTestId('ai-dialog');
	await expect(dialog.getByTestId('ai-result')).toHaveText('The result is \\textbf{forty-two}.');
	await dialog.getByRole('button', { name: 'Add as suggestion' }).click();
	await expect(dialog).toBeHidden();
	await expect(items).toHaveCount(1);
	await expect(items).toContainText('The answer is 42.');
	await expect(items).toContainText('The result is \\textbf{forty-two}.');
	await panel.getByRole('button', { name: 'Accept all' }).click();
	await expect(items).toHaveCount(0);
	await expect.poll(() => source(page)).toContain('The result is \\textbf{forty-two}.');
	expect(await source(page)).not.toContain('The answer is 42.');

	// Accepted text survives a reload (it reached the server).
	await page.reload();
	await expect(editor(page)).toContainText('Now Plain text. Extra words.');
	await expect(editor(page)).toContainText('The result is \\textbf{forty-two}.');

	expect(problems).toEqual([]);
});
