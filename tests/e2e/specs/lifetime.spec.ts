import { expect, test } from '@playwright/test';

import { fakeStripe, signIn, someone } from './helpers';

// Lifetime deals: buying Solo with one payment, upgrading it to Duo for a
// new team by paying the difference, then a full refund of the upgrade.

test('buy Solo, upgrade to Duo for a team, refund the upgrade', async ({ page }) => {
	test.setTimeout(120_000);
	await signIn(page, someone('lifer'));
	await page.goto('/account/plan');

	const offer = page.getByTestId('lifetime-offer');
	await expect(offer).toContainText('Lifetime deal');
	await expect(page.getByTestId('lifetime-remaining')).toContainText('left');
	const solo = offer.getByTestId('lifetime-tier').filter({ hasText: 'Solo' });
	await expect(solo).toContainText('$69');
	await solo.getByRole('button', { name: 'Get Solo' }).click();

	await expect(page).toHaveURL(new RegExp(`^${fakeStripe}/pay/`));
	await page.getByRole('button', { name: 'Pay' }).click();
	await expect(page).toHaveURL(/\/account\/plan\?lifetime=success/);
	const licenses = page.getByTestId('lifetime-licenses');
	await expect(licenses).toContainText('Lifetime Solo', { timeout: 30_000 });
	await expect(page.getByTestId('billing-status')).toHaveText(
		'Lifetime licence. Paid once, no renewals.',
		{ timeout: 30_000 }
	);
	await expect(solo.getByRole('button', { name: 'You have it' })).toBeDisabled();

	// Upgrade to Duo for a new team: only the difference.
	const upgrade = licenses.getByRole('button', { name: 'Upgrade to Duo for $70' });
	await upgrade.click();
	const dialog = page.getByRole('dialog');
	await dialog.getByLabel('Team name').fill('Lifer lab');
	await dialog.getByRole('button', { name: 'Continue to payment' }).click();
	await expect(page).toHaveURL(new RegExp(`^${fakeStripe}/pay/`));
	await expect(page.getByText('$70.00')).toBeVisible();
	await page.getByRole('button', { name: 'Pay' }).click();
	await expect(page).toHaveURL(/\/account\/plan\?lifetime=success/);
	const duo = licenses.getByTestId('lifetime-license').filter({ hasText: 'Lifetime Duo' });
	await expect(duo).toContainText('Team “Lifer lab”', { timeout: 30_000 });
	await expect(duo).toContainText('$139 paid');
	await expect(
		licenses.getByTestId('lifetime-license').filter({ hasText: 'Lifetime Solo' })
	).toContainText('Upgraded');

	// A full refund of the upgrade gives Solo back.
	await duo.getByRole('button', { name: 'Refund' }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Refund' }).click();
	await expect(duo).toContainText('Refunded');
	await expect(
		licenses.getByTestId('lifetime-license').filter({ hasText: 'Lifetime Solo' })
	).toContainText('Active');
});
