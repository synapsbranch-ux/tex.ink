import { expect, test } from '@playwright/test';

import { cursorOnLine, editor, newProject, signIn, someone, watchConsole } from './helpers';

// Review comments: start a thread on selected text, mention a member,
// reply, edit, resolve, reopen and delete; threads survive a reload.

test('comment threads on the text', async ({ page }) => {
	test.setTimeout(90_000);
	const problems = watchConsole(page);
	await signIn(page, someone('cora'));
	await newProject(page, 'Commented paper');

	await cursorOnLine(page, '\\end{document}');
	await page.keyboard.insertText('The results are surprising.\n');
	await cursorOnLine(page, 'The results are surprising.');
	await page.keyboard.press('Shift+End');
	await page.getByRole('button', { name: 'Add comment' }).click();

	// The box opens in the Review tab with the quoted text; @ lists members.
	const draft = page.getByTestId('comment-draft');
	await expect(draft).toContainText('The results are surprising.');
	const box = draft.getByLabel('New comment');
	await expect(box).toBeFocused();
	await box.pressSequentially('Needs a citation, @');
	const mentions = page.getByRole('listbox', { name: 'Mention someone' });
	await expect(mentions.getByRole('option')).toHaveCount(1);
	await page.keyboard.press('Enter');
	await expect(box).toHaveValue(/^Needs a citation, @Cora\w+ $/);
	await draft.getByRole('button', { name: 'Comment', exact: true }).click();

	const thread = page.getByTestId('comment-thread');
	await expect(thread).toHaveCount(1);
	await expect(thread.getByTestId('comment-body')).toHaveText(/Needs a citation, @Cora\w+/);
	await expect(editor(page).locator('.cm-comment')).toHaveText('The results are surprising.');
	await expect(page.getByTestId('review-count')).toHaveText('1');

	// Reply, then edit the reply.
	await thread.getByLabel('Reply').fill('Added \\cite{smith}.');
	await thread.getByRole('button', { name: 'Reply', exact: true }).click();
	await expect(thread.getByTestId('comment')).toHaveCount(2);
	await thread.getByRole('button', { name: 'Edit comment' }).nth(1).click();
	const edit = thread.getByRole('textbox', { name: 'Edit comment' });
	await edit.fill('Added \\cite{smith2020}.');
	await thread.getByRole('button', { name: 'Save' }).click();
	await expect(thread.getByTestId('comment').nth(1)).toContainText('edited');
	await expect(thread.getByTestId('comment-body').nth(1)).toHaveText('Added \\cite{smith2020}.');

	// Threads are stored: they come back after a reload.
	await page.reload();
	await page.getByRole('tab', { name: /Review/ }).click();
	await expect(thread.getByTestId('comment')).toHaveCount(2);
	await expect(editor(page).locator('.cm-comment')).toHaveText('The results are surprising.');

	// Resolve hides the thread and its highlight; reopen brings them back.
	await thread.getByRole('button', { name: 'Resolve' }).click();
	await expect(thread).toHaveCount(0);
	await expect(editor(page).locator('.cm-comment')).toHaveCount(0);
	await page.getByLabel(/Show resolved/).check();
	await expect(thread.getByTestId('resolved-by')).toContainText('Resolved by Cora');
	await thread.getByRole('button', { name: 'Reopen' }).click();
	await expect(thread.getByTestId('resolved-by')).toHaveCount(0);
	await expect(editor(page).locator('.cm-comment')).toHaveCount(1);

	// Deleting the thread removes it everywhere.
	await thread.getByRole('button', { name: 'Delete thread' }).click();
	await expect(thread).toHaveCount(0);
	await expect(editor(page).locator('.cm-comment')).toHaveCount(0);

	expect(problems).toEqual([]);
});
