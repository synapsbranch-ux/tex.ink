import { expect, test, type Page } from '@playwright/test';

import { editor, emailedLink, newProject, signIn, someone, watchConsole } from './helpers';

// Project chat: messages reach the other member live, with a mention, an
// unread badge and a "New messages" line; edit and delete show for both;
// history survives a reload. Viewers chat too.

async function openChat(page: Page) {
	await page.getByRole('tab', { name: 'Chat', exact: true }).click();
	const panel = page.getByTestId('chat-panel');
	await expect(panel).toBeVisible();
	return panel;
}

test('project chat between two members', async ({ page, browser }) => {
	test.setTimeout(90_000);
	const problems = watchConsole(page);
	const maya = someone('maya');
	const zed = someone('zed');
	await signIn(page, maya);
	await newProject(page, 'Group paper');

	// Invite Zed as a viewer; Zed joins from the emailed link.
	await page.getByRole('button', { name: 'Share', exact: true }).click();
	const dialog = page.getByTestId('share-dialog');
	await dialog.getByTestId('invite-email').fill(`${zed}@example.com`);
	await dialog.getByTestId('invite-role').selectOption('viewer');
	await dialog.getByTestId('invite-submit').click();
	await expect(dialog.getByRole('status')).toContainText('Invitation sent');
	await page.keyboard.press('Escape');

	const zedContext = await browser.newContext();
	const zedPage = await zedContext.newPage();
	const zedProblems = watchConsole(zedPage);
	await zedPage.goto(emailedLink(`${zed}@example.com`, '/invite/'));
	await zedPage.getByRole('button', { name: 'Sign in', exact: true }).click();
	await zedPage.getByLabel('User').fill(zed);
	await zedPage.getByRole('button', { name: 'Continue' }).click();
	await zedPage.getByTestId('join-button').click();
	await expect(editor(zedPage)).toContainText('\\documentclass');

	// Maya opens the chat (empty) and writes to Zed with a mention.
	await page.reload();
	const chat = await openChat(page);
	await expect(chat).toContainText('No messages yet.');
	const box = chat.getByLabel('Message', { exact: true });
	await box.pressSequentially('Hi @Ze');
	await expect(
		page.getByRole('listbox', { name: 'Mention someone' }).getByRole('option')
	).toHaveCount(1);
	await page.keyboard.press('Enter');
	await expect(box).toHaveValue(/^Hi @Zed\w+ $/);
	await box.pressSequentially('can you check section 2?');
	await page.keyboard.press('Enter');
	await expect(box).toHaveValue('');
	const messages = chat.getByTestId('chat-message');
	await expect(messages).toHaveCount(1);
	await expect(messages.first().getByTestId('chat-body')).toHaveText(
		/^Hi @Zed\w+ can you check section 2\?$/
	);

	// Zed sees an unread badge without opening anything.
	await expect(zedPage.getByTestId('chat-unread')).toHaveText('1');
	const zedChat = await openChat(zedPage);
	await expect(zedPage.getByTestId('chat-unread')).toHaveCount(0);
	await expect(zedChat.getByTestId('chat-new-line')).toBeVisible();
	await expect(zedChat.getByTestId('chat-body').locator('span').first()).toHaveText(/^@Zed\w+$/);

	// Zed (a viewer) answers; Maya's open chat shows it live, with no badge.
	await zedChat.getByLabel('Message', { exact: true }).fill('On it');
	await zedChat.getByRole('button', { name: 'Send' }).click();
	await expect(messages).toHaveCount(2);
	await expect(messages.nth(1)).toContainText('On it');
	await expect(page.getByTestId('chat-unread')).toHaveCount(0);

	// Maya edits her message; Zed sees the change.
	await messages.first().hover();
	await messages.first().getByRole('button', { name: 'Edit message' }).click();
	const edit = chat.getByRole('textbox', { name: 'Edit message' });
	await edit.fill('Please check section 3.');
	await edit.press('Enter');
	const zedMessages = zedChat.getByTestId('chat-message');
	await expect(zedMessages.first().getByTestId('chat-body')).toHaveText(
		'Please check section 3.\u00a0(edited)'
	);

	// Zed deletes his own message; it disappears for Maya.
	await zedMessages.nth(1).hover();
	await zedMessages.nth(1).getByRole('button', { name: 'Delete message' }).click();
	await expect(messages).toHaveCount(1);
	await expect(zedMessages).toHaveCount(1);

	// The chat is stored and everything is read.
	await zedPage.reload();
	await expect(editor(zedPage)).toContainText('\\documentclass');
	await expect(zedPage.getByTestId('chat-unread')).toHaveCount(0);
	const again = await openChat(zedPage);
	await expect(again.getByTestId('chat-message')).toHaveCount(1);
	await expect(again.getByTestId('chat-new-line')).toHaveCount(0);

	expect(problems).toEqual([]);
	expect(zedProblems).toEqual([]);
	await zedContext.close();
});
