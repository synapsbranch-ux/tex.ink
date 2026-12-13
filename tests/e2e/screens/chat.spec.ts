import { expect, test } from '@playwright/test';

import { editor, emailedLink, newProject, signIn, someone } from '../specs/helpers';

// Project chat screenshots: the unread badge, the panel on desktop, and the
// chat on a phone.

const dir = `${process.env.SCREENS_DIR ?? 'screens-output'}/chat`;

test('project chat screenshots', async ({ page, browser }) => {
	test.setTimeout(120_000);
	await page.setViewportSize({ width: 1440, height: 900 });
	const maya = someone('maya');
	const zed = someone('zed');
	await signIn(page, maya);
	await newProject(page, 'Wind forecasting paper');
	await page.getByRole('button', { name: 'Share', exact: true }).click();
	const dialog = page.getByTestId('share-dialog');
	await dialog.getByTestId('invite-email').fill(`${zed}@example.com`);
	await dialog.getByTestId('invite-role').selectOption('editor');
	await dialog.getByTestId('invite-submit').click();
	await expect(dialog.getByRole('status')).toContainText('Invitation sent');
	await page.keyboard.press('Escape');

	const zedContext = await browser.newContext({ viewport: { width: 1440, height: 900 } });
	const zedPage = await zedContext.newPage();
	await zedPage.goto(emailedLink(`${zed}@example.com`, '/invite/'));
	await zedPage.getByRole('button', { name: 'Sign in', exact: true }).click();
	await zedPage.getByLabel('User').fill(zed);
	await zedPage.getByRole('button', { name: 'Continue' }).click();
	await zedPage.getByTestId('join-button').click();
	await expect(editor(zedPage)).toContainText('\\documentclass');

	await page.reload();
	await page.getByRole('tab', { name: 'Chat', exact: true }).click();
	const box = page.getByLabel('Message', { exact: true });
	const sent = page.getByTestId('chat-message');
	const say = async (text: string) => {
		const before = await sent.count();
		await box.fill(text);
		await box.press('Enter');
		await expect(sent).toHaveCount(before + 1);
	};
	await say('Morning! I pushed the new results table to section 3.');
	await box.pressSequentially('@Ze');
	await page.keyboard.press('Enter');
	await box.pressSequentially('could you check the wind speed units in Table 2?');
	await box.press('Enter');
	await expect(sent).toHaveCount(2);
	await say('I will compile once the references are in.');

	await expect(zedPage.getByTestId('chat-unread')).toHaveText('3');
	await zedPage.screenshot({ path: `${dir}/1-unread-badge.png` });
	await zedPage.getByRole('tab', { name: 'Chat', exact: true }).click();
	await zedPage
		.getByLabel('Message', { exact: true })
		.fill('Sure, looking now. They should be m/s.');
	await zedPage.getByLabel('Message', { exact: true }).press('Enter');
	await expect(page.getByTestId('chat-message')).toHaveCount(4);
	await page.screenshot({ path: `${dir}/2-chat-desktop.png` });

	// Zed leaves; the next message waits for him on his phone.
	await zedContext.close();
	await say('Thanks, fixed it 👍');
	const phone = await browser.newContext({
		viewport: { width: 390, height: 844 },
		deviceScaleFactor: 2,
		hasTouch: true,
		isMobile: true
	});
	const phonePage = await phone.newPage();
	await phonePage.goto('/projects');
	await phonePage.getByRole('button', { name: 'Sign in', exact: true }).click();
	await phonePage.getByLabel('User').fill(zed);
	await phonePage.getByRole('button', { name: 'Continue' }).click();
	await phonePage
		.getByRole('link', { name: /Wind forecasting paper/ })
		.first()
		.click();
	await expect(phonePage.getByTestId('chat-unread-nav')).toHaveText('1');
	await phonePage.screenshot({ path: `${dir}/3-phone-badge.png` });
	await phonePage.getByRole('button', { name: 'Files' }).click();
	await phonePage.getByRole('tab', { name: 'Chat', exact: true }).click();
	await expect(phonePage.getByTestId('chat-message')).toHaveCount(5);
	await phonePage.screenshot({ path: `${dir}/4-phone-chat.png` });
	await phone.close();
});
