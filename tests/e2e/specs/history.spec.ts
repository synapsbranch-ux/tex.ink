import { expect, test } from '@playwright/test';

import { cursorOnLine, editor, newProject, signIn, someone, watchConsole } from './helpers';

test('label a version, compare it with now and restore a file', async ({ page }) => {
	const problems = watchConsole(page);
	await signIn(page, someone('hana'));
	await newProject(page, 'History paper');
	await cursorOnLine(page, '\\end{document}');
	await page.keyboard.insertText('First result.\n');

	await page.getByRole('tab', { name: 'History' }).click();
	const panel = page.getByTestId('history-panel');
	await expect(panel.getByTestId('history-version')).toHaveCount(1);
	await expect(panel.getByTestId('history-version').first()).toContainText('Project created');
	await panel.getByRole('button', { name: 'Label the current version' }).click();
	await panel.getByLabel('Version label').fill('First draft');
	await panel.getByRole('button', { name: 'Save' }).click();
	const labeled = panel.getByTestId('history-version').filter({ hasText: 'First draft' });
	await expect(labeled).toBeVisible();

	// Later work, then a look back at the draft.
	await cursorOnLine(page, '\\end{document}');
	await page.keyboard.insertText('A second result we may not keep.\n');
	await labeled.click();
	const view = page.getByTestId('history-view');
	await expect(view.getByRole('heading', { name: 'First draft' })).toBeVisible();
	await expect(view.getByTestId('history-file')).toContainText(['main.tex']);
	await expect(view.getByTestId('history-diff')).toContainText('First result.');

	await view.getByRole('button', { name: 'Vs. now' }).click();
	await expect(view.getByTestId('history-diff')).toContainText('A second result we may not keep.');
	await view.getByRole('button', { name: 'Restore this file' }).click();
	await expect(view).toContainText('The project is the same as this version.');
	await view.getByRole('button', { name: 'Close history' }).click();
	await expect(editor(page)).toContainText('First result.');
	await expect(editor(page)).not.toContainText('A second result');

	// The restore is itself a version, and the feed tells the story.
	await expect(panel.getByTestId('history-version').first()).toContainText(
		'Restored main.tex from version 2'
	);
	await panel.getByRole('tab', { name: 'Activity' }).click();
	const activity = panel.getByTestId('history-activity');
	await expect(activity).toContainText('restored main.tex from version 2');
	await expect(activity).toContainText('labeled version 2 “First draft”');
	expect(problems).toEqual([]);
});
