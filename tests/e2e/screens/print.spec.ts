import { expect, test } from '@playwright/test';

import { bookProject, fakeLulu, fakeStripe, fillAddress, signIn, someone } from '../specs/helpers';

// Print and delivery screenshots: the three steps of the order dialog, the
// payment page, the orders page once shipped, and the dialog on a phone.

const dir = `${process.env.SCREENS_DIR ?? 'screens-output'}/print`;

test('print screenshots', async ({ page }) => {
	test.setTimeout(180_000);
	await fetch(`${fakeStripe}/_test/reset`, { method: 'POST' });
	await fetch(`${fakeLulu}/_test/reset`, { method: 'POST' });
	await page.setViewportSize({ width: 1440, height: 900 });
	await signIn(page, someone('noor'));
	await bookProject(page, 'A Field Guide to Alpine Birds');
	await page.waitForTimeout(1500);
	await page.screenshot({ path: `${dir}/0-print-button.png` });

	await page.getByRole('button', { name: 'Print', exact: true }).click();
	const dialog = page.getByTestId('print-dialog');
	await dialog.getByRole('radio', { name: /Hardcover book/ }).click();
	await dialog.getByLabel('Page size').selectOption({ label: 'US Letter (8.5 × 11 in)' });
	await dialog.getByRole('radio', { name: /Standard colour/ }).click();
	await page.waitForTimeout(400);
	await page.screenshot({ path: `${dir}/1-format.png` });

	await dialog.getByRole('button', { name: 'Continue to cover' }).click();
	await expect(dialog.getByTestId('figure-preview')).toBeVisible({ timeout: 60_000 });
	await dialog.getByRole('radio', { name: 'Forest' }).click();
	await dialog.getByLabel('Subtitle').fill('Notes from the high valleys');
	await dialog.getByRole('button', { name: 'Update preview' }).click();
	await expect(dialog.getByRole('button', { name: 'Redraw' })).toBeEnabled({ timeout: 60_000 });
	await page.waitForTimeout(800);
	await page.screenshot({ path: `${dir}/2-cover.png` });

	// A picture of their own on the front.
	const art = '/tmp/texink-cover-art.png';
	{
		const scratch = await page.context().newPage();
		await scratch.setViewportSize({ width: 600, height: 900 });
		await scratch.setContent(`<body style="margin:0"><svg width="600" height="900" viewBox="0 0 600 900">
			<defs><linearGradient id="s" x1="0" y1="0" x2="0" y2="1">
				<stop offset="0" stop-color="#0f2a3d"/><stop offset=".55" stop-color="#4f7c8a"/><stop offset="1" stop-color="#d9c9a3"/>
			</linearGradient></defs>
			<rect width="600" height="900" fill="url(#s)"/>
			<circle cx="420" cy="250" r="60" fill="#f4e7c5" opacity=".85"/>
			<path d="M0 620 L120 470 L210 560 L330 380 L450 540 L600 420 V900 H0Z" fill="#20384a"/>
			<path d="M0 720 L150 600 L260 690 L380 560 L600 700 V900 H0Z" fill="#13232f"/>
			<path d="M0 820 Q300 760 600 820 V900 H0Z" fill="#0b151c"/>
		</svg></body>`);
		await scratch.screenshot({ path: art, scale: 'device' });
		await scratch.close();
	}
	await dialog
		.getByTestId('cover-picture')
		.getByLabel('Picture file', { exact: true })
		.setInputFiles(art);
	await expect(dialog.getByTestId('cover-picture-name')).toBeVisible();
	await expect(dialog.getByRole('button', { name: 'Redraw' })).toBeEnabled({ timeout: 60_000 });
	await page.waitForTimeout(1200);
	await page.screenshot({ path: `${dir}/2b-cover-picture.png` });
	await dialog
		.getByTestId('cover-picture')
		.getByRole('button', { name: 'Remove the picture' })
		.click();
	await dialog
		.getByTestId('cover-picture')
		.getByRole('button', { name: 'Generate with AI' })
		.click();
	await dialog
		.getByLabel('Describe the picture')
		.fill('A misty alpine valley at dawn, soft watercolour');
	await dialog.getByLabel('Reference picture file').setInputFiles(art);
	await expect(dialog.getByTestId('cover-reference').locator('img')).toHaveJSProperty(
		'complete',
		true
	);
	await page.waitForTimeout(400);
	await page.screenshot({ path: `${dir}/2c-cover-generate.png` });
	await dialog
		.getByTestId('cover-picture')
		.getByLabel('Picture file', { exact: true })
		.setInputFiles(art);
	await expect(dialog.getByRole('button', { name: 'Redraw' })).toBeEnabled({ timeout: 60_000 });

	await dialog.getByRole('button', { name: 'Continue to delivery' }).click();
	await fillAddress(page);
	await dialog.getByRole('radio', { name: /Ground/ }).click();
	await expect(dialog.getByTestId('print-total')).toBeVisible();
	await page.waitForTimeout(600);
	await page.screenshot({ path: `${dir}/3-delivery-and-price.png` });

	await dialog.getByRole('button', { name: /^Pay \$/ }).click();
	await expect(page).toHaveURL(/4499\/pay\//);
	await page.screenshot({ path: `${dir}/4-stripe-payment.png` });
	await page.getByRole('button', { name: 'Pay' }).click();
	const order = page.getByTestId('print-order').first();
	await expect(order.getByTestId('order-status')).toHaveText('With the printer');
	await page.waitForTimeout(1200);
	await page.screenshot({ path: `${dir}/5-order-paid.png` });

	const id = new URL(page.url()).searchParams.get('order');
	const jobs = (await (await fetch(`${fakeLulu}/_test/jobs`)).json()) as {
		id: number;
		external_id: string;
	}[];
	const job = jobs.find((j) => j.external_id === id);
	await fetch(`${fakeLulu}/_test/advance`, {
		method: 'POST',
		headers: { 'content-type': 'application/json' },
		body: JSON.stringify({ id: job?.id, status: 'SHIPPED' })
	});
	await page.goto('/account/orders');
	await expect(order.getByTestId('order-status')).toHaveText('Shipped');
	await page.waitForTimeout(1200);
	await page.screenshot({ path: `${dir}/6-orders-shipped.png` });

	// A phone: the dialog fills the screen, the summary follows the form.
	await page.setViewportSize({ width: 390, height: 844 });
	await page.goto(`/account/orders`);
	await expect(order.getByTestId('order-status')).toHaveText('Shipped');
	await page.waitForTimeout(600);
	await page.screenshot({ path: `${dir}/7-orders-phone.png` });
	await page.goBack();
	await page.goto(page.url().replace(/\/account\/orders.*/, '/projects'));
	await page.getByText('A Field Guide to Alpine Birds').first().click();
	await page.getByRole('button', { name: 'More actions' }).click();
	await page.getByRole('menuitem', { name: 'Order printed copies' }).click();
	await expect(dialog.getByRole('radio', { name: /Paperback book/ })).toBeVisible();
	await page.waitForTimeout(600);
	await page.screenshot({ path: `${dir}/8-dialog-phone.png` });
});
