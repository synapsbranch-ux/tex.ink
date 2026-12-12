import { expect, test } from '@playwright/test';

import {
	cursorOnLine,
	editor,
	fakeGitHub,
	grantPlan,
	newProject,
	signIn,
	someone,
	watchConsole
} from './helpers';

test('connect GitHub, link a repository, pull, push and settle a conflict', async ({ page }) => {
	const problems = watchConsole(page);
	await fakeGitHub.reset();
	const user = someone('gita');
	await signIn(page, user);
	grantPlan(user, 'pro');
	await newProject(page, 'Synced thesis');

	// Connecting goes through GitHub and comes back to the GitHub panel.
	await page.getByRole('tab', { name: 'GitHub' }).click();
	const panel = page.getByTestId('git-panel');
	await panel.getByRole('button', { name: 'Connect GitHub' }).click();
	await expect(page).toHaveURL(/panel=github/);
	await expect(panel.getByLabel('Repository')).toBeVisible();
	await panel.getByLabel('Repository').selectOption({ label: 'octo-writer/thesis' });
	await expect(panel.getByLabel('Branch')).toHaveValue('main');
	await panel.getByRole('button', { name: 'Link repository' }).click();
	await expect(panel.getByTestId('git-repo')).toHaveText('octo-writer/thesis');

	// The first pull brings the branch in; the project's own files go out.
	await expect(panel.getByTestId('git-behind')).toBeVisible();
	await expect(panel.getByTestId('git-incoming')).toContainText('chapters/intro.tex');
	await expect(panel.getByTestId('git-outgoing')).toContainText('main.tex');
	await panel.getByRole('button', { name: 'Pull 2 from GitHub' }).click();
	await expect(panel.getByTestId('git-notice')).toContainText('Pulled 2 files from GitHub');
	await page.getByRole('tab', { name: 'Files' }).click();
	await expect(page.getByRole('treeitem', { name: /chapters/ })).toBeVisible();
	await expect(page.getByRole('treeitem', { name: /README\.md/ })).toBeVisible();
	await page.getByRole('tab', { name: 'GitHub' }).click();

	await panel.getByLabel('Commit message').fill('Start the thesis in TexInk');
	await panel.getByRole('button', { name: /^Push \d+ change/ }).click();
	await expect(panel.getByTestId('git-notice')).toContainText('Pushed');
	await expect(panel).toContainText('The project and the branch are the same.');
	const log = await fakeGitHub.log();
	expect(log[0]?.message).toBe('Start the thesis in TexInk');
	expect((await fakeGitHub.files())['main.tex']).toContain('\\documentclass');

	// Someone edits main.tex on GitHub while we edit it here.
	const remote = ((await fakeGitHub.files())['main.tex'] ?? '').replace(
		'\\end{document}',
		'Written on GitHub.\n\\end{document}'
	);
	await cursorOnLine(page, '\\end{document}');
	await page.keyboard.insertText('Written in TexInk.\n');
	await fakeGitHub.commit({ 'main.tex': remote });

	// The webhook tells the open editor; the conflict waits for a choice.
	const conflicts = panel.getByTestId('git-conflicts');
	await expect(conflicts).toContainText('main.tex', { timeout: 15_000 });
	await expect(panel.getByRole('button', { name: 'Choose for 1 conflict' })).toBeDisabled();
	await conflicts.getByTestId('git-change').click();
	await expect(panel.getByTestId('git-diff')).toContainText('Written on GitHub.');
	await expect(panel.getByTestId('git-diff')).toContainText('Written in TexInk.');
	await conflicts.getByRole('radio', { name: 'Take GitHub’s' }).click();
	await panel.getByRole('button', { name: 'Pull 1 from GitHub' }).click();
	await expect(panel.getByTestId('git-notice')).toContainText('Pulled 1 file from GitHub');
	await expect(editor(page)).toContainText('Written on GitHub.');
	await expect(editor(page)).not.toContainText('Written in TexInk.');

	// What was here before the pull is a version in History.
	await page.getByRole('tab', { name: 'History' }).click();
	await expect(page.getByTestId('history-version').first()).toContainText(
		'Before pull from octo-writer/thesis'
	);
	expect(problems).toEqual([]);
});
