import { expect, test } from '@playwright/test';

import { cli, editor, newProject, signIn, someone, watchConsole } from './helpers';

// Notifications: an invitation and a chat mention light up the bell live,
// a click opens the chat, mark all read, preferences, and a system banner
// published by an operator appears in every open tab.

test('notifications and banners', async ({ page, browser }) => {
	test.setTimeout(90_000);
	const problems = watchConsole(page);
	const maya = someone('maya');
	const zed = someone('zed');

	// Zed has an account and waits on the dashboard.
	const zedContext = await browser.newContext();
	const zedPage = await zedContext.newPage();
	const zedProblems = watchConsole(zedPage);
	await signIn(zedPage, zed);
	const bell = zedPage.getByTestId('notification-bell');
	await expect(bell).toBeVisible();
	await expect(zedPage.getByTestId('notification-count')).toHaveCount(0);

	// Maya invites him: his bell shows it at once.
	await signIn(page, maya);
	await newProject(page, 'Group paper');
	await page.getByRole('button', { name: 'Share', exact: true }).click();
	const dialog = page.getByTestId('share-dialog');
	await dialog.getByTestId('invite-email').fill(`${zed}@example.com`);
	await dialog.getByTestId('invite-role').selectOption('editor');
	await dialog.getByTestId('invite-submit').click();
	await expect(dialog.getByRole('status')).toContainText('Invitation sent');
	await page.keyboard.press('Escape');
	await expect(zedPage.getByTestId('notification-count')).toHaveText('1');
	await bell.click();
	const list = zedPage.getByTestId('notification-list');
	await expect(list.getByTestId('notification').first()).toContainText(
		/invited you to “Group paper”/
	);
	await list.getByTestId('notification').first().click();
	await expect(zedPage.getByTestId('notification-count')).toHaveCount(0);
	await zedPage.getByRole('button', { name: 'Accept' }).first().click();
	await expect(zedPage).toHaveURL(/\/project\//);
	await expect(editor(zedPage)).toContainText('\\documentclass');

	// Maya mentions him in the chat; he follows the notification to it.
	await page.reload();
	await page.getByRole('tab', { name: 'Chat', exact: true }).click();
	const box = page.getByLabel('Message', { exact: true });
	await box.pressSequentially('Look at this @Ze');
	await expect(
		page.getByRole('listbox', { name: 'Mention someone' }).getByRole('option')
	).toHaveCount(1);
	await page.keyboard.press('Enter');
	await expect(box).toHaveValue(/@Zed\w+ $/);
	await box.press('Enter');
	await expect(page.getByTestId('chat-message')).toHaveCount(1);
	await expect(zedPage.getByTestId('notification-count')).toHaveText('1');
	await zedPage.getByTestId('notification-bell').click();
	await zedPage
		.getByTestId('notification')
		.filter({ hasText: 'mentioned you in the chat' })
		.click();
	await expect(zedPage).toHaveURL(/panel=chat/);
	await expect(zedPage.getByTestId('chat-panel')).toBeVisible();
	await expect(zedPage.getByTestId('chat-message')).toContainText('Look at this');

	await page.goto('/projects');

	// Preferences are saved.
	await zedPage.goto('/account/notifications');
	const prefs = zedPage.getByTestId('notification-prefs');
	const mentionEmail = prefs.getByRole('switch', { name: 'Mentions by email' });
	await expect(mentionEmail).toBeChecked();
	await mentionEmail.click();
	await expect(zedPage.getByRole('status')).toHaveText('Saved.');
	await zedPage.reload();
	await expect(prefs.getByRole('switch', { name: 'Mentions by email' })).not.toBeChecked();
	await expect(prefs.getByRole('switch', { name: 'Billing in the app' })).toBeDisabled();

	// An operator publishes a banner: both open tabs show it live.
	cli('banners', 'publish', 'Maintenance tonight at 22:00 UTC.', '--level', 'warning');
	await expect(page.getByTestId('system-banner')).toContainText('Maintenance tonight');
	await expect(zedPage.getByTestId('system-banner')).toContainText('Maintenance tonight');
	await page.getByTestId('system-banner').getByRole('button', { name: 'Dismiss' }).click();
	await expect(page.getByTestId('system-banner')).toHaveCount(0);
	cli('banners', 'clear');
	await expect(zedPage.getByTestId('system-banner')).toHaveCount(0);

	expect(problems).toEqual([]);
	expect(zedProblems).toEqual([]);
	await zedContext.close();
});
