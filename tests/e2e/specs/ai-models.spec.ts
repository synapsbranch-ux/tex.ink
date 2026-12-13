import { expect, test } from '@playwright/test';

import { cursorOnLine, editor, newProject, signIn, someone, watchConsole } from './helpers';

// Choosing AI models: the account page lists models with their makers, a
// choice for quick edits reaches OpenRouter, the assistant's prompt box
// switches its model, and Default goes back.

async function lastModel(): Promise<string> {
	return (await (await fetch('http://127.0.0.1:4466/_test/last-key')).json()).model;
}

test('choose AI models', async ({ page }) => {
	test.setTimeout(90_000);
	const problems = watchConsole(page);
	await signIn(page, someone('mo'));

	// The account menu and side navigation lead to the AI page.
	await page.getByRole('button', { name: 'Account menu' }).click();
	await page.getByRole('menuitem', { name: 'AI models and key' }).click();
	await expect(page).toHaveURL(/\/account\/ai$/);
	await expect(page.getByRole('navigation', { name: 'Account' }).locator('svg')).toHaveCount(10);

	const models = page.getByTestId('ai-models');
	await expect(models).toContainText('Assistant and agent');
	await expect(page.getByTestId('model-picker-quick')).toContainText('Default');

	// Quick edits: Claude Sonnet 5.5. Images list only image models.
	await page.getByTestId('model-picker-quick').click();
	await expect(page.getByTestId('model-option').filter({ hasText: 'Nano Banana' })).toHaveCount(0);
	await page.getByTestId('model-option').filter({ hasText: 'Claude Sonnet 5.5' }).click();
	await expect(page.getByTestId('model-picker-quick-value')).toHaveText('Claude Sonnet 5.5');
	await page.getByTestId('model-picker-image').click();
	const imageOptions = page.getByTestId('model-option');
	await expect(imageOptions.filter({ hasText: 'Nano Banana Pro' })).toHaveCount(1);
	await expect(imageOptions.filter({ hasText: 'Claude' })).toHaveCount(0);
	await imageOptions.filter({ hasText: 'Nano Banana Pro' }).click();
	await expect(page.getByTestId('model-picker-image-value')).toHaveText('Nano Banana Pro');
	// Without an own key there is no free-form model.
	await page.getByTestId('model-picker-agent').click();
	await expect(page.getByRole('menuitem', { name: 'Other OpenRouter model…' })).toHaveCount(0);
	await page.keyboard.press('Escape');

	// Saved: still there after a reload.
	await page.reload();
	await expect(page.getByTestId('model-picker-quick-value')).toHaveText('Claude Sonnet 5.5');

	// A quick edit uses it.
	await page.goto('/projects');
	await newProject(page, 'Models paper');
	await cursorOnLine(page, '\\end{document}');
	await page.keyboard.type('The answer is 42.\n');
	await editor(page).locator('.cm-line', { hasText: 'The answer is 42.' }).click();
	await page.keyboard.press('Home');
	await page.keyboard.press('Shift+End');
	await page.getByRole('button', { name: 'AI', exact: true }).click();
	await page.getByRole('menuitem', { name: 'Rephrase selection' }).click();
	const dialog = page.getByTestId('ai-dialog');
	await expect(dialog.getByTestId('ai-result')).not.toBeEmpty();
	await expect.poll(lastModel).toBe('anthropic/claude-sonnet-5.5');
	await dialog.getByRole('button', { name: 'Discard' }).click();

	// The assistant's prompt box switches the assistant's model.
	await page.getByRole('button', { name: 'Assistant', exact: true }).click();
	const picker = page.getByTestId('model-picker-agent');
	await expect(picker).toBeVisible();
	await picker.click();
	await page.getByTestId('model-option').filter({ hasText: 'Gemini 4 Hydrogen' }).click();
	await expect(picker).toHaveAttribute('title', 'Model: Gemini 4 Hydrogen');

	// Default goes back.
	await page.goto('/account/ai');
	await expect(page.getByTestId('model-picker-agent-value')).toHaveText('Gemini 4 Hydrogen');
	await page.getByTestId('model-picker-agent').click();
	await page.getByRole('menuitem', { name: /^Default/ }).click();
	await expect(page.getByTestId('model-picker-agent')).toContainText('Default');

	expect(problems).toEqual([]);
});
