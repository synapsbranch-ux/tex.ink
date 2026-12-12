import { expect, test } from '@playwright/test';

import { cursorOnLine, editor, newProject, signIn, someone, source, watchConsole } from './helpers';

// The AI assistant against the real server, compiler and a fake model that
// plays an agent: it compiles, reads the error, fixes it in its working copy
// and compiles again. The fix arrives as a suggestion the user accepts.

test('the assistant fixes a compile error through a suggestion', async ({ page }) => {
	test.setTimeout(150_000);
	const problems = watchConsole(page);
	await signIn(page, someone('noor'));
	await newProject(page, 'Assisted paper');

	await cursorOnLine(page, '\\end{document}');
	await page.keyboard.insertText('\\undefinedcommand\n');
	await page.getByRole('button', { name: 'Compile', exact: true }).click();
	const log = page.getByTestId('log-panel');
	await expect(log.getByRole('button', { name: /Undefined control sequence/ }).first()).toBeVisible(
		{
			timeout: 60_000
		}
	);

	await page.getByRole('button', { name: 'Assistant' }).click();
	const assistant = page.getByTestId('assistant');
	await assistant.getByLabel('Message to the assistant').fill('Fix the compile errors');
	await assistant.getByRole('button', { name: 'Send' }).click();

	const answer = assistant.getByTestId('assistant-answer').last();
	await expect(answer.getByTestId('assistant-text')).toContainText('The document compiles now', {
		timeout: 90_000
	});
	const steps = answer.getByTestId('assistant-steps');
	await expect(steps).toContainText('Compiled with 1 error');
	await expect(steps).toContainText('Read main.tex');
	await expect(steps).toContainText('Edited main.tex');
	await expect(steps).toContainText('Compiled: 1 page');
	await expect(steps).toContainText('Suggested 1 change in main.tex');
	await expect(assistant.getByTestId('assistant-credits')).toContainText('Used');

	// The agent's own compiles did not replace the member's result, and the
	// text is unchanged until the suggestion is accepted.
	await expect(
		log.getByRole('button', { name: /Undefined control sequence/ }).first()
	).toBeVisible();
	expect(await source(page)).toContain('\\undefinedcommand');
	await expect(editor(page).locator('.cm-suggestion-delete')).toContainText('\\undefinedcommand');

	await assistant.getByRole('button', { name: 'Review 1 suggestion' }).click();
	const items = page.getByTestId('review-panel').getByTestId('suggestion');
	await expect(items).toHaveCount(1);
	await items.getByRole('button', { name: 'Accept' }).click();
	await expect(items).toHaveCount(0);
	await expect.poll(() => source(page)).not.toContain('\\undefinedcommand');
	await page.getByRole('button', { name: 'Compile', exact: true }).click();
	await expect(page.getByTestId('compile-status')).toHaveText('Compiled', { timeout: 60_000 });

	// The conversation is kept and can be reopened after a reload.
	await page.reload();
	await page.getByRole('button', { name: 'Assistant' }).click();
	await assistant
		.getByLabel('Conversation', { exact: true })
		.selectOption({ label: 'Fix the compile errors' });
	await expect(assistant.getByTestId('assistant-text').last()).toContainText(
		'The document compiles now'
	);

	expect(problems).toEqual([]);
});
