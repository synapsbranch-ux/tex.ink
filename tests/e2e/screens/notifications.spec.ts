import { expect, test } from '@playwright/test';

import { cli, editor, newProject, signIn, someone } from '../specs/helpers';

// Notification screenshots: the bell's list, the editor with a banner, the
// settings page, and the list on a phone.

const dir = `${process.env.SCREENS_DIR ?? 'screens-output'}/notifications`;

test('notification screenshots', async ({ page, browser }) => {
	test.setTimeout(120_000);
	await page.setViewportSize({ width: 1440, height: 900 });
	const maya = someone('maya');
	const zed = someone('zed');
	const zedContext = await browser.newContext({ viewport: { width: 1440, height: 900 } });
	const zedPage = await zedContext.newPage();
	await signIn(zedPage, zed);

	await signIn(page, maya);
	await newProject(page, 'Wind forecasting paper');
	await page.getByRole('button', { name: 'Share', exact: true }).click();
	const dialog = page.getByTestId('share-dialog');
	await dialog.getByTestId('invite-email').fill(`${zed}@example.com`);
	await dialog.getByTestId('invite-role').selectOption('editor');
	await dialog.getByTestId('invite-submit').click();
	await expect(dialog.getByRole('status')).toContainText('Invitation sent');
	await page.keyboard.press('Escape');
	await zedPage.getByRole('button', { name: 'Accept' }).first().click();
	await expect(editor(zedPage)).toContainText('\\documentclass');

	await page.reload();
	await page.getByRole('tab', { name: 'Chat', exact: true }).click();
	const box = page.getByLabel('Message', { exact: true });
	await box.pressSequentially('@Ze');
	await expect(
		page.getByRole('listbox', { name: 'Mention someone' }).getByRole('option')
	).toHaveCount(1);
	await page.keyboard.press('Enter');
	await box.pressSequentially('could you check the units in Table 2?');
	await box.press('Enter');
	await expect(zedPage.getByTestId('notification-count')).toHaveText('1');

	await zedPage.goto('/projects');
	await zedPage.getByTestId('notification-bell').click();
	await expect(zedPage.getByTestId('notification').first()).toBeVisible();
	await zedPage.waitForTimeout(400);
	await zedPage.screenshot({ path: `${dir}/1-bell-list.png` });
	await zedPage.keyboard.press('Escape');

	cli(
		'banners',
		'publish',
		'TexInk will be updated tonight at 22:00 UTC; editing pauses for about two minutes.',
		'--level',
		'warning'
	);
	await expect(page.getByTestId('system-banner')).toBeVisible();
	await page.screenshot({ path: `${dir}/2-editor-banner.png` });
	cli('banners', 'clear');

	await zedPage.goto('/account/notifications');
	await expect(zedPage.getByTestId('notification-prefs').getByRole('switch').first()).toBeVisible();
	await zedPage.screenshot({ path: `${dir}/3-settings.png` });

	const phone = await browser.newContext({
		viewport: { width: 390, height: 844 },
		deviceScaleFactor: 2,
		isMobile: true,
		hasTouch: true
	});
	const p = await phone.newPage();
	await p.goto('/projects');
	await p.getByRole('button', { name: 'Sign in', exact: true }).click();
	await p.getByLabel('User').fill(zed);
	await p.getByRole('button', { name: 'Continue' }).click();
	await expect(p.getByRole('heading', { name: 'Projects' })).toBeVisible();
	await p.getByTestId('notification-bell').click();
	await expect(p.getByTestId('notification').first()).toBeVisible();
	await p.waitForTimeout(400);
	await p.screenshot({ path: `${dir}/4-phone-list.png` });
	await phone.close();
	await zedContext.close();
});
