import { expect, test } from '@playwright/test';

import {
	bookProject,
	fakeLulu,
	fakeStripe,
	fillAddress,
	signIn,
	someone,
	watchConsole
} from './helpers';

const COVER_JPG = new URL('../fixtures/cover.jpg', import.meta.url).pathname;

test('order printed copies, pay with Stripe and follow the delivery', async ({ page }) => {
	test.setTimeout(180_000);
	const problems = watchConsole(page);
	await fetch(`${fakeStripe}/_test/reset`, { method: 'POST' });
	await fetch(`${fakeLulu}/_test/reset`, { method: 'POST' });
	await signIn(page, someone('pia'));
	await bookProject(page, 'Field Guide');

	await page.getByRole('button', { name: 'Print', exact: true }).click();
	const dialog = page.getByTestId('print-dialog');
	await expect(dialog.getByRole('radio', { name: /Paperback book/ })).toHaveAttribute(
		'aria-checked',
		'true'
	);
	await expect(dialog.getByTestId('print-pages')).toHaveText('36');
	// A booklet holds at most 48 pages, this one fits.
	await dialog.getByRole('radio', { name: /Hardcover book/ }).click();
	await dialog.getByRole('button', { name: 'One copy more' }).click();
	await expect(dialog.getByLabel('Copies')).toHaveValue('2');
	await dialog.getByRole('radio', { name: /Standard colour/ }).click();

	// The cover: a theme and text, drawn in the sandbox.
	await dialog.getByRole('button', { name: 'Continue to cover' }).click();
	await expect(dialog.getByLabel('Title', { exact: true })).toHaveValue('Field Guide');
	await expect(dialog.getByTestId('figure-preview')).toBeVisible({ timeout: 60_000 });
	await dialog.getByRole('radio', { name: 'Forest' }).click();
	await dialog.getByLabel('Subtitle').fill('Birds of the Rhône valley');
	await dialog.getByRole('button', { name: 'Update preview' }).click();
	await expect(dialog.getByRole('button', { name: 'Redraw' })).toBeEnabled({ timeout: 60_000 });

	// A picture for the front, generated with AI: small, so it warns.
	const picture = dialog.getByTestId('cover-picture');
	await picture.getByRole('button', { name: 'Generate with AI' }).click();
	await picture.getByLabel('Describe the picture').fill('A heron over a misty river');
	// …following a reference picture, uploaded and shown as a thumbnail.
	await picture.getByLabel('Reference picture file').setInputFiles(COVER_JPG);
	const reference = picture.getByTestId('cover-reference');
	await expect(reference).toHaveCount(1);
	await expect(reference.locator('img')).toHaveJSProperty('complete', true);
	await picture.getByRole('button', { name: 'Generate', exact: true }).click();
	await expect(picture.getByTestId('cover-picture-name')).toContainText('.png', {
		timeout: 30_000
	});
	const lastImage = await (await fetch('http://127.0.0.1:4466/_test/last-key')).json();
	expect(lastImage.image_references).toBe(1);
	// The chosen picture shows as a preview.
	await expect(picture.locator('img').first()).toBeVisible();
	await expect(picture.getByTestId('cover-picture-dpi')).toContainText('may look soft', {
		timeout: 60_000
	});
	await expect(dialog.getByRole('button', { name: 'Redraw' })).toBeEnabled({ timeout: 60_000 });
	await picture.getByRole('radio', { name: 'Above the title' }).click();
	await expect(dialog.getByRole('button', { name: 'Redraw' })).toBeEnabled({ timeout: 60_000 });
	await expect(dialog.getByTestId('figure-preview')).toBeVisible();

	// Delivery: the price shows once the address is complete.
	await dialog.getByRole('button', { name: 'Continue to delivery' }).click();
	await expect(dialog.getByRole('button', { name: /^Pay/ })).toBeDisabled();
	await fillAddress(page);
	// 2 hardcovers of 36 colour pages: (8.00 + 36 × 0.035) × 2 + 4.99 + 0.75
	// = 24.26 at cost, 29.12 with the service.
	await expect(dialog.getByTestId('print-total')).toHaveText('$29.12');
	// The PDF is US letter, not the A4 picked by default: one click fixes it.
	await expect(dialog.getByTestId('print-size-note')).toContainText('US Letter');
	await dialog.getByTestId('print-size-note').getByRole('button').click();
	await expect(dialog.getByTestId('print-size-note')).toBeHidden();
	await dialog.getByRole('radio', { name: /Express/ }).click();
	await expect(dialog.getByTestId('print-total')).toHaveText('$53.12');

	// Stripe's page, then back to the orders.
	await dialog.getByRole('button', { name: 'Pay $53.12' }).click();
	await expect(page).toHaveURL(/127\.0\.0\.1:4499\/pay\//);
	await expect(page.getByText('$53.12')).toBeVisible();
	await page.getByRole('button', { name: 'Pay' }).click();
	await expect(page).toHaveURL(/\/account\/orders\?order=.*&paid=1/);
	await expect(page.getByTestId('order-paid')).toContainText('your payment went through');
	const order = page.getByTestId('print-order').first();
	await expect(order).toContainText('Field Guide');
	await expect(order).toContainText('2 × Hardcover, 36 pages');
	await expect(order.getByTestId('order-status')).toHaveText('With the printer');
	await expect(order.getByRole('button', { name: 'Cancel order' })).toBeVisible();

	// The printer got the files and the address.
	const id = new URL(page.url()).searchParams.get('order');
	const jobs = (await (await fetch(`${fakeLulu}/_test/jobs`)).json()) as {
		id: number;
		external_id: string;
		interiorOk: boolean;
		coverOk: boolean;
		pod: string;
		address: { city: string };
	}[];
	const job = jobs.find((j) => j.external_id === id);
	expect(job).toBeTruthy();
	expect(job?.interiorOk && job.coverOk).toBe(true);
	expect(job?.pod).toBe('0850X1100FCSTDCW060UW444MXX');
	expect(job?.address.city).toBe('Lyon');

	// Shipped: tracking on the order and a notification.
	await fetch(`${fakeLulu}/_test/advance`, {
		method: 'POST',
		headers: { 'content-type': 'application/json' },
		body: JSON.stringify({ id: job?.id, status: 'SHIPPED' })
	});
	await expect(order.getByTestId('order-status')).toHaveText('Shipped', { timeout: 30_000 });
	await expect(order.getByRole('link', { name: /Track UPS/ })).toHaveAttribute(
		'href',
		'https://track.example/TRK123'
	);
	await expect(order.getByRole('button', { name: 'Cancel order' })).toBeHidden();
	await page.reload();
	await page
		.getByRole('button', { name: /^Notifications/ })
		.first()
		.click();
	await expect(page.getByText(/have shipped/)).toBeVisible();
	expect(problems).toEqual([]);
});

test('cancel an order before printing for a full refund', async ({ page }) => {
	test.setTimeout(180_000);
	const problems = watchConsole(page);
	await signIn(page, someone('cal'));
	await bookProject(page, 'Booklet');
	await page.getByRole('button', { name: 'Print', exact: true }).click();
	const dialog = page.getByTestId('print-dialog');
	await dialog.getByRole('radio', { name: /Spiral bound/ }).click();
	await dialog.getByRole('button', { name: 'Continue to cover' }).click();
	// Their own picture, uploaded from the computer.
	const picture = dialog.getByTestId('cover-picture');
	await picture
		.getByLabel('Picture file', { exact: true })
		.setInputFiles(new URL('../fixtures/cover.jpg', import.meta.url).pathname);
	await expect(picture.getByTestId('cover-picture-name')).toHaveText('cover.jpg');
	await expect(dialog.getByRole('button', { name: 'Redraw' })).toBeEnabled({ timeout: 60_000 });
	// 1200 px across a full A4 front is a little soft; framed, it is sharp.
	await expect(picture.getByTestId('cover-picture-dpi')).toContainText('145 dpi');
	await picture.getByRole('radio', { name: 'Above the title' }).click();
	await expect(picture.getByTestId('cover-picture-dpi')).toHaveCount(0, { timeout: 60_000 });
	await dialog.getByRole('button', { name: 'Continue to delivery' }).click();
	await fillAddress(page);
	await dialog.getByRole('button', { name: /^Pay \$/ }).click();
	await page.getByRole('button', { name: 'Pay' }).click();
	const order = page.getByTestId('print-order').first();
	await expect(order.getByTestId('order-status')).toHaveText('With the printer');

	await order.getByRole('button', { name: 'Cancel order' }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Cancel order' }).click();
	await expect(order.getByTestId('order-status')).toHaveText('Refunded');
	await expect(order.getByTestId('order-message')).toContainText('refunded in full');
	const refunds = (await (await fetch(`${fakeStripe}/_test/refunds`)).json()) as unknown[];
	expect(refunds.length).toBeGreaterThan(0);
	expect(problems).toEqual([]);
});
