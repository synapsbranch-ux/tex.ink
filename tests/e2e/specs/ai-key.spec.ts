import { expect, test } from '@playwright/test';

import { cursorOnLine, editor, newProject, signIn, someone, watchConsole } from './helpers';

// Bring your own AI key: a refused key is not saved, a good one is checked
// and then pays for the member's AI calls instead of credits; it can be
// turned off and deleted.

const KEY = 'sk-or-v1-e2e0123456789abcdef0123456789ab7c1d';

test('bring your own OpenRouter key', async ({ page }) => {
	test.setTimeout(90_000);
	const problems = watchConsole(page);
	await signIn(page, someone('kai'));

	await page.goto('/account/ai');
	const card = page.getByTestId('ai-key');
	const input = card.getByLabel('OpenRouter key');
	await input.fill('sk-or-v1-revoked-0000000000000000');
	await card.getByRole('button', { name: 'Check and save' }).click();
	await expect(page.getByRole('alert')).toContainText('OpenRouter does not accept this key');
	await expect(card.getByTestId('ai-key-hint')).toHaveCount(0);

	await input.fill(KEY);
	await card.getByRole('button', { name: 'Check and save' }).click();
	await expect(page.getByRole('status')).toContainText('OpenRouter accepted the key');
	await expect(card.getByTestId('ai-key-hint')).toHaveText('…7c1d');
	await expect(card).toContainText('In use');
	await expect(card.getByTestId('ai-key-details')).toContainText(
		'Spent on OpenRouter: $0.42 of $10.00'
	);
	// The key itself is never shown again.
	await expect(page.locator('body')).not.toContainText(KEY);

	// In the editor, AI is paid with the key.
	await page.goto('/projects');
	await newProject(page, 'Own key paper');
	await cursorOnLine(page, '\\end{document}');
	await page.keyboard.type('The answer is 42.\n');
	await editor(page).locator('.cm-line', { hasText: 'The answer is 42.' }).click();
	await page.keyboard.press('Home');
	await page.keyboard.press('Shift+End');
	await page.getByRole('button', { name: 'AI', exact: true }).click();
	await expect(page.getByRole('menu')).toContainText('Paid with your OpenRouter key');
	await page.getByRole('menuitem', { name: 'Rephrase selection' }).click();
	const dialog = page.getByTestId('ai-dialog');
	await expect(dialog.getByTestId('ai-result')).toHaveText('The result is \\textbf{forty-two}.');
	await expect(dialog.getByTestId('ai-credits')).toContainText('Paid with your OpenRouter key.');
	const last = await (await fetch('http://127.0.0.1:4466/_test/last-key')).json();
	expect(last.key).toBe(KEY);
	await dialog.getByRole('button', { name: 'Discard' }).click();

	// Off: credits pay again. Then delete.
	await page.goto('/account/ai');
	await card.getByRole('switch', { name: 'Use my key' }).click();
	await expect(card).toContainText('Off');
	await card.getByRole('button', { name: 'Delete' }).click();
	await expect(card.getByTestId('ai-key-hint')).toHaveCount(0);
	await expect(card.getByLabel('OpenRouter key')).toBeVisible();

	// The refused key answers 400: expected.
	expect(problems.filter((p) => !p.includes('400'))).toEqual([]);
});
