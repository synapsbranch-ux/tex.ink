import { expect, test } from '@playwright/test';

import { cursorOnLine, editor, newProject, signIn, someone, source, watchConsole } from './helpers';

// The AI assistant against the real server, compiler and a fake model that
// plays an agent: it compiles, reads the error, fixes it and compiles again.
// In agent mode the fix is written into the document live and can be undone
// in one step; in suggest mode it arrives as a suggestion to accept.

test('the assistant fixes a compile error live, then as a suggestion', async ({ page }) => {
	test.setTimeout(180_000);
	const problems = watchConsole(page);
	await signIn(page, someone('noor'));
	await newProject(page, 'Assisted paper');

	await cursorOnLine(page, '\\end{document}');
	await page.keyboard.insertText('\\undefinedcommand\n');
	await page.getByRole('button', { name: 'Compile', exact: true }).click();
	const log = page.getByTestId('log-panel');
	await expect(log.getByRole('button', { name: /Undefined control sequence/ }).first()).toBeVisible(
		{ timeout: 60_000 }
	);

	// Agent mode (the default): the fix lands in the document as it is made.
	await page.getByRole('button', { name: 'Assistant' }).click();
	const assistant = page.getByTestId('assistant');
	await expect(assistant.getByRole('button', { name: 'Mode: Agent' })).toBeVisible();
	await assistant.getByLabel('Message to the assistant').fill('Fix the compile errors');
	await assistant.getByLabel('Message to the assistant').press('Enter');

	const answer = assistant.getByTestId('assistant-answer').last();
	await expect(answer.getByTestId('assistant-text')).toContainText('The document compiles now', {
		timeout: 90_000
	});
	const steps = answer.getByTestId('assistant-steps');
	await expect(steps).toContainText('Compiled with 1 error');
	await expect(steps).toContainText('Read main.tex');
	await expect(steps).toContainText('Edited main.tex');
	await expect(steps).toContainText('Compiled: 1 page');
	// The edit row shows its line counts and, opened, the change itself.
	const edit = steps.getByTestId('assistant-step').filter({ hasText: 'Edited main.tex' });
	await expect(edit).toContainText('−1');
	await edit.getByRole('button', { name: 'Show the change' }).click();
	await expect(edit).toContainText('-\\undefinedcommand');
	await expect(assistant.getByTestId('assistant-credits')).toContainText('Used');
	await expect.poll(() => source(page)).not.toContain('\\undefinedcommand');
	await expect(editor(page).locator('.cm-suggestion-delete')).toHaveCount(0);

	// One click puts it back.
	const changes = answer.getByTestId('assistant-changes');
	await expect(changes).toContainText('Changed main.tex');
	await changes.getByRole('button', { name: 'Undo' }).click();
	await expect(changes).toContainText('Changes undone');
	await expect.poll(() => source(page)).toContain('\\undefinedcommand');

	// Suggest mode: the same fix waits as a suggestion.
	await assistant.getByRole('button', { name: 'Mode: Agent' }).click();
	await page.getByRole('menuitem', { name: /Suggest/ }).click();
	await expect(assistant.getByRole('button', { name: 'Mode: Suggest' })).toBeVisible();
	await assistant.getByLabel('Message to the assistant').fill('Fix the compile errors again');
	await assistant.getByRole('button', { name: 'Send' }).click();
	const second = assistant.getByTestId('assistant-answer').nth(1);
	await expect(second.getByTestId('assistant-text')).toContainText('The document compiles now', {
		timeout: 90_000
	});
	// The agent's own compiles did not replace the member's result, and the
	// text is unchanged until the suggestion is accepted.
	await expect(
		log.getByRole('button', { name: /Undefined control sequence/ }).first()
	).toBeVisible();
	expect(await source(page)).toContain('\\undefinedcommand');
	await expect(editor(page).locator('.cm-suggestion-delete')).toContainText('\\undefinedcommand');
	await second.getByRole('button', { name: 'Review 1 suggestion' }).click();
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
	await assistant.getByRole('button', { name: 'Conversation history' }).click();
	await assistant
		.getByRole('button', { name: /^Fix the compile errors/ })
		.first()
		.click();
	await expect(assistant.getByTestId('assistant-text').last()).toContainText(
		'The document compiles now'
	);
	await expect(assistant.getByTestId('assistant-changes').first()).toContainText('Changes undone');

	expect(problems).toEqual([]);
});
