import { expect, type Page, test } from '@playwright/test';

import { signIn, someone } from '../specs/helpers';

// Lifetime deal screenshots: the offer on the plan page, Stripe's page, the
// active licence, the team picker for Duo, the upgraded licences, a phone,
// then the admin console (a user's licences, granting, the sales page).

const dir = `${process.env.SCREENS_DIR ?? 'screens-output'}/lifetime`;
const shot = (page: Page, name: string) => page.screenshot({ path: `${dir}/${name}.png` });

async function openUser(admin: Page, user: string) {
	await admin.getByRole('link', { name: 'Users' }).first().click();
	await admin.getByRole('searchbox', { name: 'Search users' }).fill(user);
	await admin
		.getByRole('link', { name: new RegExp(user, 'i') })
		.first()
		.click();
}

test('lifetime deal screenshots', async ({ page, browser }) => {
	test.setTimeout(180_000);
	await page.setViewportSize({ width: 1440, height: 900 });
	const buyer = someone('noa');
	await signIn(page, buyer);
	await page.goto('/account/plan#lifetime');
	const offer = page.getByTestId('lifetime-offer');
	await expect(offer).toBeVisible();
	await offer.scrollIntoViewIfNeeded();
	await page.waitForTimeout(600);
	await shot(page, '1-offer');

	await offer.getByRole('button', { name: 'Get Solo' }).click();
	await expect(page.getByRole('button', { name: 'Pay' })).toBeVisible();
	await shot(page, '2-checkout');
	await page.getByRole('button', { name: 'Pay' }).click();
	const licenses = page.getByTestId('lifetime-licenses');
	await expect(licenses).toContainText('Lifetime Solo', { timeout: 30_000 });
	await expect(page.getByTestId('billing-status')).toContainText('Lifetime licence');
	await page.waitForTimeout(600);
	await shot(page, '3-solo-active');

	await licenses.getByRole('button', { name: /^Upgrade to Duo/ }).click();
	const dialog = page.getByRole('dialog');
	await dialog.getByLabel('Team name').fill('Noa’s lab');
	await page.waitForTimeout(300);
	await shot(page, '4-team-picker');
	await dialog.getByRole('button', { name: 'Continue to payment' }).click();
	await page.getByRole('button', { name: 'Pay' }).click();
	await expect(
		licenses.getByTestId('lifetime-license').filter({ hasText: 'Lifetime Duo' })
	).toBeVisible({ timeout: 30_000 });
	await licenses.scrollIntoViewIfNeeded();
	await page.waitForTimeout(600);
	await shot(page, '5-duo-upgrade');

	await page.setViewportSize({ width: 390, height: 844 });
	await offer.scrollIntoViewIfNeeded();
	await page.waitForTimeout(500);
	await shot(page, '6-phone');

	// The admin console.
	const ctx = await browser.newContext({
		viewport: { width: 1440, height: 900 },
		deviceScaleFactor: 2
	});
	const admin = await ctx.newPage();
	await admin.goto('/admin');
	await admin.getByRole('button', { name: 'Sign in', exact: true }).click();
	await admin.getByLabel('User').fill(someone('ops'));
	await admin.getByRole('button', { name: 'Continue' }).click();
	await expect(admin.getByRole('heading', { name: 'Overview' })).toBeVisible();

	await openUser(admin, buyer);
	const panel = admin.getByTestId('admin-lifetime');
	await expect(panel).toContainText('Duo');
	await admin.waitForTimeout(500);
	await shot(admin, '7-admin-user');

	// Grant a free Team licence on top of Duo would pass 10 seats; grant
	// Solo to a second user instead.
	const other = someone('sam');
	const p2 = await browser.newPage();
	await signIn(p2, other);
	await p2.close();
	await openUser(admin, other);
	await admin.getByTestId('admin-lifetime').getByRole('button', { name: 'Grant' }).click();
	const grant = admin.getByRole('dialog');
	await grant.getByLabel('Reason').fill('Launch partner');
	await admin.waitForTimeout(300);
	await shot(admin, '8-admin-grant');
	await grant.getByRole('button', { name: 'Grant' }).click();
	await expect(admin.getByTestId('admin-lifetime-row')).toContainText('granted: Launch partner');
	await admin.getByTestId('admin-lifetime').getByRole('button', { name: 'Revoke' }).click();
	await admin.getByRole('dialog').getByLabel('Reason').fill('Test over');
	await admin.waitForTimeout(300);
	await shot(admin, '9-admin-revoke');
	await admin.getByRole('dialog').getByRole('button', { name: 'Revoke' }).click();
	await expect(admin.getByTestId('admin-lifetime-row')).toContainText('revoked');

	await admin.goto('/admin/lifetime');
	await expect(admin.getByRole('heading', { name: 'Lifetime deals' })).toBeVisible();
	await admin.waitForTimeout(600);
	await shot(admin, '10-admin-sales');
	await ctx.close();
});
