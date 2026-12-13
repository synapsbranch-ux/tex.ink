import { expect, test } from '@playwright/test';

import { signIn, someone } from '../specs/helpers';

// Paid plan screenshots: the plan page on Free, Stripe's page, the plan once
// active, the portal, the failed-payment notice and the plan page on a phone.

const dir = `${process.env.SCREENS_DIR ?? 'screens-output'}/billing`;

test('billing screenshots', async ({ page }) => {
	test.setTimeout(120_000);
	await page.setViewportSize({ width: 1440, height: 900 });
	await signIn(page, someone('maya'));
	await page.goto('/account/plan');
	const plans = page.getByTestId('billing-plans');
	await expect(plans).toBeVisible();
	await page.waitForTimeout(500);
	await page.screenshot({ path: `${dir}/1-plans-yearly.png` });
	await plans.getByRole('radio', { name: 'Monthly' }).click();
	await page.waitForTimeout(300);
	await page.screenshot({ path: `${dir}/1b-plans-monthly.png` });

	await plans.getByRole('radio', { name: /Yearly/ }).click();
	const pro = plans.getByTestId('billing-plan').filter({ hasText: 'Pro' });
	await pro.getByRole('button', { name: /^Upgrade to/ }).click();
	await expect(page.getByRole('button', { name: 'Subscribe' })).toBeVisible();
	await page.screenshot({ path: `${dir}/2-checkout.png` });
	await page.getByRole('button', { name: 'Subscribe' }).click();
	const status = page.getByTestId('billing-status');
	await expect(status).toContainText('Renews on', { timeout: 30_000 });
	await page.waitForTimeout(500);
	await page.screenshot({ path: `${dir}/3-pro-active.png` });

	await page.getByRole('button', { name: 'Manage billing' }).click();
	await expect(page.getByRole('heading', { name: 'Manage your plan' })).toBeVisible();
	await page.screenshot({ path: `${dir}/4-portal.png` });
	await page.getByRole('button', { name: 'Simulate a failed payment' }).click();
	await page.getByRole('link', { name: 'Return to TexInk' }).click();
	await expect(page.getByTestId('billing-past-due')).toBeVisible();
	await page.waitForTimeout(500);
	await page.screenshot({ path: `${dir}/5-payment-failed.png` });

	await page.setViewportSize({ width: 390, height: 844 });
	await page.waitForTimeout(500);
	await page.screenshot({ path: `${dir}/6-phone.png` });
});
