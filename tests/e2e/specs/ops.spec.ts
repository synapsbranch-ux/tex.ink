import { type Browser, expect, type Page, test } from '@playwright/test';

import { emailSubjects, signIn, someone } from './helpers';

// Phase 4 of the back office: the public status page with an incident,
// maintenance mode, a feature flag for one person, and a copy of one's data.

async function console_(browser: Browser): Promise<Page> {
	const ops = await browser.newContext();
	const admin = await ops.newPage();
	await admin.goto('/admin');
	await admin.getByRole('button', { name: 'Sign in', exact: true }).click();
	await admin.getByLabel('User').fill(someone('ops'));
	await admin.getByRole('button', { name: 'Continue' }).click();
	await expect(admin.getByRole('heading', { name: 'Today' })).toBeVisible();
	return admin;
}

test('incidents and maintenance show on the status page and in the app', async ({
	page,
	browser
}) => {
	test.setTimeout(120_000);
	const admin = await console_(browser);
	await admin.getByRole('link', { name: 'Status and maintenance' }).click();
	await expect(admin.getByRole('heading', { name: 'Status and maintenance' })).toBeVisible();

	const title = `Slow compiles ${Date.now().toString(36)}`;
	await admin.getByLabel('Title').fill(title);
	await admin.getByLabel('Impact').selectOption('major');
	await admin.getByRole('switch', { name: 'PDF compiles' }).click();
	await admin.getByLabel('First update').fill('Compiles wait in the queue. We are adding workers.');
	await admin.getByRole('button', { name: 'Publish' }).click();
	await expect(admin.getByRole('heading', { name: title })).toBeVisible();

	// Visible to anyone, signed out.
	const anon = await (await browser.newContext()).newPage();
	await anon.goto('/status');
	await expect(anon.getByRole('heading', { name: 'Some systems are down' })).toBeVisible();
	await expect(anon.getByRole('heading', { name: title })).toBeVisible();
	const publicCard = anon.getByRole('article').filter({ hasText: title });
	await expect(publicCard.getByText('We are adding workers.')).toBeVisible();

	// Resolved: back to normal, listed under past incidents.
	const card = admin.getByRole('article').filter({ hasText: title });
	await card.getByLabel('New status').selectOption('resolved');
	await card.getByLabel('Update').fill('Fixed: compiles start at once again.');
	await card.getByRole('button', { name: 'Post update' }).click();
	await expect(card.getByText('Fixed: compiles start at once again.')).toBeVisible();
	await anon.reload();
	await expect(anon.getByRole('heading', { name: 'All systems operational' })).toBeVisible();
	await expect(publicCard.getByText('Fixed: compiles start at once again.')).toBeVisible();

	// Maintenance: a banner for everyone, reading still works.
	await signIn(page, someone('reader'));
	await admin.getByLabel('Message in the banner').fill('Database upgrade, back in 5 minutes.');
	await admin.getByRole('button', { name: 'Start maintenance' }).click();
	await admin.getByRole('dialog').getByRole('button', { name: 'Start maintenance' }).click();
	try {
		await expect(admin.getByRole('button', { name: 'End maintenance' })).toBeVisible();
		await page.reload();
		await expect(page.getByText('Database upgrade, back in 5 minutes.')).toBeVisible();
		await anon.reload();
		await expect(anon.getByRole('heading', { name: 'Maintenance in progress' })).toBeVisible();
	} finally {
		await admin.getByRole('button', { name: 'End maintenance' }).click();
		await admin.getByRole('dialog').getByRole('button', { name: 'End maintenance' }).click();
		await expect(admin.getByRole('button', { name: 'Start maintenance' })).toBeVisible();
	}
	await page.reload();
	await expect(page.getByText('Database upgrade, back in 5 minutes.')).toBeHidden();
});

test('a person downloads a copy of their data', async ({ page }) => {
	test.setTimeout(150_000);
	const user = someone('owner');
	await signIn(page, user);
	await page.goto('/account/privacy');
	await expect(page.getByRole('heading', { name: 'Get a copy of your data' })).toBeVisible();
	await page.getByRole('button', { name: 'Ask for a copy' }).click();
	await expect(page.getByText(/Preparing your copy/)).toBeVisible();

	// The background job builds it within a minute and emails a link.
	await expect(page.getByRole('button', { name: 'Download' })).toBeVisible({ timeout: 100_000 });
	expect(emailSubjects(`${user}@example.com`)).toContain('Your TexInk data is ready');
	const download = page.waitForEvent('download');
	await page.getByRole('button', { name: 'Download' }).click();
	expect((await download).suggestedFilename()).toMatch(/^texink-data-\d{4}-\d{2}-\d{2}\.zip$/);
});

test('a feature flag turned on for one person', async ({ page, browser }) => {
	const user = someone('tester');
	await signIn(page, user);

	const admin = await console_(browser);
	await admin.getByRole('link', { name: 'Feature flags' }).click();
	const key = `beta_${Date.now().toString(36)}`;
	await admin.getByLabel('Key').fill(key);
	await admin.getByLabel('What it does').fill('Early access to the new outline panel');
	await admin.getByRole('button', { name: 'Create flag' }).click();
	await expect(admin.getByRole('heading', { name: key })).toBeVisible();
	await admin.getByLabel('Email address').fill(`${user}@example.com`);
	await admin.getByRole('button', { name: 'Add' }).click();
	await expect(admin.getByRole('link', { name: `${user}@example.com` })).toBeVisible();
	await expect(admin.getByRole('table', { name: 'Feature flags' })).toContainText(
		'1 account forced on'
	);

	// The person's app loads the flag on its next start.
	const features = page.waitForResponse((r) => r.url().endsWith('/api/v1/me/features'));
	await page.reload();
	expect(((await (await features).json()) as { flags: string[] }).flags).toContain(key);
});
