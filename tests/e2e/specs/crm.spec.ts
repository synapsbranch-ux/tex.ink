import { expect, type Page, test } from '@playwright/test';

import { emailedLink, fakeStripe, signIn, someone } from './helpers';

// Phase 3 of the back office: cancelling with a reason and an offer, email
// choices, and a campaign that reaches only people who agreed to it, with a
// working unsubscribe link.

async function subscribe(page: Page) {
	await page.goto('/account/plan');
	const plans = page.getByTestId('billing-plans');
	await plans
		.getByTestId('billing-plan')
		.filter({ hasText: 'Pro' })
		.getByRole('button', { name: /^Upgrade to/ })
		.click();
	await expect(page).toHaveURL(new RegExp(`^${fakeStripe}/pay/`));
	await page.getByRole('button', { name: 'Subscribe' }).click();
	await expect(page.getByTestId('billing-status')).toContainText('Renews on', { timeout: 30_000 });
}

test('cancelling asks why and offers a pause', async ({ page }) => {
	test.setTimeout(120_000);
	await signIn(page, someone('leaver'));
	await subscribe(page);
	const status = page.getByTestId('billing-status');

	await page.getByRole('button', { name: 'Cancel subscription' }).click();
	const dialog = page.getByTestId('cancel-dialog');
	await dialog.getByLabel('I don’t use it enough').check();
	await dialog.getByLabel(/Anything else/).fill('Writing season is over until spring.');
	await dialog.getByRole('button', { name: 'Continue' }).click();
	await expect(dialog.getByRole('heading', { name: 'Take a break instead?' })).toBeVisible();
	await dialog.getByRole('button', { name: /^No thanks, cancel/ }).click();
	await expect(page.getByTestId('billing-notice')).toContainText('Your plan is cancelled');
	await expect(status).toContainText('Ends on');

	// Changing one's mind.
	await page.getByRole('button', { name: 'Keep my plan' }).click();
	await expect(status).toContainText('Renews on');

	// Stripe got the reason too.
	const subs = (await (await fetch(`${fakeStripe}/_test/subscriptions`)).json()) as {
		cancellation_details?: { feedback?: string; comment?: string };
	}[];
	expect(
		subs.some(
			(s) =>
				s.cancellation_details?.feedback === 'unused' &&
				s.cancellation_details.comment === 'Writing season is over until spring.'
		)
	).toBe(true);
});

test('a campaign reaches people who agreed, and the link unsubscribes', async ({
	page,
	browser
}) => {
	test.setTimeout(120_000);
	const reader = someone('reader');
	const quiet = someone('quiet');

	// One person agrees to product news, another does not.
	const other = await browser.newContext();
	await signIn(await other.newPage(), quiet);
	await other.close();
	await signIn(page, reader);
	await page.goto('/account/notifications');
	const choices = page.getByTestId('email-choices');
	await expect(choices.getByRole('switch', { name: /Product news/ })).not.toBeChecked();
	await choices.getByRole('switch', { name: /Product news/ }).click();
	await expect(page.getByText('Saved.').last()).toBeVisible();
	await page.reload();
	await expect(
		page.getByTestId('email-choices').getByRole('switch', { name: /Product news/ })
	).toBeChecked();

	// The operator builds a segment of the two and sends a campaign.
	const ops = await browser.newContext();
	const admin = await ops.newPage();
	await admin.goto('/admin');
	await admin.getByRole('button', { name: 'Sign in', exact: true }).click();
	await admin.getByLabel('User').fill(someone('ops'));
	await admin.getByRole('button', { name: 'Continue' }).click();
	await expect(admin.getByRole('heading', { name: 'Today' })).toBeVisible();

	await admin.getByRole('link', { name: 'Segments' }).click();
	const tag = reader.slice(-6);
	await admin.getByLabel('Name or email contains').fill(reader);
	await expect(admin.getByRole('table', { name: 'Customers' })).toContainText(reader);
	await expect(admin.getByText(/^1\s*customers$/)).toBeVisible();
	await expect(admin.getByText(/^1 can get campaigns/)).toBeVisible();
	await admin.getByLabel('Segment name').fill(`Readers ${tag}`);
	await admin.getByRole('button', { name: 'Save segment' }).click();
	await expect(admin.getByText('Segment created.')).toBeVisible();

	await admin.getByLabel('Name or email contains').fill(quiet);
	await expect(admin.getByRole('table', { name: 'Customers' })).toContainText(quiet);
	await expect(admin.getByText(/^0 can get campaigns/)).toBeVisible();

	await admin.getByRole('link', { name: 'Campaigns' }).click();
	await admin.getByRole('link', { name: 'New campaign' }).click();
	await admin.getByLabel('Internal name').fill(`December news ${tag}`);
	await admin.getByLabel('Subject').fill('What’s new in TexInk');
	await admin.getByLabel('Message').fill('Hello {name},\n\nTables now paste straight from Excel.');
	await admin.getByLabel('Segment').selectOption({ label: `Readers ${tag}` });
	await admin.getByRole('button', { name: 'Create draft' }).click();
	await admin.getByRole('button', { name: 'Send to 1 people' }).click();
	await admin.getByRole('button', { name: 'Send now' }).click();
	await expect(admin.getByText('Recipients')).toBeVisible();
	await expect(admin.getByText(/Sent|Sending/).first()).toBeVisible();

	// The email's link opens the preferences without signing in.
	let link = '';
	await expect(async () => {
		link = emailedLink(`${reader}@example.com`, '/email/preferences/');
	}).toPass({ timeout: 30_000 });
	const anon = await browser.newContext();
	const prefs = await anon.newPage();
	await prefs.goto(new URL(link).pathname);
	await expect(prefs.getByRole('heading', { name: 'Email preferences' })).toBeVisible();
	await prefs.getByTestId('unsubscribe-all').click();
	await expect(prefs.getByText('Saved. Thank you')).toBeVisible();
	await expect(
		prefs.getByTestId('email-choices').getByRole('switch', { name: /Product news/ })
	).not.toBeChecked();

	// The admin sees the email and the consent on the customer.
	await admin.getByRole('link', { name: 'Segments' }).click();
	await admin.getByLabel('Name or email contains').fill(reader);
	await admin.getByRole('table', { name: 'Customers' }).getByRole('link').first().click();
	await admin.getByRole('tab', { name: 'Relationship' }).click();
	await expect(admin.getByText(`Campaign: December news ${tag}`)).toBeVisible();
	await expect(admin.getByText('Product news: not agreed')).toBeVisible();
	await ops.close();
	await anon.close();
});
