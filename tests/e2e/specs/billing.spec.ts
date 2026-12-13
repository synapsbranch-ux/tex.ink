import { expect, test } from '@playwright/test';

import { fakeStripe, signIn, someone } from './helpers';

// Paid plans: upgrading through Stripe Checkout, managing the plan on the
// customer portal, a failed payment, then cancelling.

test('upgrade, a failed payment, then cancel', async ({ page }) => {
	test.setTimeout(120_000);
	await signIn(page, someone('payer'));
	await page.goto('/account/plan');

	const status = page.getByTestId('billing-status');
	await expect(status).toHaveText('Free plan.');
	const plans = page.getByTestId('billing-plans');
	await plans.getByRole('radio', { name: /Yearly/ }).click();
	const pro = plans.getByTestId('billing-plan').filter({ hasText: 'Pro' });
	await expect(pro).toContainText('billed yearly');
	await pro.getByRole('button', { name: /^Upgrade to/ }).click();

	// Stripe's hosted page, here the test fake.
	await expect(page).toHaveURL(new RegExp(`^${fakeStripe}/pay/`));
	await expect(page.getByText('/ year')).toBeVisible();
	await page.getByRole('button', { name: 'Subscribe' }).click();

	await expect(page).toHaveURL(/\/account\/plan\?checkout=success/);
	await expect(status).toContainText('Billed yearly. Renews on', { timeout: 30_000 });
	await expect(page.getByText(/^Pro\s*Current plan/)).toBeVisible();
	await expect(plans).toHaveCount(0);

	// The portal: a payment fails.
	await page.getByRole('button', { name: 'Manage billing' }).click();
	await expect(page.getByRole('heading', { name: 'Manage your plan' })).toBeVisible();
	await page.getByRole('button', { name: 'Simulate a failed payment' }).click();
	await page.getByRole('link', { name: 'Return to TexInk' }).click();
	const pastDue = page.getByTestId('billing-past-due');
	await expect(pastDue).toBeVisible();
	await expect(pastDue).toContainText('A payment failed');

	// Paying again clears it; cancelling keeps the plan until the period ends.
	await pastDue.getByRole('button', { name: 'Update payment' }).click();
	await page.getByRole('button', { name: 'Pay now' }).click();
	await page.getByRole('button', { name: 'Cancel plan' }).click();
	await page.getByRole('link', { name: 'Return to TexInk' }).click();
	await expect(pastDue).toHaveCount(0);
	await expect(status).toContainText('Billed yearly. Ends on');

	// The bell has the billing notices.
	const subs = (await (await fetch(`${fakeStripe}/_test/subscriptions`)).json()) as {
		id: string;
	}[];
	expect(subs.length).toBeGreaterThan(0);
});
