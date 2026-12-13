import { expect, test } from '@playwright/test';

import { newProject, signIn, someone } from '../specs/helpers';

// AI model choice screenshots: the account page and its menu, the
// assistant's model switch, and the page on a phone.

const dir = `${process.env.SCREENS_DIR ?? 'screens-output'}/models`;

test('AI model screenshots', async ({ page, browser }) => {
	test.setTimeout(90_000);
	await page.setViewportSize({ width: 1440, height: 900 });
	const user = someone('sami');
	await signIn(page, user);
	await page.goto('/account/ai');
	await page.getByTestId('model-picker-quick').click();
	await page.getByTestId('model-option').filter({ hasText: 'Claude Sonnet 5.5' }).click();
	await expect(page.getByTestId('model-picker-quick-value')).toHaveText('Claude Sonnet 5.5');
	await page.screenshot({ path: `${dir}/1-account-models.png` });
	await page.getByTestId('model-picker-agent').click();
	await expect(page.getByTestId('model-option').first()).toBeVisible();
	await page.waitForTimeout(400);
	await page.screenshot({ path: `${dir}/2-model-menu.png` });
	await page.keyboard.press('Escape');
	await page.getByRole('button', { name: 'Account menu' }).click();
	await page.waitForTimeout(400);
	await page.screenshot({ path: `${dir}/3-account-menu.png` });
	await page.keyboard.press('Escape');

	await page.goto('/projects');
	await newProject(page, 'Wind forecasting paper');
	await page.getByRole('button', { name: 'Assistant', exact: true }).click();
	await page.getByTestId('model-picker-agent').click();
	await expect(page.getByTestId('model-option').first()).toBeVisible();
	await page.waitForTimeout(400);
	await page.screenshot({ path: `${dir}/4-assistant-model.png` });

	const phone = await browser.newContext({
		viewport: { width: 390, height: 844 },
		deviceScaleFactor: 2,
		isMobile: true,
		hasTouch: true
	});
	const p = await phone.newPage();
	await p.goto('/projects');
	await p.getByRole('button', { name: 'Sign in', exact: true }).click();
	await p.getByLabel('User').fill(user);
	await p.getByRole('button', { name: 'Continue' }).click();
	await expect(p.getByRole('heading', { name: 'Projects' })).toBeVisible();
	await p.goto('/account/ai');
	await expect(p.getByTestId('model-picker-quick-value')).toHaveText('Claude Sonnet 5.5');
	await p.screenshot({ path: `${dir}/5-phone-models.png`, fullPage: false });
	await phone.close();
});
