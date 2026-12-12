import { expect, test, type Page } from '@playwright/test';

import { newProject, signIn, someone } from '../specs/helpers';

// Visual audit: every main screen at desktop, tablet and phone sizes.
// AUDIT_TAG names the set (before/after); images land in SCREENS_DIR/audit.

const dir = `${process.env.SCREENS_DIR ?? 'screens-output'}/audit`;
const tag = process.env.AUDIT_TAG ?? 'now';

const sizes = [
	{ name: 'desktop', width: 1440, height: 900 },
	{ name: 'tablet', width: 820, height: 1180 },
	{ name: 'phone', width: 390, height: 844 }
] as const;

const shot = (page: Page, size: string, name: string) =>
	page.screenshot({ path: `${dir}/${tag}-${size}-${name}.png` });

for (const size of sizes) {
	test(`audit ${size.name}`, async ({ page }) => {
		await page.setViewportSize({ width: size.width, height: size.height });
		await signIn(page, someone('sami'));
		await newProject(page, 'Thesis draft');
		await page.waitForTimeout(800);
		await shot(page, size.name, '3-editor');
		if (process.env.AUDIT_TAG === 'after') {
			const panels = page.getByRole('navigation', { name: 'Panels' });
			if (size.name === 'desktop') {
				await page.getByRole('button', { name: 'Assistant' }).click();
				await page.waitForTimeout(400);
				await shot(page, size.name, '3b-editor-assistant');
				await page.getByRole('button', { name: 'Hide side panel' }).first().click();
				await page.getByRole('button', { name: 'Hide compile log' }).click();
				await page.waitForTimeout(400);
				await shot(page, size.name, '3c-editor-collapsed');
				await page.getByRole('button', { name: 'More tools' }).click();
				await page.waitForTimeout(300);
				await shot(page, size.name, '3d-toolbar-more');
				await page.keyboard.press('Escape');
			} else {
				for (const [label, name] of [
					['Files', '3b-files'],
					['PDF', '3c-pdf'],
					['Assistant', '3d-assistant']
				] as const) {
					await panels.getByRole('button', { name: label }).click();
					await page.waitForTimeout(400);
					await shot(page, size.name, name);
				}
				await panels.getByRole('button', { name: 'Write' }).click();
			}
		}
		await page.goto('/projects');
		await expect(page.getByText('Thesis draft')).toBeVisible();
		await shot(page, size.name, '1-projects');
		await page.getByRole('button', { name: 'New project' }).click();
		await page.waitForTimeout(300);
		await shot(page, size.name, '2-new-project-menu');
		await page.keyboard.press('Escape');
		for (const [path, name] of [
			['/account', '4-account'],
			['/account/preferences', '5-preferences'],
			['/account/tokens', '6-tokens'],
			['/account/plan', '7-plan']
		] as const) {
			await page.goto(path);
			await page.waitForTimeout(600);
			await shot(page, size.name, name);
		}
	});
}
