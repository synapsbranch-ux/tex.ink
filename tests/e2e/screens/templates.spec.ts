import { expect, test } from '@playwright/test';

import { signIn, someone } from '../specs/helpers';

// Template gallery screenshots: the gallery, one template, the new project
// compiled, and the gallery on a phone.

const dir = `${process.env.SCREENS_DIR ?? 'screens-output'}/templates`;

test('template gallery screenshots', async ({ page }) => {
	test.setTimeout(120_000);
	await page.setViewportSize({ width: 1440, height: 900 });
	await signIn(page, someone('tess'));
	await page.getByRole('button', { name: 'New project' }).click();
	await page.getByRole('menuitem', { name: 'From a template' }).click();
	const dialog = page.getByRole('dialog');
	const cards = dialog.getByTestId('template-card');
	await expect(cards).toHaveCount(9);
	await expect
		.poll(() =>
			cards
				.locator('img')
				.evaluateAll((imgs) => imgs.every((i) => (i as HTMLImageElement).complete))
		)
		.toBe(true);
	await page.waitForTimeout(500);
	await page.screenshot({ path: `${dir}/1-gallery.png` });

	await cards.filter({ hasText: 'Book' }).click();
	await expect(dialog.getByTestId('template-preview')).toBeVisible();
	await page.waitForTimeout(300);
	await page.screenshot({ path: `${dir}/2-template.png` });

	await dialog.getByRole('button', { name: 'Create project' }).click();
	await expect(page).toHaveURL(/\/project\/[0-9a-f-]+$/);
	await page.getByRole('button', { name: 'Compile', exact: true }).click();
	await expect(page.getByTestId('compile-status')).toHaveText('Compiled', { timeout: 90_000 });
	await page.waitForTimeout(1500);
	await page.screenshot({ path: `${dir}/3-compiled.png` });

	await page.setViewportSize({ width: 390, height: 844 });
	await page.goto('/projects?template=presentation');
	await expect(page.getByRole('dialog').getByTestId('template-preview')).toBeVisible();
	await page.waitForTimeout(300);
	await page.screenshot({ path: `${dir}/4-phone.png` });
	await page.getByRole('dialog').getByRole('button', { name: 'Back' }).click();
	await page.waitForTimeout(500);
	await page.screenshot({ path: `${dir}/5-phone-gallery.png` });
});
