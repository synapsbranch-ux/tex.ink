import { expect, type Page, test } from '@playwright/test';

import { signIn, someone, watchConsole } from './helpers';

// The admin console at /admin: only operators with a second factor get in;
// an operator finds a user, grants credits, bans and unbans them, edits a
// plan limit, publishes a banner that appears live in the user's tab, and
// reads the audit log.

async function adminSignIn(page: Page, user: string) {
	await page.goto('/admin');
	await page.getByRole('button', { name: 'Sign in', exact: true }).click();
	await page.getByLabel('User').fill(user);
	await page.getByRole('button', { name: 'Continue' }).click();
}

test('admins without a second factor are turned away', async ({ page }) => {
	await adminSignIn(page, someone('ops-nomfa'));
	await expect(page.getByText('without a second factor')).toBeVisible();
	await expect(page.getByRole('button', { name: 'Sign in with a second factor' })).toBeVisible();
});

test('people without the admin role are turned away', async ({ page }) => {
	await adminSignIn(page, someone('carol'));
	await expect(page.getByText('does not have access to the admin console')).toBeVisible();
});

test('admin console journey', async ({ page, browser }) => {
	test.setTimeout(120_000);
	const problems = watchConsole(page);
	const wendy = someone('wendy');

	// Wendy works in the app in her own browser.
	const userContext = await browser.newContext();
	const userPage = await userContext.newPage();
	await signIn(userPage, wendy);

	await adminSignIn(page, someone('ops'));
	await expect(page.getByRole('heading', { name: 'Overview' })).toBeVisible();
	await expect(page.getByText('Active users', { exact: true })).toBeVisible();

	// Find her.
	await page.getByRole('link', { name: 'Users' }).first().click();
	await page.getByRole('searchbox', { name: 'Search users' }).fill(wendy);
	await expect(page.getByRole('table', { name: 'Users' }).getByRole('row')).toHaveCount(2);
	await page.getByRole('link', { name: new RegExp(wendy, 'i') }).click();
	await expect(page.getByRole('heading', { name: new RegExp(wendy, 'i') })).toBeVisible();
	await expect(page.getByText('No subscription or grant: the free plan')).toBeVisible();

	// Grant bonus credits.
	await page.getByRole('button', { name: 'Grant credits' }).click();
	await page.getByLabel('Credits', { exact: true }).fill('50');
	await page.getByLabel('Reason', { exact: true }).fill('Support ticket 4821');
	await page.getByRole('button', { name: 'Grant credits' }).last().click();
	await expect(page.getByText('Bonus credits left: 50')).toBeVisible();

	// Grant a plan: the plan card explains where it comes from.
	await page.getByRole('button', { name: 'Grant a plan' }).click();
	await page.getByLabel('Plan', { exact: true }).selectOption('pro');
	await page.getByLabel('Reason', { exact: true }).fill('Ambassador programme');
	await page.getByRole('button', { name: 'Grant plan' }).click();
	await expect(page.getByText('Granted by an admin: Ambassador programme')).toBeVisible();

	// Ban: her open tab loses access on the next request.
	await page.getByRole('button', { name: 'Ban', exact: true }).click();
	await page.getByLabel('Reason', { exact: true }).fill('Spam projects');
	await page.getByRole('button', { name: 'Ban account' }).click();
	await expect(page.getByText(/^Banned (now|.* ago)$/)).toBeVisible();
	await userPage.reload();
	await expect(userPage.getByText('this account is suspended')).toBeVisible();

	// And unban.
	await page.getByRole('button', { name: 'Lift ban' }).click();
	await page.getByRole('button', { name: 'Lift ban' }).last().click();
	await expect(page.getByText(/^Banned (now|.* ago)$/)).toHaveCount(0);
	await userPage.reload();
	await expect(userPage.getByRole('heading', { name: 'Projects' })).toBeVisible();

	// Edit a plan limit, then put it back.
	await page.getByRole('link', { name: 'Plans' }).first().click();
	const maxRow = page.getByRole('row').filter({ hasText: 'max' });
	await expect(maxRow).toContainText('200');
	await page.getByRole('button', { name: 'Edit Max' }).click();
	await page.getByLabel('Images a month', { exact: true }).fill('210');
	await page.getByRole('button', { name: 'Save limits' }).click();
	await expect(page.getByText('Max saved.')).toBeVisible();
	await expect(maxRow).toContainText('210');
	await page.getByRole('button', { name: 'Edit Max' }).click();
	await page.getByLabel('Images a month', { exact: true }).fill('200');
	await page.getByRole('button', { name: 'Save limits' }).click();
	await expect(maxRow).not.toContainText('210');

	// A banner appears live in Wendy's open tab, and goes when it ends.
	const notice = `Maintenance at 22:00 UTC ${Date.now()}`;
	await page.getByRole('link', { name: 'Banners' }).first().click();
	await page.getByLabel('Message', { exact: true }).fill(notice);
	await page.getByLabel('Level', { exact: true }).selectOption('warning');
	await page.getByRole('button', { name: 'Publish now' }).click();
	await expect(page.getByText('It is showing in every open session now')).toBeVisible();
	await expect(userPage.getByTestId('system-banner')).toContainText(notice);
	await page.getByRole('button', { name: 'End now' }).first().click();
	await page.getByRole('button', { name: 'End banner' }).click();
	await expect(userPage.getByTestId('system-banner')).toHaveCount(0);

	// Everything is in the audit log, searchable and exportable.
	await page.getByRole('link', { name: 'Audit log' }).first().click();
	const log = page.getByRole('table', { name: 'Audit log' });
	await expect(log).toContainText(`Banned ${wendy}@example.com: Spam projects`);
	await expect(log).toContainText('Granted 50 credits');
	await expect(log).toContainText('Changed Max: images monthly');
	await expect(log).toContainText(`Published a warning banner`);
	await page.getByRole('combobox', { name: 'Action' }).selectOption('user.ban');
	await expect(log).not.toContainText('credits.grant');
	await expect(log.getByRole('row').nth(1)).toContainText(`Banned ${wendy}`);
	const download = page.waitForEvent('download');
	await page.getByRole('button', { name: 'Export CSV' }).click();
	expect((await download).suggestedFilename()).toMatch(/^texink-admin-audit-.*\.csv$/);

	// The other sections load.
	for (const [link, heading] of [
		['Statistics', 'Statistics'],
		['Projects', 'Projects'],
		['Organizations', 'Organizations'],
		['AI usage', 'AI usage'],
		['Compile workers', 'Compile workers']
	]) {
		await page.getByRole('link', { name: link }).first().click();
		await expect(page.getByRole('heading', { name: heading, exact: true })).toBeVisible();
	}
	// The e2e compile worker is connected.
	await expect(
		page.getByRole('table', { name: 'Compile workers' }).getByRole('row').nth(1)
	).toBeVisible();

	await userContext.close();
	expect(problems).toEqual([]);
});
