import { execFileSync } from 'node:child_process';

import { expect, type Page, test } from '@playwright/test';

import { signIn, someone } from '../specs/helpers';

// Screenshots of the admin back office money pages: Today, Finance,
// Payments, and a customer's billing and timeline. The fake Stripe seeds
// nine months of made-up customers, and the server imports them with a
// first sync. Demo data only: never point this at a real database.

const dir = `${process.env.SCREENS_DIR ?? 'screens-output'}/admin-finance`;
const db = process.env.E2E_DATABASE_URL ?? 'postgres://texink:texink@localhost:5432/texink';
const stripe = 'http://127.0.0.1:4499';

function sql(query: string): string {
	return execFileSync('psql', [db, '-v', 'ON_ERROR_STOP=1', '-qAt', '-c', query], {
		encoding: 'utf8'
	}).trim();
}

async function adminSignIn(page: Page, user: string) {
	await page.goto('/admin');
	await page.getByRole('button', { name: 'Sign in', exact: true }).click();
	await page.getByLabel('User').fill(user);
	await page.getByRole('button', { name: 'Continue' }).click();
	await expect(page.getByRole('heading', { name: 'Today' })).toBeVisible();
}

test('admin finance screenshots', async ({ page, browser, request }) => {
	test.setTimeout(300_000);
	const customer = someone('claire');
	const userContext = await browser.newContext();
	await signIn(await userContext.newPage(), customer);
	await userContext.close();
	const workspace = sql(
		`SELECT w.id FROM workspaces w JOIN users u ON u.id = w.owner_id
		 WHERE w.kind = 'personal' AND u.email LIKE '${customer}%' LIMIT 1`
	);

	// A clean finance mirror, then nine months of history in the fake Stripe.
	sql(`TRUNCATE stripe_mrr_movements, stripe_refunds, stripe_disputes, stripe_charges,
	     stripe_invoices, stripe_subscriptions, stripe_customers, stripe_payouts;
	     UPDATE stripe_sync_state SET backfilled_at = NULL, events_until = NULL, running_until = NULL`);
	await request.post(`${stripe}/_test/reset`);
	const seeded = await request.post(`${stripe}/_test/seed`, {
		data: {
			months: 9,
			workspaces: [{ id: workspace, email: `${customer}@example.org`, plan: 'max' }]
		}
	});
	expect(seeded.ok()).toBeTruthy();

	await page.setViewportSize({ width: 1440, height: 900 });
	await adminSignIn(page, someone('ops'));
	await page.getByRole('link', { name: 'Finance' }).first().click();
	await page.getByRole('button', { name: 'Sync with Stripe' }).click();
	await expect(page.getByText(/Imported .* objects from Stripe/)).toBeVisible({ timeout: 120_000 });
	await page.reload();
	await page.waitForTimeout(1200);
	await page.screenshot({ path: `${dir}/2-finance.png`, fullPage: true });

	await page.getByRole('link', { name: 'Today' }).first().click();
	await page.waitForTimeout(1200);
	await page.screenshot({ path: `${dir}/1-today.png`, fullPage: true });

	await page.getByRole('link', { name: 'Payments' }).first().click();
	await page.waitForTimeout(1000);
	await page.screenshot({ path: `${dir}/3-failed-payments.png` });
	await page.getByRole('tab', { name: 'Payments' }).click();
	await page.waitForTimeout(800);
	await page.screenshot({ path: `${dir}/4-payments.png` });
	await page.getByRole('button', { name: 'Refund' }).first().click();
	await page.getByLabel('Reason', { exact: true }).fill('Charged twice, support ticket 5120');
	await page.waitForTimeout(300);
	await page.screenshot({ path: `${dir}/5-refund.png` });
	await page.keyboard.press('Escape');
	await page.getByRole('tab', { name: 'Subscriptions' }).click();
	await page.waitForTimeout(800);
	await page.screenshot({ path: `${dir}/6-subscriptions.png` });

	const user = sql(`SELECT id FROM users WHERE email LIKE '${customer}%' LIMIT 1`);
	await page.goto(`/admin/users/${user}?tab=billing`);
	await page.waitForTimeout(1200);
	await page.screenshot({ path: `${dir}/7-customer-billing.png`, fullPage: true });
	await page.getByRole('button', { name: 'Manage' }).first().click();
	await page.waitForTimeout(300);
	await page.screenshot({ path: `${dir}/8-manage.png` });
	await page.keyboard.press('Escape');
	await page.getByRole('tab', { name: 'Timeline' }).click();
	await page.waitForTimeout(1000);
	await page.screenshot({ path: `${dir}/9-timeline.png`, fullPage: true });
});
